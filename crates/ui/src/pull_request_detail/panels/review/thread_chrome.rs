use crate::gpui_component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::{Textarea, TextareaState},
};
use gpui::{AnyElement, Entity, IntoElement, Pixels, div, prelude::*};
use harbor_domain::{ReviewComment, ReviewThread, ReviewThreadState};

use crate::widgets::{
    palette_overlay::render_submit_key_hint, render_composer_frame, render_inline_error,
};
use crate::{
    icons::Octicon,
    pull_request_detail::{PullRequestDetailView, ReviewCommentUiError, ReviewReactionAction},
    visual::{Tone, color, tone_colors},
    widgets::render_status_label,
};

use super::review_comment_action_visibility;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReviewThreadUiState {
    pub(crate) active_reply: bool,
    pub(crate) action_running: bool,
    pub(crate) reply_disabled: bool,
    pub(crate) is_resolved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReviewCommentUiState {
    pub(crate) can_update: bool,
    pub(crate) can_delete: bool,
    pub(crate) active_edit: bool,
    pub(crate) edit_submitting: bool,
    pub(crate) action_running: bool,
}

#[derive(Clone)]
pub(crate) struct ReviewCommentListRenderState<'a> {
    pub(crate) active_review_comment_edit: Option<&'a str>,
    pub(crate) review_comment_edit_input: Entity<TextareaState>,
    pub(crate) edit_body_empty: bool,
    pub(crate) is_submitting_edit: bool,
    pub(crate) edit_error: Option<&'a ReviewCommentUiError>,
    pub(crate) action_comment_id: Option<&'a str>,
    pub(crate) reaction_action: Option<&'a ReviewReactionAction>,
    pub(crate) view_entity: Entity<PullRequestDetailView>,
}

#[derive(Clone)]
pub(crate) struct ReviewThreadActionIds {
    pub(crate) reply_button: String,
    pub(crate) reply_debug_selector: String,
    pub(crate) toggle_button: String,
    pub(crate) toggle_debug_selector: String,
}

#[derive(Clone)]
pub(crate) struct ReviewThreadReplyComposerIds {
    pub(crate) cancel_button: String,
    pub(crate) cancel_debug_selector: String,
    pub(crate) submit_button: String,
    pub(crate) submit_debug_selector: String,
}

#[derive(Clone, Copy)]
pub(crate) enum ReviewThreadReplyComposerChrome {
    Inline,
    Panel,
}

pub(crate) struct ReviewThreadActionsState {
    pub(crate) ids: ReviewThreadActionIds,
    pub(crate) thread_id: String,
    pub(crate) active_reply: bool,
    pub(crate) is_resolved: bool,
    pub(crate) action_running: bool,
    pub(crate) view_entity: Entity<PullRequestDetailView>,
}

pub(crate) struct ReviewThreadReplyComposerState {
    pub(crate) ids: ReviewThreadReplyComposerIds,
    pub(crate) thread_id: String,
    pub(crate) input: Entity<TextareaState>,
    pub(crate) input_height: Pixels,
    pub(crate) disabled: bool,
    pub(crate) submitting: bool,
    pub(crate) error: Option<String>,
    pub(crate) chrome: ReviewThreadReplyComposerChrome,
    pub(crate) view_entity: Entity<PullRequestDetailView>,
}

impl ReviewThreadActionIds {
    pub(crate) fn inline(thread_id: &str) -> Self {
        Self {
            reply_button: format!("reply-thread-{thread_id}"),
            reply_debug_selector: format!("inline-review-reply-{thread_id}"),
            toggle_button: format!("toggle-thread-{thread_id}"),
            toggle_debug_selector: format!("inline-review-toggle-{thread_id}"),
        }
    }
}

impl ReviewThreadReplyComposerIds {
    pub(crate) fn inline(thread_id: &str) -> Self {
        Self {
            cancel_button: format!("cancel-thread-reply-{thread_id}"),
            cancel_debug_selector: format!("inline-review-reply-cancel-{thread_id}"),
            submit_button: format!("submit-thread-reply-{thread_id}"),
            submit_debug_selector: format!("inline-review-reply-submit-{thread_id}"),
        }
    }

    pub(crate) fn overview(thread_id: &str) -> Self {
        Self {
            cancel_button: format!("overview-cancel-thread-reply-{thread_id}"),
            cancel_debug_selector: format!("overview-cancel-thread-reply-{thread_id}"),
            submit_button: format!("overview-submit-thread-reply-{thread_id}"),
            submit_debug_selector: format!("overview-submit-thread-reply-{thread_id}"),
        }
    }
}

pub(crate) fn review_thread_ui_state(
    thread: &ReviewThread,
    active_reply_thread_id: Option<&str>,
    reply_body_empty: bool,
    action_thread_id: Option<&str>,
) -> ReviewThreadUiState {
    let active_reply = active_reply_thread_id == Some(thread.id.as_str());

    ReviewThreadUiState {
        active_reply,
        action_running: action_thread_id == Some(thread.id.as_str()),
        reply_disabled: reply_body_empty,
        is_resolved: thread.state == ReviewThreadState::Resolved,
    }
}

pub(crate) fn review_comment_ui_state(
    comment: &ReviewComment,
    active_review_comment_edit: Option<&str>,
    is_submitting_edit: bool,
    action_comment_id: Option<&str>,
) -> ReviewCommentUiState {
    let (can_update, can_delete) = review_comment_action_visibility(comment);
    let active_edit = active_review_comment_edit == Some(comment.id.as_str());

    ReviewCommentUiState {
        can_update,
        can_delete,
        active_edit,
        edit_submitting: active_edit && is_submitting_edit,
        action_running: action_comment_id == Some(comment.id.as_str()),
    }
}

pub(crate) fn render_review_thread_actions(state: ReviewThreadActionsState) -> impl IntoElement {
    let ReviewThreadActionsState {
        ids,
        thread_id,
        active_reply,
        is_resolved,
        action_running,
        view_entity,
    } = state;

    let reply_button = Button::new(ids.reply_button)
        .label(if active_reply { "Replying" } else { "Reply" })
        .xsmall();
    let reply_button = if active_reply {
        reply_button.outline()
    } else {
        reply_button.ghost()
    };

    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            reply_button
                .debug_selector({
                    let selector = ids.reply_debug_selector.clone();
                    move || selector.clone()
                })
                .on_click({
                    let view_entity = view_entity.clone();
                    let thread_id = thread_id.clone();
                    move |_, window, cx| {
                        view_entity.update(cx, |view, cx| {
                            view.open_review_thread_reply(thread_id.clone(), window, cx);
                        });
                    }
                }),
        )
        .child(render_review_thread_resolve_button(
            ids.toggle_button,
            ids.toggle_debug_selector,
            thread_id,
            is_resolved,
            action_running,
            view_entity,
        ))
}

/// Resolves or reopens a thread, in the diff and on the overview alike.
pub(crate) fn render_review_thread_resolve_button(
    id: String,
    debug_selector: String,
    thread_id: String,
    is_resolved: bool,
    action_running: bool,
    view_entity: Entity<PullRequestDetailView>,
) -> Button {
    // Color only the small icon so the action reads at a glance without loud fills.
    let icon = if is_resolved {
        Icon::new(Octicon::Undo).text_color(color::text_muted())
    } else {
        Icon::new(Octicon::Check).text_color(tone_colors(Tone::Success).text)
    };

    Button::new(id)
        .debug_selector(move || debug_selector.clone())
        .icon(icon)
        .label(if is_resolved { "Reopen" } else { "Resolve" })
        .xsmall()
        .ghost()
        .when(is_resolved, |button| button.text_color(color::text_muted()))
        .loading(action_running)
        .disabled(action_running)
        .on_click(move |_, _, cx| {
            // On the overview, the button sits in a row that toggles the thread.
            cx.stop_propagation();
            view_entity.update(cx, |view, cx| {
                view.set_review_thread_resolved(thread_id.clone(), !is_resolved, cx);
            });
        })
}

pub(crate) fn review_thread_state_presentation(
    state: ReviewThreadState,
) -> (&'static str, Tone, Octicon) {
    match state {
        ReviewThreadState::Unresolved => ("Unresolved", Tone::Warning, Octicon::CommentDiscussion),
        ReviewThreadState::Resolved => ("Resolved", Tone::Success, Octicon::CheckCircle),
    }
}

// Inline diff threads mute resolved threads so open discussions stand out in the diff.
pub(crate) fn render_review_thread_status_label(state: ReviewThreadState) -> AnyElement {
    let (label, tone, icon) = review_thread_state_presentation(state);
    if state != ReviewThreadState::Resolved {
        return render_status_label(icon, label, tone).into_any_element();
    }

    render_status_label(icon, label, Tone::Neutral)
        .text_color(color::text_disabled())
        .into_any_element()
}

pub(crate) fn render_review_thread_reply_composer(
    state: ReviewThreadReplyComposerState,
) -> impl IntoElement {
    let ReviewThreadReplyComposerState {
        ids,
        thread_id,
        input,
        input_height,
        disabled,
        submitting,
        error,
        chrome,
        view_entity,
    } = state;

    div()
        .when(
            matches!(chrome, ReviewThreadReplyComposerChrome::Inline),
            |element| {
                element
                    .border_t_1()
                    .border_color(color::border())
                    .bg(color::content_background())
                    .px_2()
                    .py_2()
            },
        )
        .child(
            render_composer_frame()
                .child(
                    Textarea::new(&input)
                        .w_full()
                        .h(input_height)
                        .appearance(false)
                        .bordered(false),
                )
                .when_some(error, |element, error| {
                    element.child(render_inline_error(error).px_2p5().pb_2())
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_1()
                        .pr_1()
                        .pb_1p5()
                        .child(
                            Button::new(ids.cancel_button)
                                .label("Cancel")
                                .small()
                                .ghost()
                                .disabled(submitting)
                                .debug_selector({
                                    let selector = ids.cancel_debug_selector.clone();
                                    move || selector.clone()
                                })
                                .on_click({
                                    let view_entity = view_entity.clone();
                                    move |_, window, cx| {
                                        view_entity.update(cx, |view, cx| {
                                            view.cancel_review_thread_reply(window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            Button::new(ids.submit_button)
                                .label("Send reply")
                                .child(render_submit_key_hint())
                                .small()
                                .outline()
                                .loading(submitting)
                                .disabled(disabled)
                                .debug_selector({
                                    let selector = ids.submit_debug_selector.clone();
                                    move || selector.clone()
                                })
                                .on_click({
                                    let view_entity = view_entity.clone();
                                    let thread_id = thread_id.clone();
                                    move |_, _, cx| {
                                        view_entity.update(cx, |view, cx| {
                                            view.submit_review_thread_reply(thread_id.clone(), cx);
                                        });
                                    }
                                }),
                        ),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::review_comment;

    #[test]
    fn derives_inline_review_comment_ui_state() {
        let mut comment = review_comment();
        comment.viewer_can_update = true;

        let state = review_comment_ui_state(&comment, Some("comment"), true, Some("other"));

        assert!(state.can_update);
        assert!(!state.can_delete);
        assert!(state.active_edit);
        assert!(state.edit_submitting);
        assert!(!state.action_running);

        let state = review_comment_ui_state(&comment, None, true, Some("comment"));

        assert!(!state.active_edit);
        assert!(!state.edit_submitting);
        assert!(state.action_running);
    }

    #[test]
    fn derives_inline_review_thread_reply_ui_state() {
        let thread = review_thread(ReviewThreadState::Unresolved);
        let state = review_thread_ui_state(&thread, Some("thread"), true, Some("thread"));

        assert!(state.active_reply);
        assert!(state.action_running);
        assert!(state.reply_disabled);
        assert!(!state.is_resolved);

        let state = review_thread_ui_state(&thread, Some("other"), true, None);

        assert!(!state.active_reply);
        assert!(state.reply_disabled);
    }

    fn review_thread(state: ReviewThreadState) -> ReviewThread {
        ReviewThread {
            comments_complete: true,
            is_outdated: false,
            id: "thread".to_string(),
            path: "src/app.rs".to_string(),
            range: None,
            state,
            comments: Vec::new(),
        }
    }
}
