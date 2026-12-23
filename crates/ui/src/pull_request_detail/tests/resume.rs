use std::sync::Arc;

use gpui::{Entity, ListOffset, TestAppContext, VisualTestContext, px};
use harbor_domain::{PullRequest, ReviewCommentRange, ReviewLineTarget, ReviewSide};

use crate::{
    actions::PanelTab,
    gpui_component::input::TextareaState,
    pull_request_detail::{PullRequestDetailView, ReviewCommentSubmission},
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
