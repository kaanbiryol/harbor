use std::sync::Arc;

use gpui::{Entity, ListOffset, TestAppContext, VisualTestContext, px};
use harbor_domain::{PullRequest, ReviewCommentRange, ReviewLineTarget, ReviewSide};

use crate::{
    actions::PanelTab,
    gpui_component::input::TextareaState,
    pull_request_detail::{PullRequestDetailView, ReviewCommentSubmission, panels::DiffListItem},
    test_fixtures::{numbered_diff_file, pull_request_numbered},
    test_support::{FakeGitHubApi, github_error, open_detail_view},
};

/// Shows a pull request whose diff has two files of 100 lines.
fn show(
    view: &Entity<PullRequestDetailView>,
    api: &FakeGitHubApi,
    pull_request: PullRequest,
    cx: &mut VisualTestContext,
) {
    let cached = view.read_with(cx, |detail, _| {
        detail
            .account
            .detail_cache
            .get(
                &crate::pull_request_detail::PullRequestDetailCacheKey::for_pull_request(
                    &pull_request,
                ),
            )
            .is_some()
    });
    if !cached {
        api.push_pull_request_detail(Ok(pull_request.clone()));
        api.push_files(Ok(vec![
            numbered_diff_file("src/a.rs", 100),
            numbered_diff_file("src/b.rs", 100),
        ]));
        api.push_current_user(Ok("octocat".to_string()));
        api.push_reviews(Ok(Vec::new()));
        api.push_pull_request_comments(Ok(Vec::new()));
        api.push_review_threads(Ok(Vec::new()));
    }
    view.update(cx, |detail, cx| detail.show_pull_request(pull_request, cx));
    cx.run_until_parked();
}

fn type_text(
    view: &Entity<PullRequestDetailView>,
    input: impl FnOnce(&PullRequestDetailView) -> &Entity<TextareaState>,
    text: &str,
    cx: &mut VisualTestContext,
) {
    let input = view.read_with(cx, |detail, _| input(detail).clone());
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.set_value(text.to_string(), window, cx);
        });
    });
}

fn overview_comment(view: &Entity<PullRequestDetailView>, cx: &VisualTestContext) -> String {
    view.read_with(cx, |detail, cx| {
        detail.overview_comment_input.read(cx).value().to_string()
    })
}

fn line_comment_body(view: &Entity<PullRequestDetailView>, cx: &VisualTestContext) -> String {
    view.read_with(cx, |detail, cx| {
        let composer = &detail.review_state.review_composer_state;
        composer.comment_input.read(cx).value().to_string()
    })
}

fn line_target(line_index: usize) -> ReviewLineTarget {
    ReviewLineTarget {
        hunk_index: 0,
        line_index,
        range: ReviewCommentRange {
            path: "src/b.rs".to_string(),
            line: line_index as u32 + 1,
            side: ReviewSide::Right,
            start_line: None,
            start_side: None,
        },
    }
}

fn select_line(
    view: &Entity<PullRequestDetailView>,
    line_index: usize,
    cx: &mut VisualTestContext,
) {
    view.update_in(cx, |detail, window, cx| {
        detail.start_review_line_selection(line_target(line_index), cx);
        detail.finish_review_line_selection(window, cx);
    });
}

fn composer_line(view: &Entity<PullRequestDetailView>, cx: &VisualTestContext) -> Option<u32> {
    view.read_with(cx, |detail, _| {
        let composer = &detail.review_state.review_composer_state;
        composer.inline_composer().map(|open| open.range.line)
    })
}

#[gpui::test]
async fn drafts_stay_with_their_pull_request(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let (first, second) = (pull_request_numbered(1), pull_request_numbered(2));

    show(&view, &api, first.clone(), cx);
    type_text(&view, |detail| &detail.overview_comment_input, "For 1", cx);
    show(&view, &api, second.clone(), cx);
    assert_eq!(overview_comment(&view, cx), "");
    view.read_with(cx, |detail, cx| {
        assert!(detail.has_unsent_draft(&first.reference(), cx));
        assert!(!detail.has_unsent_draft(&second.reference(), cx));
    });

    type_text(&view, |detail| &detail.overview_comment_input, "For 2", cx);
    show(&view, &api, first, cx);
    assert_eq!(overview_comment(&view, cx), "For 1");
    show(&view, &api, second, cx);
    assert_eq!(overview_comment(&view, cx), "For 2");
}

#[gpui::test]
async fn two_switches_before_the_inputs_change_keep_drafts_apart(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let (first, second) = (pull_request_numbered(1), pull_request_numbered(2));
    show(&view, &api, second.clone(), cx);
    show(&view, &api, first.clone(), cx);
    type_text(&view, |detail| &detail.overview_comment_input, "For 1", cx);

    view.update(cx, |detail, cx| {
        detail.show_pull_request(second.clone(), cx);
        detail.show_pull_request(first.clone(), cx);
        assert!(!detail.has_unsent_draft(&second.reference(), cx));
        assert!(detail.has_unsent_draft(&first.reference(), cx));
    });
    cx.run_until_parked();

    assert_eq!(overview_comment(&view, cx), "For 1");
}

#[gpui::test]
async fn returning_to_a_pull_request_resumes_its_tab_and_diff_line(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let (first, second) = (pull_request_numbered(1), pull_request_numbered(2));
    show(&view, &api, first.clone(), cx);
    view.update(cx, |detail, _| {
        detail.active_tab = PanelTab::Diff;
        // Two headers and the first file's lines come before line 41 of the second.
        detail.diff_list_state.scroll_to(ListOffset {
            item_ix: 142,
            offset_in_item: px(5.),
        });
        assert_eq!(detail.place_label(&first.reference()), "Diff, b.rs:41");
    });

    show(&view, &api, second, cx);
    view.read_with(cx, |detail, _| {
        assert_eq!(detail.active_tab(), PanelTab::Overview);
        assert_eq!(detail.place_label(&first.reference()), "Diff, b.rs:41");
    });
    show(&view, &api, first.clone(), cx);

    view.read_with(cx, |detail, _| {
        assert_eq!(detail.active_tab(), PanelTab::Diff);
        assert_eq!(detail.active_file_index(), 1);
        let top = detail.diff_list_state.logical_scroll_top();
        assert_eq!((top.item_ix, top.offset_in_item), (142, px(5.)));
    });

    // Its lines have moved on another head, but the file is found again.
    let mut pushed = first;
    pushed.head_sha = "pushed".to_string();
    show(&view, &api, pushed, cx);
    view.read_with(cx, |detail, _| {
        assert_eq!(detail.active_file_index(), 1);
        assert_eq!(detail.diff_list_state.logical_scroll_top().item_ix, 101);
    });
}

#[gpui::test]
async fn line_comment_draft_reopens_on_its_lines(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    show(&view, &api, pull_request_numbered(1), cx);
    select_line(&view, 40, cx);
    type_text(
        &view,
        |detail| &detail.review_state.review_composer_state.comment_input,
        "Why?",
        cx,
    );

    show(&view, &api, pull_request_numbered(2), cx);
    assert_eq!(composer_line(&view, cx), None);
    show(&view, &api, pull_request_numbered(1), cx);
    assert_eq!(composer_line(&view, cx), Some(41));
    assert_eq!(line_comment_body(&view, cx), "Why?");
}

#[gpui::test]
async fn line_comment_draft_waits_for_new_lines_after_a_push(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    show(&view, &api, pull_request_numbered(1), cx);
    select_line(&view, 40, cx);
    type_text(
        &view,
        |detail| &detail.review_state.review_composer_state.comment_input,
        "Why?",
        cx,
    );

    let mut pushed = pull_request_numbered(1);
    pushed.head_sha = "pushed".to_string();
    show(&view, &api, pushed.clone(), cx);
    assert_eq!(composer_line(&view, cx), None);
    view.read_with(cx, |detail, cx| {
        assert!(detail.has_unsent_draft(&pushed.reference(), cx));
    });

    select_line(&view, 10, cx);
    assert_eq!(composer_line(&view, cx), Some(11));
    assert_eq!(line_comment_body(&view, cx), "Why?");

    // The next comment starts empty again.
    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_composer(window, cx)
    });
    select_line(&view, 12, cx);
    assert_eq!(line_comment_body(&view, cx), "");
}

#[gpui::test]
async fn a_comment_that_fails_after_switching_returns_to_its_pull_request(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let (first, second) = (pull_request_numbered(1), pull_request_numbered(2));
    show(&view, &api, second.clone(), cx);
    show(&view, &api, first.clone(), cx);
    select_line(&view, 40, cx);
    type_text(
        &view,
        |detail| &detail.review_state.review_composer_state.comment_input,
        "Why?",
        cx,
    );
    api.push_create_pull_request_review_comment(Err(github_error("offline")));

    view.update(cx, |detail, cx| {
        detail.submit_review_comment(ReviewCommentSubmission::SingleComment, cx);
        detail.show_pull_request(second, cx);
    });
    cx.run_until_parked();
    assert_eq!(line_comment_body(&view, cx), "");

    show(&view, &api, first, cx);
    assert_eq!(composer_line(&view, cx), Some(41));
    assert_eq!(line_comment_body(&view, cx), "Why?");
}

fn type_line_comment(view: &Entity<PullRequestDetailView>, text: &str, cx: &mut VisualTestContext) {
    type_text(
        view,
        |detail| &detail.review_state.review_composer_state.comment_input,
        text,
        cx,
    );
}

fn open_reply(view: &Entity<PullRequestDetailView>, thread_id: &str, cx: &mut VisualTestContext) {
    view.update_in(cx, |detail, window, cx| {
        detail.open_review_thread_reply(thread_id.to_string(), window, cx)
    });
}

fn type_reply(view: &Entity<PullRequestDetailView>, text: &str, cx: &mut VisualTestContext) {
    type_text(
        view,
        |detail| &detail.review_state.review_composer_state.thread_reply_input,
        text,
        cx,
    );
}

/// The thread being replied to and the reply's text.
fn open_reply_text(
    view: &Entity<PullRequestDetailView>,
    cx: &VisualTestContext,
) -> Option<(String, String)> {
    view.read_with(cx, |detail, cx| {
        let composer = &detail.review_state.review_composer_state;
        let text = composer.thread_reply_input.read(cx).value().to_string();
        composer
            .active_thread_reply()
            .map(|thread_id| (thread_id.to_string(), text))
    })
}

fn reply(thread_id: &str, text: &str) -> Option<(String, String)> {
    Some((thread_id.to_string(), text.to_string()))
}

/// Whether the diff list has a row for the line comment being written.
fn composer_row_shown(view: &Entity<PullRequestDetailView>, cx: &VisualTestContext) -> bool {
    view.read_with(cx, |detail, _| {
        detail
            .diff_list_items
            .iter()
            .any(|item| matches!(item, DiffListItem::ReviewComposer { .. }))
    })
}

#[gpui::test]
async fn unsent_comments_stay_open_when_another_file_is_selected(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    show(&view, &api, pull_request_numbered(1), cx);
    select_line(&view, 40, cx);
    type_line_comment(&view, "Why?", cx);

    view.update(cx, |detail, cx| detail.select_file(0, cx));
    assert_eq!(composer_line(&view, cx), Some(41));
    assert_eq!(line_comment_body(&view, cx), "Why?");
    assert!(composer_row_shown(&view, cx));

    open_reply(&view, "thread", cx);
    type_reply(&view, "Because", cx);
    view.update(cx, |detail, cx| detail.select_file(1, cx));
    assert_eq!(open_reply_text(&view, cx), reply("thread", "Because"));
}

#[gpui::test]
async fn unsent_comments_return_after_a_commit_diff(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    show(&view, &api, pull_request_numbered(1), cx);
    select_line(&view, 40, cx);
    type_line_comment(&view, "Why?", cx);

    for sha in ["first", "second"] {
        api.push_files(Ok(vec![numbered_diff_file("src/b.rs", 100)]));
        view.update(cx, |detail, cx| detail.select_commit(sha.to_string(), cx));
        cx.run_until_parked();
        assert_eq!(composer_line(&view, cx), None);
    }
    view.update(cx, |detail, cx| detail.show_full_pull_request_diff(cx));
    assert_eq!(composer_line(&view, cx), Some(41));
    assert_eq!(line_comment_body(&view, cx), "Why?");
    assert!(composer_row_shown(&view, cx));
}

#[gpui::test]
async fn unsent_line_comment_returns_with_its_filtered_out_file(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    show(&view, &api, pull_request_numbered(1), cx);
    view.update(cx, |detail, cx| detail.select_file(1, cx));
    select_line(&view, 40, cx);
    type_line_comment(&view, "Why?", cx);

    for (only_owned, shown) in [(true, false), (false, true)] {
        view.update(cx, |detail, cx| {
            let changed_files = &mut detail.selected.changed_files;
            changed_files.owned_file_paths = ["src/a.rs".to_string()].into();
            changed_files.show_files_owned_by_current_user = only_owned;
            detail.sync_diff_list_with_visible_active_file(cx);
        });
        assert_eq!(composer_row_shown(&view, cx), shown);
    }
    assert_eq!(composer_line(&view, cx), Some(41));
    assert_eq!(line_comment_body(&view, cx), "Why?");
}

#[gpui::test]
async fn unsent_line_comment_moves_to_newly_selected_lines(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    show(&view, &api, pull_request_numbered(1), cx);
    select_line(&view, 40, cx);
    type_line_comment(&view, "Why?", cx);

    select_line(&view, 10, cx);
    assert_eq!(composer_line(&view, cx), Some(11));
    assert_eq!(line_comment_body(&view, cx), "Why?");

    // Lines that cannot take a comment leave it where it was.
    view.update_in(cx, |detail, window, cx| {
        let mut other_file = line_target(20);
        other_file.range.path = "src/a.rs".to_string();
        detail.start_review_line_selection(line_target(20), cx);
        detail.extend_review_line_selection(other_file, cx);
        detail.finish_review_line_selection(window, cx);
    });
    assert_eq!(composer_line(&view, cx), Some(11));
    assert_eq!(line_comment_body(&view, cx), "Why?");
}

#[gpui::test]
async fn moving_over_the_diff_only_notifies_when_the_selected_lines_change(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    show(&view, &api, pull_request_numbered(1), cx);
    let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
    let _subscription = cx.update(|_, cx| {
        let notifications = notifications.clone();
        cx.observe(&view, move |_, _| {
            notifications.set(notifications.get() + 1)
        })
    });
    let extend = |line, cx: &mut VisualTestContext| {
        view.update(cx, |detail, cx| {
            detail.extend_review_line_selection(line_target(line), cx)
        });
        cx.run_until_parked();
        notifications.replace(0)
    };

    assert_eq!(extend(20, cx), 0, "nothing is being selected");
    view.update(cx, |detail, cx| {
        detail.start_review_line_selection(line_target(20), cx)
    });
    cx.run_until_parked();
    notifications.set(0);
    assert_eq!(extend(20, cx), 0, "the selection already ends here");
    assert_eq!(extend(21, cx), 1);
}

#[gpui::test]
async fn unsent_reply_moves_to_another_thread(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    show(&view, &api, pull_request_numbered(1), cx);
    open_reply(&view, "first", cx);
    type_reply(&view, "Because", cx);

    open_reply(&view, "second", cx);
    assert_eq!(open_reply_text(&view, cx), reply("second", "Because"));

    view.update_in(cx, |detail, window, cx| {
        let quoted = "Really?".to_string();
        detail.open_review_thread_quote_reply("second".to_string(), quoted, window, cx);
    });
    assert_eq!(
        open_reply_text(&view, cx),
        reply("second", "Because\n\n> Really?\n\n")
    );

    // The next reply starts empty again.
    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_thread_reply(window, cx)
    });
    open_reply(&view, "first", cx);
    assert_eq!(open_reply_text(&view, cx), reply("first", ""));
}

#[gpui::test]
async fn a_line_comment_and_a_reply_make_way_for_each_other(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let pull_request = pull_request_numbered(1);
    show(&view, &api, pull_request.clone(), cx);
    select_line(&view, 40, cx);
    type_line_comment(&view, "Why?", cx);

    open_reply(&view, "thread", cx);
    assert_eq!(composer_line(&view, cx), None);
    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_thread_reply(window, cx)
    });
    assert_eq!(composer_line(&view, cx), Some(41));
    assert_eq!(line_comment_body(&view, cx), "Why?");

    open_reply(&view, "thread", cx);
    type_reply(&view, "Because", cx);
    select_line(&view, 10, cx);
    assert_eq!(composer_line(&view, cx), Some(11));
    assert_eq!(line_comment_body(&view, cx), "Why?");

    // Both survive leaving the pull request.
    show(&view, &api, pull_request_numbered(2), cx);
    show(&view, &api, pull_request, cx);
    assert_eq!(open_reply_text(&view, cx), reply("thread", "Because"));
    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_thread_reply(window, cx)
    });
    assert_eq!(composer_line(&view, cx), Some(11));

    open_reply(&view, "thread", cx);
    type_reply(&view, "Because", cx);
    select_line(&view, 12, cx);
    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_composer(window, cx)
    });
    assert_eq!(open_reply_text(&view, cx), reply("thread", "Because"));
}

#[gpui::test]
async fn sending_a_line_comment_reopens_the_reply_it_interrupted(cx: &mut TestAppContext) {
    for result in [Ok(()), Err(github_error("offline"))] {
        let api = Arc::new(FakeGitHubApi::default());
        let (view, cx) = open_detail_view(cx, api.clone());
        show(&view, &api, pull_request_numbered(1), cx);
        open_reply(&view, "thread", cx);
        type_reply(&view, "Because", cx);
        select_line(&view, 40, cx);
        type_line_comment(&view, "Why?", cx);

        let failed = result.is_err();
        api.push_create_pull_request_review_comment(result);
        view.update(cx, |detail, cx| {
            detail.submit_review_comment(ReviewCommentSubmission::SingleComment, cx);
        });
        cx.run_until_parked();
        assert_eq!(open_reply_text(&view, cx), reply("thread", "Because"));

        // A comment that could not be sent comes back once the reply is done.
        view.update_in(cx, |detail, window, cx| {
            detail.cancel_review_thread_reply(window, cx)
        });
        assert_eq!(composer_line(&view, cx), failed.then_some(41));
    }
}

fn open_edit(view: &Entity<PullRequestDetailView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |detail, window, cx| {
        detail.open_review_comment_edit("comment".to_string(), "Posted".to_string(), window, cx);
    });
}

/// The comment being edited and the edit's text.
fn open_edit_text(
    view: &Entity<PullRequestDetailView>,
    cx: &VisualTestContext,
) -> Option<(String, String)> {
    view.read_with(cx, |detail, cx| {
        let composer = &detail.review_state.review_composer_state;
        let text = composer.comment_edit_input.read(cx).value().to_string();
        composer
            .active_comment_edit()
            .map(|comment_id| (comment_id.to_string(), text))
    })
}

#[gpui::test]
async fn an_unsaved_comment_edit_returns_after_another_composer(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let pull_request = pull_request_numbered(1);
    show(&view, &api, pull_request.clone(), cx);
    open_edit(&view, cx);
    type_text(
        &view,
        |detail| &detail.review_state.review_composer_state.comment_edit_input,
        "Reworded",
        cx,
    );
    let edit = Some(("comment".to_string(), "Reworded".to_string()));

    select_line(&view, 40, cx);
    assert_eq!(open_edit_text(&view, cx), None);
    view.read_with(cx, |detail, cx| {
        assert!(detail.has_unsent_draft(&pull_request.reference(), cx));
    });
    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_composer(window, cx)
    });
    assert_eq!(open_edit_text(&view, cx), edit);

    open_reply(&view, "thread", cx);
    open_edit(&view, cx);
    assert_eq!(open_edit_text(&view, cx), edit);

    // The next edit starts from the posted comment again.
    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_comment_edit(window, cx)
    });
    open_edit(&view, cx);
    assert_eq!(
        open_edit_text(&view, cx),
        Some(("comment".to_string(), "Posted".to_string()))
    );
}
