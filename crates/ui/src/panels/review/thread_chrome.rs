use crate::gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::{Textarea, TextareaState},
};
use gpui::{AnyElement, Entity, IntoElement, Pixels, div, prelude::*};
use harbor_domain::{ReviewComment, ReviewThread, ReviewThreadState};

use crate::panels::render_inline_error;
use crate::{
    icons::Octicon,
    panels::chrome::render_status_pill,
    pull_request_detail::{PullRequestDetailView, ReviewCommentUiError, ReviewReactionAction},
    visual::{Tone, color},
};

use super::review_comment_action_visibility;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReviewThreadUiState {
    pub(crate) active_reply: bool,
    pub(crate) action_running: bool,
    pub(crate) reply_submitting: bool,
    pub(crate) reply_disabled: bool,
    pub(crate) reply_button_disabled: bool,
    pub(crate) is_resolved: bool,
    pub(crate) can_toggle_resolution: bool,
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
    pub(crate) reply_button_disabled: bool,
    pub(crate) is_resolved: bool,
    pub(crate) action_running: bool,
    pub(crate) can_toggle_resolution: bool,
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
    is_submitting_reply: bool,
    action_thread_id: Option<&str>,
) -> ReviewThreadUiState {
    let active_reply = active_reply_thread_id == Some(thread.id.as_str());
    let reply_submitting = active_reply && is_submitting_reply;

    ReviewThreadUiState {
        active_reply,
        action_running: action_thread_id == Some(thread.id.as_str()),
        reply_submitting,
        reply_disabled: reply_body_empty || reply_submitting,
        reply_button_disabled: is_submitting_reply,
        is_resolved: thread.state == ReviewThreadState::Resolved,
        can_toggle_resolution: thread.state != ReviewThreadState::Outdated,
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
        reply_button_disabled,
        is_resolved,
        action_running,
        can_toggle_resolution,
        view_entity,
    } = state;
    let toggle_label = if is_resolved { "Reopen" } else { "Resolve" };

    let reply_button = Button::new(ids.reply_button)
        .label(if active_reply { "Replying" } else { "Reply" })
        .xsmall()
        .disabled(reply_button_disabled);
    let reply_button = if active_reply {
        reply_button.primary()
    } else if is_resolved {
        reply_button.ghost()
    } else {
        reply_button.outline()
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
        .child({
            let button = Button::new(ids.toggle_button)
                .label(toggle_label)
                .xsmall()
                .loading(action_running)
                .disabled(!can_toggle_resolution || action_running);
            let button = if is_resolved {
                button.ghost()
            } else {
                button.outline()
            };
            let button = button.icon(if is_resolved {
                Octicon::Undo
            } else {
                Octicon::CheckCircle
            });

            button
                .debug_selector({
                    let selector = ids.toggle_debug_selector.clone();
                    move || selector.clone()
                })
                .on_click({
                    let view_entity = view_entity.clone();
                    let thread_id = thread_id.clone();
                    move |_, _, cx| {
                        view_entity.update(cx, |view, cx| {
                            view.set_review_thread_resolved(thread_id.clone(), !is_resolved, cx);
                        });
                    }
                })
        })
}

pub(crate) fn review_thread_state_presentation(
    state: ReviewThreadState,
) -> (&'static str, Tone, Octicon) {
    match state {
        ReviewThreadState::Unresolved => ("unresolved", Tone::Warning, Octicon::CommentDiscussion),
        ReviewThreadState::Resolved => ("resolved", Tone::Success, Octicon::CheckCircle),
        ReviewThreadState::Outdated => ("outdated", Tone::Neutral, Octicon::Clock),
    }
}

// Inline diff threads mute resolved threads so open discussions stand out in the diff.
pub(crate) fn render_review_thread_status_pill(state: ReviewThreadState) -> AnyElement {
    let (label, tone, _) = review_thread_state_presentation(state);
    if state != ReviewThreadState::Resolved {
        return render_status_pill(label, tone).into_any_element();
    }

    render_status_pill(label, Tone::Neutral)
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
            div()
                .w_full()
                .rounded_md()
                .border_1()
                .border_color(color::border())
                .px_2()
                .py_1()
                .child(
                    Textarea::new(&input)
                        .w_full()
                        .h(input_height)
                        .appearance(false)
                        .bordered(false),
                ),
        )
        .when_some(error, |element, error| {
            element.child(render_inline_error(error).pt_1())
        })
        .child(
            div()
                .pt_2()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(
                    Button::new(ids.cancel_button)
                        .label("Cancel")
                        .xsmall()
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
                        .xsmall()
                        .primary()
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
        let state = review_thread_ui_state(&thread, Some("thread"), false, true, Some("thread"));

        assert!(state.active_reply);
        assert!(state.action_running);
        assert!(state.reply_submitting);
        assert!(state.reply_disabled);
        assert!(state.reply_button_disabled);
        assert!(!state.is_resolved);
        assert!(state.can_toggle_resolution);

        let outdated_thread = review_thread(ReviewThreadState::Outdated);
        let state = review_thread_ui_state(&outdated_thread, Some("other"), true, true, None);

        assert!(!state.active_reply);
        assert!(!state.reply_submitting);
        assert!(state.reply_disabled);
        assert!(state.reply_button_disabled);
        assert!(!state.can_toggle_resolution);
    }

    fn review_thread(state: ReviewThreadState) -> ReviewThread {
        ReviewThread {
            comments_complete: true,
            id: "thread".to_string(),
            path: "src/app.rs".to_string(),
            range: None,
            state,
            comments: Vec::new(),
        }
    }
}
