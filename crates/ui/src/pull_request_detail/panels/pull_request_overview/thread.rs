use crate::gpui_component::{
    Disableable, Icon, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    input::TextareaState,
    list::ListItem,
};
use gpui::{AnyElement, Entity, IntoElement, SharedString, div, prelude::*, px};
use harbor_domain::{ReviewComment, ReviewThread, ReviewThreadState};

use crate::{
    icons::Octicon,
    labels::count_label,
    people::{render_avatar, render_profile_name, render_time_metadata},
    pull_request_detail::{
        PullRequestDetailView, ReviewCommentUiError, ReviewThreadUiError,
        panels::{
            ReviewCommentActionsMenuState, ReviewDiffPreview, render_review_comment_actions_menu,
            render_review_comment_edit_composer, render_review_diff_preview,
            render_review_reactions,
            review::thread_chrome::{
                ReviewCommentListRenderState, ReviewThreadReplyComposerChrome,
                ReviewThreadReplyComposerIds, ReviewThreadReplyComposerState,
                render_review_thread_reply_composer, review_comment_ui_state,
                review_thread_state_presentation, review_thread_ui_state,
            },
            review_thread_line_label,
        },
    },
    visual::{Tone, color, tone_colors},
    widgets::render_status_pill,
};

use super::timeline::{render_timeline_icon, render_timeline_row_with_node_offset};

pub(super) struct OverviewThreadRenderState<'a> {
    pub(super) thread: &'a ReviewThread,
    pub(super) index: usize,
    pub(super) expanded: bool,
    pub(super) active_review_thread_reply: Option<&'a str>,
    pub(super) reply_input: Entity<TextareaState>,
    pub(super) reply_body_empty: bool,
    pub(super) is_submitting_reply: bool,
    pub(super) reply_error: Option<&'a ReviewThreadUiError>,
    pub(super) action_thread_id: Option<&'a str>,
    pub(super) diff_preview: Option<ReviewDiffPreview>,
    pub(super) mono_font_family: SharedString,
    pub(super) comments: Vec<AnyElement>,
    pub(super) view_entity: Entity<PullRequestDetailView>,
}

pub(super) fn render_overview_thread(state: OverviewThreadRenderState<'_>) -> AnyElement {
    let OverviewThreadRenderState {
        thread,
        index,
        expanded,
        active_review_thread_reply,
        reply_input,
        reply_body_empty,
        is_submitting_reply,
        reply_error,
        action_thread_id,
        diff_preview,
        mono_font_family,
        comments,
        view_entity,
    } = state;
    let (status, tone, icon) = review_thread_state_presentation(thread.state);
    // The PR status card already flags open threads, so the timeline stays neutral.
    let tone = if tone == Tone::Warning {
        Tone::Neutral
    } else {
        tone
    };
    let ui_state = review_thread_ui_state(
        thread,
        active_review_thread_reply,
        reply_body_empty,
        is_submitting_reply,
        action_thread_id,
    );
    let reply_error = ReviewThreadUiError::message_for(reply_error, &thread.id);
    let diff_preview = expanded.then_some(diff_preview).flatten();
    let (directory, file_name) = match thread.path.rsplit_once('/') {
        Some((directory, file_name)) => (Some(format!("{directory}/")), file_name.to_string()),
        None => (None, thread.path.clone()),
    };
    let line_label = review_thread_line_label(thread);
    let summary = (!expanded).then(|| overview_thread_summary(thread));
    let thread_id = thread.id.clone();
    let selector = format!("overview-thread-card-{}", thread.id);
    let node_selector = format!("overview-thread-node-{}", thread.id);
    let toggle_selector = format!("overview-thread-toggle-{}", thread.id);
    let reply_field_thread_id = thread_id.clone();
    let reply_field_view = view_entity.clone();
    let composer_view = view_entity.clone();
    let toggle_view = view_entity.clone();
    let toggle_thread_id = thread_id.clone();
    let resolution_view = view_entity.clone();
    let resolution_thread_id = thread_id.clone();

    render_timeline_row_with_node_offset(
        div()
            .debug_selector(move || node_selector.clone())
            .relative()
            .child(render_timeline_icon(icon, tone))
            .child(
                div()
                    .absolute()
                    .top(px(11.5))
                    .left(px(24.0))
                    .w(px(6.0))
                    .h(px(1.0))
                    .bg(color::border()),
            )
            .into_any_element(),
        div()
            .debug_selector(move || selector.clone())
            .w_full()
            .min_w_0()
            .rounded_md()
            .border_1()
            .border_color(color::border())
            .bg(color::content_background())
            .child(
                div()
                    .debug_selector(move || toggle_selector.clone())
                    .w_full()
                    .child(
                        ListItem::new(("overview-thread", index))
                            .h(px(40.0))
                            .w_full()
                            .py_0()
                            .rounded_none()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(if expanded {
                                            Octicon::ChevronDown
                                        } else {
                                            Octicon::ChevronRight
                                        })
                                        .xsmall()
                                        .text_color(color::text_muted()),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .items_center()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_xs()
                                            .when_some(directory, |element, directory| {
                                                element.child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_color(color::text_muted())
                                                        .child(directory),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .font_medium()
                                                    .text_color(color::text_primary())
                                                    .child(file_name),
                                            )
                                            .when_some(line_label, |element, line_label| {
                                                element.child(
                                                    div()
                                                        .flex_none()
                                                        .pl_1()
                                                        .text_color(color::text_muted())
                                                        .child(line_label),
                                                )
                                            })
                                            .when_some(summary, |element, summary| {
                                                element.child(
                                                    div()
                                                        .min_w_0()
                                                        .pl_2()
                                                        .truncate()
                                                        .text_color(color::text_muted())
                                                        .child(summary),
                                                )
                                            }),
                                    ),
                            )
                            .suffix(move |_, _| {
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .when(ui_state.can_toggle_resolution, |element| {
                                        let selector = format!(
                                            "overview-toggle-thread-{resolution_thread_id}"
                                        );
                                        // Color only the small icon so the action reads at a glance without loud fills.
                                        let icon = if ui_state.is_resolved {
                                            Icon::new(Octicon::Undo).text_color(color::text_muted())
                                        } else {
                                            Icon::new(Octicon::Check)
                                                .text_color(tone_colors(Tone::Success).text)
                                        };
                                        let button = Button::new(selector.clone())
                                            .debug_selector(move || selector.clone())
                                            .icon(icon)
                                            .label(if ui_state.is_resolved {
                                                "Reopen"
                                            } else {
                                                "Resolve"
                                            })
                                            .xsmall()
                                            .ghost()
                                            .when(ui_state.is_resolved, |button| {
                                                button.text_color(color::text_muted())
                                            })
                                            .loading(ui_state.action_running)
                                            .disabled(ui_state.action_running);

                                        element.child(button.on_click({
                                            let resolution_view = resolution_view.clone();
                                            let resolution_thread_id = resolution_thread_id.clone();
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                resolution_view.update(cx, |view, cx| {
                                                    view.set_review_thread_resolved(
                                                        resolution_thread_id.clone(),
                                                        !ui_state.is_resolved,
                                                        cx,
                                                    );
                                                });
                                            }
                                        }))
                                    })
                                    .when(!ui_state.can_toggle_resolution, |element| {
                                        element.child(render_status_pill(status, tone))
                                    })
                            })
                            .on_click(move |_, _, cx| {
                                toggle_view.update(cx, |view, cx| {
                                    view.toggle_overview_thread_expansion(&toggle_thread_id, cx);
                                });
                            }),
                    ),
            )
            .when_some(diff_preview, move |element, preview| {
                let selector = format!("overview-thread-diff-{thread_id}");
                element.child(
                    div()
                        .debug_selector(move || selector.clone())
                        .w_full()
                        .min_w_0()
                        .border_t_1()
                        .border_color(color::border_subtle())
                        .child(render_review_diff_preview(
                            preview,
                            mono_font_family.clone(),
                        )),
                )
            })
            .when(expanded, |element| {
                element.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .border_t_1()
                        .border_color(color::border_subtle())
                        .children(comments),
                )
            })
            .when(expanded && !ui_state.active_reply, |element| {
                element.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .border_t_1()
                        .border_color(color::border_subtle())
                        .px_3()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new(format!("overview-reply-field-{reply_field_thread_id}"))
                                .accessibility_label("Reply")
                                .debug_selector({
                                    let selector =
                                        format!("overview-reply-field-{reply_field_thread_id}");
                                    move || selector.clone()
                                })
                                .child(div().w_full().text_left().child("Reply..."))
                                .small()
                                .outline()
                                .min_w_0()
                                .flex_1()
                                .justify_start()
                                .disabled(ui_state.reply_button_disabled)
                                .on_click(move |_, window, cx| {
                                    reply_field_view.update(cx, |view, cx| {
                                        view.open_review_thread_reply(
                                            reply_field_thread_id.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        ),
                )
            })
            .when(expanded && ui_state.active_reply, |element| {
                element.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .border_t_1()
                        .border_color(color::border_subtle())
                        .px_3()
                        .py_2()
                        .child(render_review_thread_reply_composer(
                            ReviewThreadReplyComposerState {
                                ids: ReviewThreadReplyComposerIds::overview(&thread.id),
                                thread_id: thread.id.clone(),
                                input: reply_input.clone(),
                                input_height: px(64.0),
                                disabled: ui_state.reply_disabled,
                                submitting: ui_state.reply_submitting,
                                error: reply_error.clone(),
                                chrome: ReviewThreadReplyComposerChrome::Panel,
                                view_entity: composer_view.clone(),
                            },
                        )),
                )
            })
            .into_any_element(),
        true,
        8.0,
    )
}

pub(super) struct OverviewThreadCommentRenderState<'a> {
    pub(super) comment: &'a ReviewComment,
    pub(super) index: usize,
    pub(super) thread_id: &'a str,
    pub(super) markdown: AnyElement,
    pub(super) comments: &'a ReviewCommentListRenderState<'a>,
}

pub(super) fn render_overview_thread_comment(
    state: OverviewThreadCommentRenderState<'_>,
) -> AnyElement {
    let OverviewThreadCommentRenderState {
        comment,
        index,
        thread_id,
        markdown,
        comments,
    } = state;
    let selector = format!("overview-thread-comment-{thread_id}-{index}");
    let edit_error = ReviewCommentUiError::message_for(comments.edit_error, &comment.id);
    let ui_state = review_comment_ui_state(
        comment,
        comments.active_review_comment_edit,
        comments.is_submitting_edit,
        comments.action_comment_id,
    );
    let view_entity = comments.view_entity.clone();

    div()
        .debug_selector(move || selector.clone())
        .w_full()
        .min_w_0()
        .flex()
        .items_start()
        .gap_2()
        .px_3()
        .py_3()
        .when(index > 0, |element| {
            element.border_t_1().border_color(color::border_subtle())
        })
        .child(render_avatar(
            &comment.author,
            comment.author_avatar_url.as_deref(),
            24.0,
        ))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .text_xs()
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    render_profile_name(
                                        format!("overview-thread-comment-author-{}", comment.id),
                                        &comment.author,
                                    )
                                    .font_semibold(),
                                )
                                .child(render_time_metadata(
                                    format!("overview-thread-comment-time-{}", comment.id),
                                    comment.created_at,
                                    comment.updated_at,
                                    color::text_muted(),
                                )),
                        )
                        .child(render_review_comment_actions_menu(
                            ReviewCommentActionsMenuState {
                                comment_id: comment.id.clone(),
                                thread_id: thread_id.to_string(),
                                comment_body: comment.body.clone(),
                                comment_url: comment.url.clone(),
                                can_update: ui_state.can_update,
                                can_delete: ui_state.can_delete,
                                active_edit: ui_state.active_edit,
                                edit_submitting: ui_state.edit_submitting,
                                action_running: ui_state.action_running,
                                view_entity: view_entity.clone(),
                            },
                        )),
                )
                .when(!ui_state.active_edit, |element| {
                    element.child(
                        div()
                            .pt_2()
                            .text_sm()
                            .text_color(color::text_secondary())
                            .child(markdown),
                    )
                })
                .when(ui_state.active_edit, |element| {
                    element.child(render_review_comment_edit_composer(
                        comment.id.clone(),
                        comments.review_comment_edit_input.clone(),
                        comments.edit_body_empty,
                        ui_state.edit_submitting,
                        edit_error,
                        view_entity.clone(),
                    ))
                })
                .child(render_review_reactions(
                    comment,
                    comments.reaction_action,
                    view_entity,
                )),
        )
        .into_any_element()
}

fn overview_thread_summary(thread: &ReviewThread) -> String {
    let comment_count = thread.comments.len();
    let comments = count_label(comment_count, "comment", "comments");
    match thread.state {
        ReviewThreadState::Resolved => format!("· {comments} · resolved"),
        ReviewThreadState::Outdated => format!("· {comments} · outdated"),
        ReviewThreadState::Unresolved => format!("· {comments}"),
    }
}

pub(super) fn overview_thread_expanded(
    state: ReviewThreadState,
    override_expanded: Option<bool>,
) -> bool {
    override_expanded.unwrap_or(state == ReviewThreadState::Unresolved)
}

#[cfg(test)]
mod tests {
    use harbor_domain::ReviewThreadState;

    use super::overview_thread_expanded;

    #[test]
    fn unresolved_threads_start_expanded_and_completed_threads_start_collapsed() {
        assert!(overview_thread_expanded(
            ReviewThreadState::Unresolved,
            None
        ));
        assert!(!overview_thread_expanded(ReviewThreadState::Resolved, None));
        assert!(!overview_thread_expanded(ReviewThreadState::Outdated, None));
        assert!(overview_thread_expanded(
            ReviewThreadState::Resolved,
            Some(true)
        ));
        assert!(!overview_thread_expanded(
            ReviewThreadState::Unresolved,
            Some(false)
        ));
    }
}
