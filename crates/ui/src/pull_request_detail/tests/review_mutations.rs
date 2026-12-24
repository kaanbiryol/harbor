use std::sync::Arc;

use crate::gpui_component::WindowExt;
use gpui::{
    App, Context, Entity, KeyUpEvent, Keystroke, Modifiers, MouseButton, TestAppContext,
    VisualTestContext, Window, point, px,
};
use harbor_domain::{
    DiffFile, MergeMethod, MergeQueueState, PullRequest, PullRequestMergeCapabilities,
    PullRequestState, ReviewComment, ReviewCommentPosition, ReviewCommentRange, ReviewSide,
    ReviewThread, ReviewThreadState, SubmitPullRequestReviewEvent,
};

use crate::{
    actions::{ConfirmMergePullRequest, PanelTab},
    diff::parse_files,
    gpui_component::input::{InputEvent, TextareaState},
    pull_request_detail::{
        PendingReviewSession, PullRequestAction, PullRequestDetailView, ReviewActionCommentTarget,
        ReviewCommentSubmission, ReviewComposer, ReviewLineSelection, ReviewLineTarget,
        WorkflowAction,
    },
    test_fixtures::{
        numbered_diff_file, pull_request, pull_request_numbered, review_comment, review_thread,
        workflow_run,
    },
    test_support::{
        DetailReports, FakeGitHubApi, assert_calls_unordered, github_error, open_detail_view,
        open_detail_window,
    },
};

fn enqueue_review_data(api: &FakeGitHubApi, threads: Vec<ReviewThread>) {
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(threads));
}

/// Opens a detail view on the fixture pull request with `threads` loaded.
fn open_detail_with_threads<'a>(
    cx: &'a mut TestAppContext,
    api: &Arc<FakeGitHubApi>,
    threads: Vec<ReviewThread>,
) -> (Entity<PullRequestDetailView>, &'a mut VisualTestContext) {
    enqueue_review_data(api, threads);
    let (view, cx) = open_detail_view(cx, api.clone());
    view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();
    (view, cx)
}

fn set_text(input: &Entity<TextareaState>, text: &str, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| {
        input.set_value(text.to_string(), window, cx)
    });
}

fn called(api: &FakeGitHubApi, name: &str) -> bool {
    api.calls().iter().any(|call| call == name)
}

fn comment_range() -> ReviewCommentRange {
    ReviewCommentRange {
        path: "src/lib.rs".to_string(),
        line: 3,
        side: ReviewSide::Right,
        start_line: None,
        start_side: None,
    }
}

/// Opens the inline composer on [`comment_range`] with `body` typed into it.
fn compose_review_comment(
    detail: &mut PullRequestDetailView,
    body: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let target = ReviewLineTarget {
        hunk_index: 0,
        line_index: 2,
        range: comment_range(),
    };
    detail.review_state.review_composer_state.open_inline(
        ReviewComposer {
            anchor: target.clone(),
            range: comment_range(),
        },
        ReviewLineSelection {
            anchor: target.clone(),
            current: target,
        },
        pull_request().head_sha,
    );
    let input = detail
        .review_state
        .review_composer_state
        .comment_input
        .clone();
    set_text(&input, body, window, cx);
}

/// The thread GitHub returns once a comment on [`comment_range`] is posted.
fn posted_thread(body: &str) -> ReviewThread {
    let range = comment_range();
    ReviewThread {
        comments_complete: true,
        is_outdated: false,
        id: "thread-2".to_string(),
        path: range.path.clone(),
        range: Some(range.clone()),
        state: ReviewThreadState::Unresolved,
        comments: vec![ReviewComment {
            id: "comment-2".to_string(),
            body: body.to_string(),
            position: Some(ReviewCommentPosition {
                path: range.path,
                line: Some(range.line),
                original_line: None,
                side: range.side,
            }),
            ..review_comment()
        }],
    }
}

fn pending_review(comment_count: usize) -> PendingReviewSession {
    PendingReviewSession {
        node_id: "review-node".to_string(),
        comment_count,
    }
}

fn submit_thread_reply(
    view: &Entity<PullRequestDetailView>,
    thread_id: &str,
    body: &str,
    cx: &mut VisualTestContext,
) {
    view.update_in(cx, |detail, window, cx| {
        detail.open_review_thread_reply(thread_id.to_string(), window, cx);
        let input = detail
            .review_state
            .review_composer_state
            .thread_reply_input
            .clone();
        set_text(&input, body, window, cx);
        detail.submit_review_thread_reply(thread_id.to_string(), cx);
    });
}

#[gpui::test]
async fn thread_reply_shows_at_once_and_settles_after_refresh(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    let reports = DetailReports::record(&view, cx);
    let mut replied_thread = thread.clone();
    replied_thread.comments.push(ReviewComment {
        id: "comment-2".to_string(),
        body: "Done.".to_string(),
        ..thread.comments[0].clone()
    });
    api.push_add_review_thread_reply(Ok(()));
    enqueue_review_data(&api, vec![replied_thread.clone()]);

    submit_thread_reply(&view, &thread.id, "Done.", cx);

    view.read_with(cx, |detail, _| {
        let comments = &detail.selected.reviews.review_threads()[0].comments;
        assert_eq!(comments.len(), 2);
        assert_eq!(comments[1].body, "Done.");
        assert_eq!(
            detail
                .review_state
                .review_composer_state
                .active_thread_reply(),
            None
        );
    });
    assert_eq!(reports.status(), "Added reply locally on PR #7; syncing");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.review_threads(), &[replied_thread]);
        assert_eq!(detail.review_state.review_thread_reply_error(), None);
    });
    assert_eq!(
        api.mutations(),
        vec!["add_review_thread_reply(\"thread-1\", None, \"Done.\")"]
    );
}

#[gpui::test]
async fn failed_thread_reply_is_removed_and_reopens_the_composer(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    let reports = DetailReports::record(&view, cx);
    api.push_add_review_thread_reply(Err(github_error("reply rejected")));
    view.update(cx, |detail, _| {
        detail
            .selected
            .reviews
            .set_pending_review(pending_review(1));
    });

    submit_thread_reply(&view, &thread.id, "Done.", cx);

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail.selected.reviews.pending_review(),
            Some(&pending_review(2))
        );
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail.selected.reviews.review_threads(),
            std::slice::from_ref(&thread)
        );
        assert_eq!(
            detail.selected.reviews.pending_review(),
            Some(&pending_review(1))
        );
        assert_eq!(
            detail
                .review_state
                .review_composer_state
                .active_thread_reply(),
            Some(thread.id.as_str())
        );
        assert!(detail.review_state.review_thread_reply_error().is_some_and(
            |error| error.thread_id == thread.id && error.message.contains("reply rejected")
        ));
    });
    assert!(reports.status().contains("reply rejected"));
}

#[gpui::test]
async fn empty_thread_reply_is_rejected_without_a_request(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);

    submit_thread_reply(&view, &thread.id, "   ", cx);
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail.selected.reviews.review_threads(),
            std::slice::from_ref(&thread)
        );
        assert!(
            detail
                .review_state
                .review_thread_reply_error()
                .is_some_and(|error| error.message == "Enter a reply before sending")
        );
    });
    assert!(!called(&api, "add_review_thread_reply"));
}

#[gpui::test]
async fn thread_reply_request_reports_why_a_reply_cannot_be_sent(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);

    view.update(cx, |detail, _| {
        let rejection = |detail: &PullRequestDetailView, thread_id: &str, body: &str| {
            detail.review_thread_reply_request(thread_id, body).err()
        };
        assert_eq!(rejection(detail, &thread.id, "Done."), None);
        assert_eq!(
            rejection(detail, &thread.id, "  "),
            Some("Enter a reply before sending")
        );
        assert_eq!(
            rejection(detail, "local-review-thread-1", "Done."),
            Some("Wait for the review thread to finish syncing before replying")
        );
        assert_eq!(
            rejection(detail, "gone", "Done."),
            Some("Review thread is no longer loaded")
        );

        detail.set_pull_request(None);
        assert_eq!(
            rejection(detail, &thread.id, "Done."),
            Some("Select a pull request before replying")
        );
    });
}

fn submit_comment_edit(
    view: &Entity<PullRequestDetailView>,
    comment: &ReviewComment,
    body: &str,
    cx: &mut VisualTestContext,
) {
    view.update_in(cx, |detail, window, cx| {
        detail.open_review_comment_edit(comment.id.clone(), comment.body.clone(), window, cx);
        let input = detail
            .review_state
            .review_composer_state
            .comment_edit_input
            .clone();
        set_text(&input, body, window, cx);
        detail.submit_review_comment_edit(comment.id.clone(), cx);
    });
}

#[gpui::test]
async fn comment_edit_saves_the_new_body_and_closes_the_editor(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    let mut edited_thread = thread.clone();
    edited_thread.comments[0].body = "Reworded.".to_string();
    api.push_update_review_comment(Ok(()));
    enqueue_review_data(&api, vec![edited_thread.clone()]);

    submit_comment_edit(&view, &thread.comments[0], "Reworded.", cx);

    view.read_with(cx, |detail, _| {
        assert!(detail.review_state.is_submitting_review_comment_edit());
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.review_state.is_submitting_review_comment_edit());
        assert_eq!(detail.selected.reviews.review_threads(), &[edited_thread]);
        assert_eq!(
            detail
                .review_state
                .review_composer_state
                .active_comment_edit(),
            None
        );
        assert_eq!(detail.review_state.review_comment_edit_error(), None);
    });
    assert_eq!(
        api.mutations(),
        vec!["update_review_comment(\"comment-1\", \"Reworded.\")"]
    );
}

#[gpui::test]
async fn thread_reply_draft_survives_a_new_head(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    let mut pushed = pull_request();
    pushed.head_sha = "new-head".to_string();
    api.push_pull_request_detail(Ok(pushed));

    view.update_in(cx, |detail, window, cx| {
        detail.open_review_thread_reply(thread.id.clone(), window, cx);
        detail
            .review_state
            .review_composer_state
            .thread_reply_input
            .update(cx, |input, cx| input.set_value("draft", window, cx));
        detail.refresh_selected_pull_request_metadata_only(cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.head_sha.as_str()),
            Some("new-head")
        );
        let composer = &detail.review_state.review_composer_state;
        assert_eq!(composer.active_thread_reply(), Some(thread.id.as_str()));
        assert_eq!(
            composer.thread_reply_input.read(cx).value().as_ref(),
            "draft"
        );
    });
}

#[gpui::test]
async fn comment_edit_saved_after_a_new_head_closes_the_editor(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    let save = api.pending_update_review_comment();

    submit_comment_edit(&view, &thread.comments[0], "Reworded.", cx);
    cx.run_until_parked();
    let mut pushed = pull_request();
    pushed.head_sha = "new-head".to_string();
    api.push_pull_request_detail(Ok(pushed));
    view.update(cx, |detail, cx| {
        detail.refresh_selected_pull_request_metadata_only(cx);
    });
    cx.run_until_parked();
    save.send(Ok(())).expect("the save is still waiting");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.head_sha.as_str()),
            Some("new-head")
        );
        assert_eq!(
            detail
                .review_state
                .review_composer_state
                .active_comment_edit(),
            None
        );
    });
}

#[gpui::test]
async fn failed_reply_leaves_a_composer_opened_meanwhile(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    api.push_add_review_thread_reply(Err(github_error("reply rejected")));

    view.update_in(cx, |detail, window, cx| {
        detail.open_review_thread_reply(thread.id.clone(), window, cx);
        let input = detail
            .review_state
            .review_composer_state
            .thread_reply_input
            .clone();
        set_text(&input, "Reply", window, cx);
        detail.submit_review_thread_reply(thread.id.clone(), cx);
        compose_review_comment(detail, "Inline", window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        let composer = &detail.review_state.review_composer_state;
        assert!(composer.inline_composer().is_some());
        assert_eq!(composer.active_thread_reply(), None);
    });

    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_composer(window, cx);
    });
    view.read_with(cx, |detail, cx| {
        let composer = &detail.review_state.review_composer_state;
        assert_eq!(composer.active_thread_reply(), Some(thread.id.as_str()));
        assert_eq!(composer.thread_reply_input.read(cx).value(), "Reply");
    });
}

#[gpui::test]
async fn saved_comment_edit_leaves_a_reply_opened_meanwhile(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    let save = api.pending_update_review_comment();
    enqueue_review_data(&api, vec![thread.clone()]);

    submit_comment_edit(&view, &thread.comments[0], "Reworded.", cx);
    view.update_in(cx, |detail, window, cx| {
        detail.open_review_thread_reply(thread.id.clone(), window, cx);
    });
    save.send(Ok(())).expect("the save is still waiting");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail
                .review_state
                .review_composer_state
                .active_thread_reply(),
            Some(thread.id.as_str())
        );
    });

    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_thread_reply(window, cx);
        assert!(detail.review_state.review_composer_state.is_idle());
    });
}

#[gpui::test]
async fn failed_comment_edit_keeps_the_editor_open_with_the_error(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let comment = thread.comments[0].clone();
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    api.push_update_review_comment(Err(github_error("edit rejected")));

    submit_comment_edit(&view, &comment, "Reworded.", cx);
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.review_state.is_submitting_review_comment_edit());
        assert_eq!(
            detail.selected.reviews.review_threads(),
            std::slice::from_ref(&thread)
        );
        assert_eq!(
            detail
                .review_state
                .review_composer_state
                .active_comment_edit(),
            Some(comment.id.as_str())
        );
        assert!(detail.review_state.review_comment_edit_error().is_some_and(
            |error| error.comment_id == comment.id && error.message.contains("edit rejected")
        ));
    });
}

#[gpui::test]
async fn comment_edit_is_rejected_when_github_forbids_it(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut thread = review_thread(ReviewThreadState::Unresolved);
    thread.comments[0].viewer_can_update = false;
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);

    submit_comment_edit(&view, &thread.comments[0], "Reworded.", cx);
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(
            detail.review_state.review_comment_edit_error().is_some_and(
                |error| error.message == "GitHub does not allow you to edit this comment"
            )
        );
    });
    assert!(!called(&api, "update_review_comment"));
}

#[gpui::test]
async fn comment_edit_request_reports_why_an_edit_cannot_be_saved(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let comment_id = thread.comments[0].id.clone();
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread]);

    view.update(cx, |detail, _| {
        let rejection = |detail: &PullRequestDetailView, comment_id: &str, body: &str| {
            detail.review_comment_edit_request(comment_id, body).err()
        };
        assert_eq!(rejection(detail, &comment_id, "Reworded."), None);
        assert_eq!(
            rejection(detail, &comment_id, "  "),
            Some("Enter a comment before saving")
        );
        assert_eq!(
            rejection(detail, "gone", "Reworded."),
            Some("Review comment is no longer loaded")
        );

        detail.set_pull_request(None);
        assert_eq!(
            rejection(detail, &comment_id, "Reworded."),
            Some("Select a pull request before editing")
        );
    });
}

#[gpui::test]
async fn deleting_the_only_comment_removes_its_thread(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut thread = review_thread(ReviewThreadState::Unresolved);
    thread.comments[0].viewer_can_delete = true;
    let comment_id = thread.comments[0].id.clone();
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread]);
    api.push_delete_review_comment(Ok(()));
    enqueue_review_data(&api, Vec::new());

    view.update(cx, |detail, cx| {
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.unresolved_threads),
            Some(1)
        );
        detail.delete_review_comment(comment_id, cx);
        assert!(detail.review_state.comment_action_running());
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.review_state.comment_action_running());
        assert!(detail.selected.reviews.review_threads().is_empty());
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.unresolved_threads),
            Some(0)
        );
    });
    assert_eq!(
        api.mutations(),
        vec!["delete_review_comment(\"comment-1\",)"]
    );
}

#[gpui::test]
async fn deleting_a_review_comment_asks_first(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut thread = review_thread(ReviewThreadState::Unresolved);
    thread.comments[0].viewer_can_delete = true;
    let comment_id = thread.comments[0].id.clone();
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread]);
    api.push_delete_review_comment(Ok(()));
    enqueue_review_data(&api, Vec::new());

    view.update_in(cx, |detail, window, cx| {
        detail.confirm_delete_review_comment(comment_id, window, cx);
    });
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(api.mutations().is_empty());

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert_eq!(
        api.mutations(),
        vec!["delete_review_comment(\"comment-1\",)"]
    );
}

#[gpui::test]
async fn enter_presses_the_focused_button_of_a_dialog(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut thread = review_thread(ReviewThreadState::Unresolved);
    thread.comments[0].viewer_can_delete = true;
    let comment_id = thread.comments[0].id.clone();
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread]);
    cx.update(|_, cx| crate::actions::bind_keys(cx));
    api.push_approve_pull_request(Ok(()));
    let press_enter_after = |tabs: usize, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        for _ in 0..tabs {
            cx.simulate_keystrokes("tab");
        }
        cx.simulate_keystrokes("enter");
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("enter").expect("keystroke"),
        });
        cx.run_until_parked();
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    };

    view.update_in(cx, |detail, window, cx| {
        detail.confirm_delete_review_comment(comment_id, window, cx);
    });
    press_enter_after(1, cx);
    view.update_in(cx, |detail, window, cx| {
        let mut mergeable = pull_request();
        mergeable.merge_capabilities.queue_state = MergeQueueState::Disabled;
        detail.set_pull_request(Some(mergeable));
        detail.confirm_merge_pull_request(&ConfirmMergePullRequest, window, cx);
    });
    press_enter_after(1, cx);
    assert!(api.mutations().is_empty(), "{:?}", api.mutations());
    assert!(!api.calls().iter().any(|call| call.contains("merge")));

    view.update_in(cx, |detail, window, cx| {
        detail.open_review_action_comment_dialog(ReviewActionCommentTarget::Approve, window, cx);
    });
    press_enter_after(2, cx);
    assert_eq!(api.mutations().len(), 1, "{:?}", api.mutations());
}

#[gpui::test]
async fn failed_comment_delete_keeps_the_comment_and_reports_the_error(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut thread = review_thread(ReviewThreadState::Unresolved);
    thread.comments[0].viewer_can_delete = true;
    let comment_id = thread.comments[0].id.clone();
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    let reports = DetailReports::record(&view, cx);
    api.push_delete_review_comment(Err(github_error("delete rejected")));

    view.update(cx, |detail, cx| {
        detail.delete_review_comment(comment_id, cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.review_state.comment_action_running());
        assert_eq!(detail.selected.reviews.review_threads(), &[thread.clone()]);
    });
    assert!(
        reports
            .errors()
            .iter()
            .any(|message| message.contains("delete rejected"))
    );
}

#[gpui::test]
async fn review_comment_shows_at_once_and_settles_after_refresh(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    let reports = DetailReports::record(&view, cx);
    api.push_create_pull_request_review_comment(Ok(()));
    enqueue_review_data(&api, vec![posted_thread("Needs a test.")]);

    view.update_in(cx, |detail, window, cx| {
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::SingleComment, cx);

        let threads = detail.selected.reviews.review_threads();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].range, Some(comment_range()));
        assert_eq!(threads[0].comments[0].body, "Needs a test.");
        assert_eq!(
            detail.review_state.review_composer_state.inline_composer(),
            None
        );
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.unresolved_threads),
            Some(1)
        );
    });
    assert_eq!(reports.status(), "Added comment locally on PR #7; syncing");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail.selected.reviews.review_threads(),
            &[posted_thread("Needs a test.")]
        );
        assert_eq!(detail.review_state.review_comment_error(), None);
    });
    assert_eq!(
        api.mutations(),
        vec![format!(
            "create_pull_request_review_comment(7, \"abc123\", {:?}, \"Needs a test.\")",
            comment_range()
        )]
    );
}

#[gpui::test]
async fn review_comment_failing_after_the_selection_moved_is_reported(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    let reports = DetailReports::record(&view, cx);
    api.push_create_pull_request_review_comment(Err(github_error("comment rejected")));
    let mut next_pull_request = pull_request();
    next_pull_request.number += 1;

    view.update_in(cx, |detail, window, cx| {
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::SingleComment, cx);
        detail.show_pull_request(next_pull_request, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        reports.errors(),
        vec![
            "Failed to submit review comment on PR #7: github transport failed: comment rejected"
                .to_string()
        ]
    );
}

#[gpui::test]
async fn failed_review_comment_leaves_a_reply_opened_meanwhile(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    api.push_create_pull_request_review_comment(Err(github_error("comment rejected")));

    view.update_in(cx, |detail, window, cx| {
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::SingleComment, cx);
        detail.open_review_thread_reply(thread.id.clone(), window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        let composer = &detail.review_state.review_composer_state;
        assert_eq!(composer.active_thread_reply(), Some(thread.id.as_str()));
        assert!(composer.inline_composer().is_none());
    });

    view.update_in(cx, |detail, window, cx| {
        detail.cancel_review_thread_reply(window, cx);
    });
    view.read_with(cx, |detail, cx| {
        let composer = &detail.review_state.review_composer_state;
        assert!(composer.line_comment_anchor().is_some());
        assert_eq!(composer.comment_input.read(cx).value(), "Needs a test.");
    });
}

#[gpui::test]
async fn failed_review_comment_stays_closed_over_a_commit_diff(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_create_pull_request_review_comment(Err(github_error("comment rejected")));

    view.update_in(cx, |detail, window, cx| {
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::SingleComment, cx);
        detail.select_commit("commit-sha".to_string(), cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(detail.showing_commit_diff());
        assert!(
            detail
                .review_state
                .review_composer_state
                .inline_composer()
                .is_none()
        );
    });
}

#[gpui::test]
async fn failed_review_comment_is_removed_and_reopens_the_composer(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_create_pull_request_review_comment(Err(github_error("comment rejected")));

    view.update_in(cx, |detail, window, cx| {
        let files = vec![numbered_diff_file("src/lib.rs", 3)];
        let diffs = parse_files(&files);
        detail.selected.detail.replace_diff_files(files, diffs);
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::SingleComment, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(detail.selected.reviews.review_threads().is_empty());
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.unresolved_threads),
            Some(0)
        );
        assert_eq!(
            detail
                .review_state
                .review_composer_state
                .inline_composer()
                .map(|composer| &composer.range),
            Some(&comment_range())
        );
        assert!(
            detail
                .review_state
                .review_comment_error()
                .is_some_and(|error| error.contains("comment rejected"))
        );
    });
}

#[gpui::test]
async fn starting_a_review_records_the_pending_review(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_start_pull_request_review(Ok("review-node".to_string()));
    enqueue_review_data(&api, vec![posted_thread("Needs a test.")]);

    view.update_in(cx, |detail, window, cx| {
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::StartReview, cx);

        assert!(detail.review_state.is_submitting_review_comment());
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.review_state.is_submitting_review_comment());
        assert_eq!(
            detail.selected.reviews.pending_review(),
            Some(&pending_review(1))
        );
        assert_eq!(
            detail.selected.reviews.review_threads(),
            &[posted_thread("Needs a test.")]
        );
    });
    assert_eq!(
        api.mutations(),
        vec![format!(
            "start_pull_request_review(\"pr-node\", \"abc123\", {:?}, \"Needs a test.\")",
            comment_range()
        )]
    );
}

#[gpui::test]
async fn adding_to_a_review_needs_a_pending_review(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());

    view.update_in(cx, |detail, window, cx| {
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::AddToReview, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(detail.selected.reviews.review_threads().is_empty());
        assert_eq!(
            detail.review_state.review_comment_error(),
            Some("Start a review before adding a review comment")
        );
    });
    assert!(!called(&api, "add_pending_review_thread"));
}

#[gpui::test]
async fn review_comment_request_reports_why_a_comment_cannot_be_sent(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());

    view.update_in(cx, |detail, window, cx| {
        let rejection = |detail: &PullRequestDetailView, body: &str| {
            detail
                .review_comment_request(ReviewCommentSubmission::SingleComment, body)
                .err()
        };
        assert_eq!(
            rejection(detail, "Needs a test."),
            Some("Select diff lines before commenting")
        );

        compose_review_comment(detail, "Needs a test.", window, cx);
        assert_eq!(rejection(detail, "Needs a test."), None);
        assert_eq!(
            rejection(detail, "  "),
            Some("Enter a comment before sending")
        );

        detail.set_pull_request(None);
        assert_eq!(
            rejection(detail, "Needs a test."),
            Some("Select a pull request before commenting")
        );
    });
}

#[gpui::test]
async fn failed_pending_review_comment_restores_the_comment_count(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_add_pending_review_thread(Err(github_error("comment rejected")));

    view.update_in(cx, |detail, window, cx| {
        detail
            .selected
            .reviews
            .set_pending_review(pending_review(1));
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::AddToReview, cx);

        assert_eq!(
            detail.selected.reviews.pending_review(),
            Some(&pending_review(2))
        );
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(detail.selected.reviews.review_threads().is_empty());
        assert_eq!(
            detail.selected.reviews.pending_review(),
            Some(&pending_review(1))
        );
    });
    assert!(called(&api, "add_pending_review_thread"));
}

fn submit_pending_review(
    view: &Entity<PullRequestDetailView>,
    pending_review: PendingReviewSession,
    summary: &str,
    cx: &mut VisualTestContext,
) {
    view.update_in(cx, |detail, window, cx| {
        detail.selected.reviews.set_pending_review(pending_review);
        let input = detail
            .review_state
            .review_composer_state
            .pending_review_body_input
            .clone();
        set_text(&input, summary, window, cx);
        detail.submit_pending_pull_request_review(
            SubmitPullRequestReviewEvent::Comment,
            None,
            window,
            cx,
        );
    });
}

#[gpui::test]
async fn submitting_a_pending_review_clears_it(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_submit_pull_request_review(Ok(()));

    submit_pending_review(&view, pending_review(1), "Summary", cx);

    view.read_with(cx, |detail, _| {
        assert!(detail.review_state.is_submitting_pending_review());
        assert!(detail.action_runtime.pull_request_action_running());
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert!(!detail.review_state.is_submitting_pending_review());
        assert!(!detail.action_runtime.pull_request_action_running());
        assert_eq!(detail.selected.reviews.pending_review(), None);
        assert_eq!(detail.review_state.pending_review_error(), None);
        assert!(
            detail
                .review_state
                .review_composer_state
                .pending_review_body_input
                .read(cx)
                .value()
                .is_empty()
        );
    });
    assert!(called(&api, "list_pull_request_reviews"));
    assert_eq!(
        api.mutations(),
        vec!["submit_pull_request_review(\"review-node\", Comment, Some(\"Summary\"))"]
    );
}

#[gpui::test]
async fn pending_approval_needs_an_open_pull_request_of_someone_else(cx: &mut TestAppContext) {
    let merged = PullRequest {
        state: PullRequestState::Merged,
        ..pull_request()
    };
    let own = PullRequest {
        author: "Octocat".to_string(),
        ..pull_request()
    };
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());

    for (pull_request, reason) in [(merged, "not open"), (own, "your own")] {
        view.update_in(cx, |detail, window, cx| {
            detail.context.login = Some("octocat".to_string());
            detail.set_pull_request(Some(pull_request));
            detail
                .selected
                .reviews
                .set_pending_review(pending_review(1));
            for event in [
                SubmitPullRequestReviewEvent::Approve,
                SubmitPullRequestReviewEvent::RequestChanges,
            ] {
                assert!(!detail.submit_pending_pull_request_review(event, None, window, cx));
                assert!(
                    detail
                        .review_state
                        .pending_review_error()
                        .is_some_and(|error| error.contains(reason))
                );
            }
        });
    }
    cx.run_until_parked();

    assert!(api.mutations().is_empty());
}

#[gpui::test]
async fn failed_pending_approval_reopens_its_dialog_with_its_text(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_submit_pull_request_review(Err(github_error("review rejected")));

    view.update_in(cx, |detail, window, cx| {
        detail
            .selected
            .reviews
            .set_pending_review(pending_review(1));
        detail.open_review_action_comment_dialog(ReviewActionCommentTarget::Approve, window, cx);
        detail
            .review_action_comment
            .input
            .update(cx, |input, cx| input.set_value("Looks good", window, cx));
        detail.submit_review_action_comment_dialog(window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert_eq!(
            detail.review_action_comment.target(),
            Some(ReviewActionCommentTarget::Approve)
        );
        assert_eq!(
            detail.review_action_comment.input.read(cx).value().as_ref(),
            "Looks good"
        );
    });
}

#[gpui::test]
async fn failed_pending_review_submission_keeps_the_review(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_submit_pull_request_review(Err(github_error("review rejected")));

    submit_pending_review(&view, pending_review(1), "Summary", cx);
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert!(!detail.review_state.is_submitting_pending_review());
        assert!(!detail.action_runtime.pull_request_action_running());
        assert_eq!(
            detail.selected.reviews.pending_review(),
            Some(&pending_review(1))
        );
        assert!(
            detail
                .review_state
                .pending_review_error()
                .is_some_and(|error| error.contains("review rejected"))
        );
        assert_eq!(
            detail
                .review_state
                .review_composer_state
                .pending_review_body_input
                .read(cx)
                .value()
                .as_ref(),
            "Summary"
        );
    });
}

#[gpui::test]
async fn empty_pending_review_is_rejected_without_a_request(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());

    submit_pending_review(&view, pending_review(0), "  ", cx);
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail.selected.reviews.pending_review(),
            Some(&pending_review(0))
        );
        assert_eq!(
            detail.review_state.pending_review_error(),
            Some("Add a review summary or at least one pending comment")
        );
    });
    assert!(!called(&api, "submit_pull_request_review"));
}

#[gpui::test]
async fn approving_with_a_pending_review_submits_that_review(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_submit_pull_request_review(Ok(()));

    view.update_in(cx, |detail, window, cx| {
        detail
            .selected
            .reviews
            .set_pending_review(pending_review(1));
        detail.run_pull_request_action(PullRequestAction::Approve { body: None }, window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.pending_review(), None);
    });
    assert_eq!(
        api.mutations(),
        vec!["submit_pull_request_review(\"review-node\", Approve, None)"]
    );
    assert!(!called(&api, "approve_pull_request"));
}

#[gpui::test]
async fn commit_diff_shows_no_threads_and_takes_no_line_comments(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, vec![posted_thread("Looks off")]);

    view.update(cx, |detail, cx| {
        detail.selected.active_commit_sha = Some("commit-sha".to_string());
        detail.start_review_line_selection(
            ReviewLineTarget {
                hunk_index: 0,
                line_index: 2,
                range: comment_range(),
            },
            cx,
        );

        assert!(detail.diff_review_threads().is_empty());
        assert!(
            detail
                .review_state
                .review_composer_state
                .line_selection()
                .is_none()
        );
    });
}

#[gpui::test]
async fn approve_dialog_text_goes_with_the_pending_review(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_submit_pull_request_review(Ok(()));

    view.update_in(cx, |detail, window, cx| {
        detail
            .selected
            .reviews
            .set_pending_review(pending_review(1));
        detail.run_pull_request_action(
            PullRequestAction::Approve {
                body: Some("Ship it".to_string()),
            },
            window,
            cx,
        );
    });
    cx.run_until_parked();

    assert_eq!(
        api.mutations(),
        vec!["submit_pull_request_review(\"review-node\", Approve, Some(\"Ship it\"))"]
    );
}

fn mergeable_pull_request() -> PullRequest {
    let mut pull_request = pull_request();
    pull_request.merge_capabilities = PullRequestMergeCapabilities {
        queue_state: MergeQueueState::Disabled,
        ..Default::default()
    };
    pull_request
}

fn merge_action() -> PullRequestAction {
    PullRequestAction::Merge {
        method: MergeMethod::Squash,
        bypass_requirements: false,
    }
}

#[gpui::test]
async fn merge_reports_success_and_failure(cx: &mut TestAppContext) {
    let success_api = Arc::new(FakeGitHubApi::default());
    success_api.push_merge_pull_request(Ok(()));
    let mut merged = mergeable_pull_request();
    merged.state = PullRequestState::Merged;
    success_api.push_pull_request_detail(Ok(merged));
    let (success_view, cx) = open_detail_view(cx, success_api.clone());
    let reports = DetailReports::record(&success_view, cx);

    success_view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(mergeable_pull_request()));
        detail.selected.merge_bypass_enabled = true;
        detail.run_pull_request_action(merge_action(), window, cx);

        assert!(detail.action_runtime.pull_request_action_running());
    });
    assert_eq!(reports.status(), "Merging PR #7");
    cx.run_until_parked();

    success_view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.pull_request_action_running());
        assert!(!detail.selected.merge_bypass_enabled);
        // The merged pull request leaves the open inbox, so only its own reload shows it.
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.state),
            Some(PullRequestState::Merged)
        );
    });
    assert_eq!(
        success_api.calls(),
        vec!["merge_pull_request", "get_pull_request"]
    );
    assert_eq!(
        success_api.mutations(),
        vec!["merge_pull_request(7, \"abc123\", Squash)"]
    );
    assert_eq!(reports.inbox_requests(), vec!["reload"]);

    let failure_api = Arc::new(FakeGitHubApi::default());
    failure_api.push_merge_pull_request(Err(github_error("merge rejected")));
    let (failure_view, cx) = open_detail_view(cx, failure_api);
    let reports = DetailReports::record(&failure_view, cx);

    failure_view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(mergeable_pull_request()));
        detail.run_pull_request_action(merge_action(), window, cx);
    });
    cx.run_until_parked();

    failure_view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.pull_request_action_running());
        assert!(
            reports
                .errors()
                .iter()
                .any(|error| error.contains("Failed to merge pull request"))
        );
    });
    assert!(
        reports
            .errors()
            .iter()
            .any(|message| message.contains("merge rejected"))
    );
    assert!(reports.inbox_requests().is_empty());
}

#[gpui::test]
async fn merge_confirmed_after_the_selection_moved_merges_nothing(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);
    let mut other = mergeable_pull_request();
    other.number = 8;

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(mergeable_pull_request()));
        let target = detail
            .selected_pull_request_detail_key()
            .expect("a pull request is open");
        detail.set_pull_request(Some(other));
        detail.merge_confirmed_pull_request(&target, window, cx);
    });
    cx.run_until_parked();

    assert!(api.mutations().is_empty());
    assert!(
        reports
            .errors()
            .iter()
            .any(|error| error.contains("Did not merge"))
    );
}

#[gpui::test]
async fn merge_is_blocked_while_threads_are_unresolved(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);

    view.update_in(cx, |detail, window, cx| {
        let mut pull_request = mergeable_pull_request();
        pull_request.unresolved_threads = 1;
        detail.set_pull_request(Some(pull_request));
        detail.run_pull_request_action(merge_action(), window, cx);

        assert!(!detail.action_runtime.pull_request_action_running());
    });
    cx.run_until_parked();

    assert_eq!(reports.errors().len(), 1);
    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn request_changes_sends_the_default_body_request(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_request_pull_request_changes(Ok(()));
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.run_pull_request_action(
            PullRequestAction::RequestChanges { body: None },
            window,
            cx,
        );
    });
    assert_eq!(reports.status(), "Requesting changes on PR #7");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.pull_request_action_running());
    });
    assert_eq!(api.calls()[0], "request_pull_request_changes");
    assert!(called(&api, "list_pull_request_reviews"));
    assert_eq!(
        api.mutations(),
        vec!["request_pull_request_changes(7, \"Changes requested from Harbor.\")"]
    );
}

#[gpui::test]
async fn trigger_build_refuses_a_pull_request_from_a_fork(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);
    let mut fork_pull_request = pull_request();
    fork_pull_request.is_cross_repository = true;

    view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(fork_pull_request));
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.run_workflow_action(WorkflowAction::DispatchBuild, cx);
    });
    cx.run_until_parked();

    assert!(api.mutations().is_empty());
    assert!(
        reports
            .errors()
            .iter()
            .any(|error| error.contains("from a fork"))
    );
}

#[gpui::test]
async fn rerun_failed_jobs_reports_success_and_failure(cx: &mut TestAppContext) {
    let success_api = Arc::new(FakeGitHubApi::default());
    success_api.push_rerun_failed_jobs(Ok(()));
    success_api.push_check_runs(Ok(Vec::new()));
    success_api.push_workflow_runs(Ok(vec![workflow_run()]));
    let (success_view, cx) = open_detail_view(cx, success_api.clone());
    let reports = DetailReports::record(&success_view, cx);

    success_view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.selected.detail.files_load.succeed();
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.run_workflow_action(WorkflowAction::RerunFailedJobs, cx);

        assert!(detail.action_runtime.workflow_action_running());
    });
    assert_eq!(reports.status(), "Requesting failed job rerun for CI");
    cx.run_until_parked();

    success_view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.workflow_action_running());
        // A rerun changes only the runs and their checks; the rest stays loaded.
        assert!(!detail.selected.detail.files_load.should_load());
    });
    assert_calls_unordered(
        success_api.calls(),
        vec![
            "rerun_failed_jobs",
            "list_check_runs",
            "list_workflow_runs_for_head",
        ],
    );

    let failure_api = Arc::new(FakeGitHubApi::default());
    failure_api.push_rerun_failed_jobs(Err(github_error("rerun rejected")));
    let (failure_view, cx) = open_detail_view(cx, failure_api);
    let reports = DetailReports::record(&failure_view, cx);

    failure_view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.run_workflow_action(WorkflowAction::RerunFailedJobs, cx);
    });
    cx.run_until_parked();

    failure_view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.workflow_action_running());
        assert!(
            reports
                .errors()
                .iter()
                .any(|error| error.contains("Failed to rerun failed jobs"))
        );
    });
}

/// The fixture's number in another repository, which only the full detail key tells apart.
fn pull_request_in_another_repository() -> PullRequest {
    PullRequest {
        repo: harbor_domain::RepoId::new("acme", "other"),
        ..mergeable_pull_request()
    }
}

fn review_reloads(api: &FakeGitHubApi) -> usize {
    api.calls()
        .iter()
        .filter(|call| *call == "list_review_threads")
        .count()
}

#[gpui::test]
async fn merge_result_for_another_selection_leaves_it_alone(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_merge_pull_request(Ok(()));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(mergeable_pull_request()));
        detail.run_pull_request_action(merge_action(), window, cx);
        detail.set_pull_request(Some(pull_request_in_another_repository()));
        detail.selected.merge_bypass_enabled = true;
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.pull_request_action_running());
        assert!(detail.selected.merge_bypass_enabled);
    });
    assert_eq!(api.calls(), vec!["merge_pull_request"]);
    assert_eq!(
        api.mutations(),
        vec!["merge_pull_request(7, \"abc123\", Squash)"]
    );
}

#[gpui::test]
async fn resolved_thread_result_for_another_selection_does_not_reload_reviews(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    api.push_resolve_review_thread(Ok(()));
    let reloads = review_reloads(&api);

    view.update(cx, |detail, cx| {
        detail.set_review_thread_resolved(thread.id.clone(), true, cx);
        detail.set_pull_request(Some(pull_request_in_another_repository()));
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.review_state.thread_action_running());
    });
    assert!(called(&api, "resolve_review_thread"));
    assert_eq!(review_reloads(&api), reloads);
}

#[gpui::test]
async fn submitted_pending_review_does_not_clear_another_selection(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_submit_pull_request_review(Ok(()));
    let other_review = PendingReviewSession {
        node_id: "other-review".to_string(),
        comment_count: 2,
    };

    submit_pending_review(&view, pending_review(1), "Summary", cx);
    view.update(cx, |detail, _| {
        detail.set_pull_request(Some(pull_request_in_another_repository()));
        detail
            .selected
            .reviews
            .set_pending_review(other_review.clone());
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.review_state.is_submitting_pending_review());
        assert_eq!(
            detail.selected.reviews.pending_review(),
            Some(&other_review)
        );
    });
    assert!(called(&api, "submit_pull_request_review"));
}

fn press_secondary_enter(input: &Entity<TextareaState>, cx: &mut VisualTestContext) {
    input.update(cx, |_, cx| {
        cx.emit(InputEvent::PressEnter {
            secondary: true,
            shift: false,
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
async fn command_enter_sends_a_line_comment_the_way_its_main_button_does(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    let input = view.read_with(cx, |detail, _| {
        detail
            .review_state
            .review_composer_state
            .comment_input
            .clone()
    });

    view.update_in(cx, |detail, window, cx| {
        compose_review_comment(detail, "First.", window, cx);
    });
    press_secondary_enter(&input, cx);
    view.update_in(cx, |detail, window, cx| {
        detail
            .selected
            .reviews
            .set_pending_review(pending_review(1));
        compose_review_comment(detail, "Second.", window, cx);
    });
    press_secondary_enter(&input, cx);

    let mutations = api.mutations();
    assert!(called(&api, "start_pull_request_review"), "{mutations:?}");
    assert!(called(&api, "add_pending_review_thread"), "{mutations:?}");
}

#[gpui::test]
async fn command_enter_sends_a_reply_an_edit_and_a_pending_review(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    let (reply_input, edit_input, summary_input) = view.read_with(cx, |detail, _| {
        let composer = &detail.review_state.review_composer_state;
        (
            composer.thread_reply_input.clone(),
            composer.comment_edit_input.clone(),
            composer.pending_review_body_input.clone(),
        )
    });
    api.push_submit_pull_request_review(Ok(()));

    view.update_in(cx, |detail, window, cx| {
        let comment = &thread.comments[0];
        detail.open_review_comment_edit(comment.id.clone(), comment.body.clone(), window, cx);
        set_text(&edit_input, "Reworded.", window, cx);
    });
    press_secondary_enter(&edit_input, cx);
    view.update_in(cx, |detail, window, cx| {
        detail.open_review_thread_reply(thread.id.clone(), window, cx);
        set_text(&reply_input, "Agreed.", window, cx);
    });
    press_secondary_enter(&reply_input, cx);
    view.update_in(cx, |detail, window, cx| {
        detail
            .selected
            .reviews
            .set_pending_review(pending_review(1));
        set_text(&summary_input, "Summary", window, cx);
    });
    press_secondary_enter(&summary_input, cx);

    let mutations = api.mutations();
    assert!(
        mutations.contains(&"update_review_comment(\"comment-1\", \"Reworded.\")".to_string()),
        "{mutations:?}"
    );
    assert!(
        mutations.iter().any(|call| call.contains("Agreed.")),
        "{mutations:?}"
    );
    assert!(
        mutations.contains(
            &"submit_pull_request_review(\"review-node\", Comment, Some(\"Summary\"))".to_string()
        ),
        "{mutations:?}"
    );
}

fn leave_diff_tab(detail: &mut PullRequestDetailView, cx: &mut Context<PullRequestDetailView>) {
    detail.selected.detail.files_load.succeed();
    detail.selected.detail.viewed_states_load.succeed();
    detail.selected.detail.apply_details_success();
    detail.active_tab = PanelTab::Diff;
    detail.cache_current_pull_request_detail_snapshot();
    detail.show_pull_request(pull_request_numbered(8), cx);
}

#[gpui::test]
async fn comment_posted_after_leaving_is_replaced_by_githubs_on_return(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
    api.push_create_pull_request_review_comment(Ok(()));
    view.update_in(cx, |detail, window, cx| {
        compose_review_comment(detail, "Needs a test.", window, cx);
        detail.submit_review_comment(ReviewCommentSubmission::SingleComment, cx);
        leave_diff_tab(detail, cx);
    });
    cx.run_until_parked();

    enqueue_review_data(&api, vec![posted_thread("Needs a test.")]);
    view.update(cx, |detail, cx| {
        detail.show_pull_request(pull_request(), cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail.selected.reviews.review_threads(),
            [posted_thread("Needs a test.")]
        );
    });
}

#[gpui::test]
async fn resolve_that_fails_after_leaving_is_undone_on_return(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    api.push_resolve_review_thread(Err(github_error("resolve failed")));
    view.update(cx, |detail, cx| {
        detail.set_review_thread_resolved(thread.id.clone(), true, cx);
        leave_diff_tab(detail, cx);
    });
    cx.run_until_parked();

    enqueue_review_data(&api, vec![thread.clone()]);
    view.update(cx, |detail, cx| {
        detail.show_pull_request(pull_request(), cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.review_threads(), [thread]);
    });
}

#[gpui::test]
async fn resolve_that_fails_after_a_new_head_is_undone(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let (view, cx) = open_detail_with_threads(cx, &api, vec![thread.clone()]);
    api.push_resolve_review_thread(Err(github_error("resolve failed")));
    enqueue_review_data(&api, vec![thread.clone()]);
    view.update(cx, |detail, cx| {
        detail.set_review_thread_resolved(thread.id.clone(), true, cx);
        let mut pushed = pull_request();
        pushed.head_sha = "pushed-head".to_string();
        detail.set_pull_request(Some(pushed));
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.review_threads(), [thread]);
    });
}

#[gpui::test]
async fn review_dialog_edits_the_pending_review_summary(cx: &mut TestAppContext) {
    for (typed, sent) in [
        (None, Some("Long summary")),
        (Some("Edited"), Some("Edited")),
        (Some(""), None),
    ] {
        let api = Arc::new(FakeGitHubApi::default());
        let (view, cx) = open_detail_with_threads(cx, &api, Vec::new());
        api.push_submit_pull_request_review(Ok(()));
        view.update_in(cx, |detail, window, cx| {
            detail
                .selected
                .reviews
                .set_pending_review(pending_review(1));
            let summary = detail
                .review_state
                .review_composer_state
                .pending_review_body_input
                .clone();
            set_text(&summary, "Long summary", window, cx);
            detail.open_review_action_comment_dialog(
                ReviewActionCommentTarget::Approve,
                window,
                cx,
            );
            let input = detail.review_action_comment.input.clone();
            assert_eq!(input.read(cx).value(), "Long summary");
            if let Some(typed) = typed {
                set_text(&input, typed, window, cx);
            }
            detail.submit_review_action_comment_dialog(window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            api.mutations(),
            [format!(
                "submit_pull_request_review{:?}",
                ("review-node", SubmitPullRequestReviewEvent::Approve, sent)
            )]
        );
    }
}

#[gpui::test]
async fn releasing_a_line_drag_outside_the_diff_ends_it(cx: &mut TestAppContext) {
    let (view, cx) = open_detail_window(cx, Arc::new(FakeGitHubApi::default()), |detail, cx| {
        let files = vec![DiffFile {
            patch: Some(format!("@@ -1,40 +1,40 @@\n{}", " line\n".repeat(40))),
            ..numbered_diff_file("src/lib.rs", 1)
        }];
        let diffs = parse_files(&files);
        detail.set_pull_request(Some(pull_request()));
        detail.selected.detail.replace_diff_files(files, diffs);
        detail.selected.detail.files_load.succeed();
        detail.active_tab = PanelTab::Diff;
        detail.sync_diff_list_items(cx);
    });
    cx.refresh().expect("test window should refresh");
    let diff = cx
        .debug_bounds("diff-horizontal-viewport")
        .expect("diff should be shown");
    let row = |index: f32| diff.origin + point(px(200.), px(54. + 20. * index));
    let above = diff.origin + point(px(200.), px(-10.));
    let drag = |from, to, end, cx: &mut VisualTestContext| {
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    };
    let commented_lines = |cx: &mut VisualTestContext| {
        view.read_with(cx, |detail, _| {
            detail
                .review_state
                .review_composer_state
                .inline_composer()
                .map(|composer| (composer.range.start_line, composer.range.line))
        })
    };

    drag(row(3.), row(5.), above, cx);
    let selected = commented_lines(cx);
    assert!(matches!(selected, Some((Some(start), end)) if start < end));

    // Only the release of a line drag counts, so the open comment stays.
    drag(above, row(1.), row(2.), cx);
    assert_eq!(commented_lines(cx), selected);

    // A new drag replaces it only once it is released.
    drag(row(1.), row(2.), row(2.), cx);
    assert_ne!(commented_lines(cx), selected);
}
