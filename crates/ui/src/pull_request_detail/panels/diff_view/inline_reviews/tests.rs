use crate::gpui_component::{Root, input::TextareaState};
use gpui::{
    Context, Entity, IntoElement, Modifiers, Render, TestAppContext, VisualTestContext, Window,
};
use harbor_domain::{ReviewCommentRange, ReviewSide, ReviewThreadState};

use crate::test_fixtures::review_thread as test_review_thread;
use crate::{
    pull_request_detail::{
        PullRequestDetailView, ReviewCommentUiError, ReviewLineTarget, ReviewReactionAction,
        ReviewThreadUiError,
    },
    test_support::init_test_theme,
};

use super::*;

#[test]
fn compacts_large_inline_review_threads() {
    assert_eq!(hidden_inline_review_comment_count(21), 0);
    assert_eq!(visible_inline_review_reply_start_index(21), 1);
    assert_eq!(hidden_inline_review_comment_count(125), 104);
    assert_eq!(visible_inline_review_reply_start_index(125), 105);
}

#[gpui::test]
async fn renders_comment_actions_for_every_comment(cx: &mut TestAppContext) {
    let (_, _, cx) = init_visual_review_test(cx);

    render_inline_review_harness(cx);
    assert!(
        cx.debug_bounds("inline-review-comment-actions-comment-1")
            .is_some()
    );
}

#[gpui::test]
async fn reply_button_opens_thread_reply_mode(cx: &mut TestAppContext) {
    let (view_entity, _, cx) = init_visual_review_test(cx);

    render_inline_review_harness(cx);
    let reply_bounds = cx
        .debug_bounds("inline-review-reply-thread-1")
        .expect("reply button should render");
    cx.simulate_click(reply_bounds.center(), Modifiers::none());

    assert_eq!(
        view_entity.read_with(cx, |view, _| view
            .review_state
            .review_composer_state
            .active_thread_reply()
            .map(str::to_string)),
        Some("thread-1".to_string())
    );
}

#[gpui::test]
async fn comment_edit_cancel_exits_edit_mode(cx: &mut TestAppContext) {
    let (view_entity, harness_entity, cx) = init_visual_review_test(cx);
    harness_entity.update(cx, |harness, cx| {
        harness.thread.comments[0].viewer_can_update = true;
        cx.notify();
    });

    cx.update(|window, app| {
        view_entity.update(app, |view, cx| {
            view.open_review_comment_edit(
                "comment-1".to_string(),
                "Please check this line.".to_string(),
                window,
                cx,
            );
        });
    });
    render_inline_review_harness(cx);
    let cancel_bounds = cx
        .debug_bounds("inline-review-comment-edit-cancel-comment-1")
        .expect("edit cancel button should render");
    cx.simulate_click(cancel_bounds.center(), Modifiers::none());

    assert!(view_entity.read_with(cx, |view, _| {
        view.review_state
            .review_composer_state
            .active_comment_edit()
            .is_none()
    }));
}

#[gpui::test]
async fn reply_box_grows_with_its_text(cx: &mut TestAppContext) {
    let (view_entity, _, cx) = init_visual_review_test(cx);
    let input = cx.update(|window, app| {
        view_entity.update(app, |view, cx| {
            view.open_review_thread_reply("thread-1".to_string(), window, cx);
            view.review_state
                .review_composer_state
                .thread_reply_input
                .clone()
        })
    });
    let send_button_top = |cx: &mut VisualTestContext| {
        render_inline_review_harness(cx);
        render_inline_review_harness(cx);
        cx.debug_bounds("inline-review-reply-submit-thread-1")
            .expect("reply box should render")
            .origin
            .y
    };
    let empty_top = send_button_top(cx);

    set_five_lines(&input, cx);

    assert!(send_button_top(cx) > empty_top + px(40.0));
}

#[gpui::test]
async fn line_comment_box_grows_with_its_text(cx: &mut TestAppContext) {
    init_test_theme(cx);
    let mut input = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view_entity = cx.new(|cx| {
            PullRequestDetailView::new(
                std::sync::Arc::new(crate::test_support::FakeGitHubApi::signed_out()),
                window,
                cx,
            )
        });
        input = Some(
            view_entity
                .read(cx)
                .review_state
                .review_composer_state
                .comment_input
                .clone(),
        );
        let harness = cx.new(|_| LineCommentHarness { view_entity });
        Root::new(harness, window, cx)
    });
    let input = input.expect("test comment input should be created");
    let height = |cx: &mut VisualTestContext| {
        render_inline_review_harness(cx);
        render_inline_review_harness(cx);
        cx.debug_bounds("line-comment-harness")
            .expect("comment box should render")
            .size
            .height
    };
    let empty_height = height(cx);

    set_five_lines(&input, cx);

    assert!(height(cx) > empty_height + px(20.0));
}

fn set_five_lines(input: &Entity<TextareaState>, cx: &mut VisualTestContext) {
    cx.update(|window, app| {
        input.update(app, |input, cx| {
            input.set_value("one\ntwo\nthree\nfour\nfive", window, cx);
        });
    });
}

struct LineCommentHarness {
    view_entity: Entity<PullRequestDetailView>,
}

impl Render for LineCommentHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let target = ReviewLineTarget {
            hunk_index: 0,
            line_index: 2,
            range: ReviewCommentRange {
                path: "src/lib.rs".to_string(),
                line: 3,
                side: ReviewSide::Right,
                start_line: None,
                start_side: None,
            },
        };
        let input = self
            .view_entity
            .read(cx)
            .review_state
            .review_composer_state
            .comment_input
            .clone();

        div()
            .debug_selector(|| "line-comment-harness".to_string())
            .child(render_review_composer_inline(ReviewComposerRenderState {
                composer: ReviewComposer {
                    range: target.range.clone(),
                    anchor: target,
                },
                has_pending_review: false,
                input,
                body_empty: true,
                is_submitting: false,
                error: None,
                line_number_width: 44.0,
                review_marker_width: 20.0,
                view_entity: self.view_entity.clone(),
            }))
    }
}

fn init_visual_review_test(
    cx: &mut TestAppContext,
) -> (
    Entity<PullRequestDetailView>,
    Entity<InlineReviewThreadHarness>,
    &mut VisualTestContext,
) {
    init_test_theme(cx);

    let mut view_entity = None;
    let mut harness_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            PullRequestDetailView::new(
                std::sync::Arc::new(crate::test_support::FakeGitHubApi::signed_out()),
                window,
                cx,
            )
        });
        let harness = cx.new(|_| InlineReviewThreadHarness {
            view_entity: view.clone(),
            thread: review_thread(),
        });
        view_entity = Some(view.clone());
        harness_entity = Some(harness.clone());
        Root::new(harness, window, cx)
    });

    (
        view_entity.expect("test detail view should be created"),
        harness_entity.expect("test inline review harness should be created"),
        cx,
    )
}

fn render_inline_review_harness(cx: &mut VisualTestContext) {
    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
}

struct InlineReviewThreadHarness {
    view_entity: Entity<PullRequestDetailView>,
    thread: ReviewThread,
}

impl Render for InlineReviewThreadHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_state = self
            .view_entity
            .read_with(cx, |view, app| ReviewThreadTestState {
                active_reply_thread_id: view
                    .review_state
                    .review_composer_state
                    .active_thread_reply()
                    .map(str::to_string),
                reply_input: view
                    .review_state
                    .review_composer_state
                    .thread_reply_input
                    .clone(),
                reply_body_empty: view
                    .review_state
                    .review_composer_state
                    .thread_reply_input
                    .read(app)
                    .value()
                    .trim()
                    .is_empty(),
                review_thread_reply_error: view.review_state.review_thread_reply_error().cloned(),
                action_thread_id: view
                    .review_state
                    .review_thread_action_thread_id()
                    .map(str::to_string),
                active_comment_edit_id: view
                    .review_state
                    .review_composer_state
                    .active_comment_edit()
                    .map(str::to_string),
                comment_edit_input: view
                    .review_state
                    .review_composer_state
                    .comment_edit_input
                    .clone(),
                edit_body_empty: view
                    .review_state
                    .review_composer_state
                    .comment_edit_input
                    .read(app)
                    .value()
                    .trim()
                    .is_empty(),
                is_submitting_edit: view.review_state.is_submitting_review_comment_edit(),
                review_comment_edit_error: view.review_state.review_comment_edit_error().cloned(),
                action_comment_id: view
                    .review_state
                    .review_comment_action_comment_id()
                    .map(str::to_string),
                reaction_action: view.review_state.review_reaction_action().cloned(),
            });
        let active_reply_thread_id = render_state.active_reply_thread_id.as_deref();
        let action_thread_id = render_state.action_thread_id.as_deref();
        let active_comment_edit_id = render_state.active_comment_edit_id.as_deref();
        let action_comment_id = render_state.action_comment_id.as_deref();
        let comments = ReviewCommentListRenderState {
            active_review_comment_edit: active_comment_edit_id,
            review_comment_edit_input: render_state.comment_edit_input.clone(),
            edit_body_empty: render_state.edit_body_empty,
            is_submitting_edit: render_state.is_submitting_edit,
            edit_error: render_state.review_comment_edit_error.as_ref(),
            action_comment_id,
            reaction_action: render_state.reaction_action.as_ref(),
            view_entity: self.view_entity.clone(),
        };

        render_review_thread_inline(ReviewThreadRenderState {
            thread: &self.thread,
            line_number_width: 44.0,
            suggestion_context: None,
            active_review_thread_reply: active_reply_thread_id,
            review_thread_reply_input: render_state.reply_input.clone(),
            reply_body_empty: render_state.reply_body_empty,
            reply_error: render_state.review_thread_reply_error.as_ref(),
            action_thread_id,
            comments: comments.clone(),
            view_entity: self.view_entity.clone(),
        })
        .into_element()
    }
}

struct ReviewThreadTestState {
    active_reply_thread_id: Option<String>,
    reply_input: Entity<TextareaState>,
    reply_body_empty: bool,
    review_thread_reply_error: Option<ReviewThreadUiError>,
    action_thread_id: Option<String>,
    active_comment_edit_id: Option<String>,
    comment_edit_input: Entity<TextareaState>,
    edit_body_empty: bool,
    is_submitting_edit: bool,
    review_comment_edit_error: Option<ReviewCommentUiError>,
    action_comment_id: Option<String>,
    reaction_action: Option<ReviewReactionAction>,
}

fn review_thread() -> ReviewThread {
    let mut thread = test_review_thread(ReviewThreadState::Unresolved);
    thread.comments[0].viewer_can_update = false;
    thread
}
