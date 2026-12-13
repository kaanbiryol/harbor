use crate::gpui_component::{
    Disableable, Icon, Root, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    input::{Textarea, TextareaState},
    popover::{Popover, PopoverState},
    spinner::Spinner,
};
use gpui::{
    Anchor, AnyElement, App, ClipboardItem, Context, Div, Entity, IntoElement, Window, div,
    prelude::*, px,
};
use harbor_domain::ReviewComment;

use super::{
    reactions::render_review_reactions,
    thread_chrome::{ReviewCommentListRenderState, review_comment_ui_state},
};
use crate::widgets::render_inline_error;
use crate::{
    icons::Octicon,
    people::render_time_metadata,
    pull_request_detail::{
        PullRequestDetailView, ReviewCommentUiError, review_comment_pending_sync,
    },
    visual::color,
    widgets::{
        ImmediateTooltip,
        dropdown::dropdown_menu_surface,
        palette_overlay::{palette_dialog, render_palette_hints, render_palette_title},
    },
};

pub(crate) struct ReviewCommentContentState<'a> {
    pub(crate) comment: &'a ReviewComment,
    pub(crate) thread_id: &'a str,
    /// The author's name, styled by the surface showing the comment.
    pub(crate) author: AnyElement,
    /// The comment text, shown unless the comment is being edited.
    pub(crate) body: AnyElement,
    /// Fades the comment, as in a resolved thread.
    pub(crate) dimmed: bool,
    pub(crate) comments: &'a ReviewCommentListRenderState<'a>,
}

/// Everything a review comment shows beside its avatar: who and when, its actions, then
/// its text or editor and its reactions. The overview and the inline diff thread share it
/// so a comment shows the same things in both.
pub(crate) fn render_review_comment_content(state: ReviewCommentContentState<'_>) -> Div {
    let ReviewCommentContentState {
        comment,
        thread_id,
        author,
        body,
        dimmed,
        comments,
    } = state;
    let ui_state = review_comment_ui_state(
        comment,
        comments.active_review_comment_edit,
        comments.is_submitting_edit,
        comments.action_comment_id,
    );
    let (metadata_color, body_color) = if dimmed {
        (color::text_disabled(), color::text_disabled())
    } else {
        (color::text_muted(), color::text_secondary())
    };
    let view_entity = comments.view_entity.clone();

    div()
        .min_w_0()
        .flex_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .child(author)
                        .child(render_time_metadata(
                            format!("review-comment-time-{}", comment.id),
                            comment.created_at,
                            comment.updated_at,
                            metadata_color,
                        ))
                        .when(review_comment_pending_sync(comment), |element| {
                            element.child(
                                div()
                                    .rounded_xs()
                                    .border_1()
                                    .border_color(color::border_strong())
                                    .bg(color::row_selected_subtle())
                                    .px_1()
                                    .text_color(color::accent())
                                    .child("Syncing…"),
                            )
                        }),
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
        .map(|element| {
            if ui_state.active_edit {
                element.child(render_review_comment_edit_composer(
                    comment.id.clone(),
                    comments.review_comment_edit_input.clone(),
                    comments.edit_body_empty,
                    ui_state.edit_submitting,
                    ReviewCommentUiError::message_for(comments.edit_error, &comment.id),
                    view_entity.clone(),
                ))
            } else {
                element.child(div().pt_2().text_sm().text_color(body_color).child(body))
            }
        })
        .child(render_review_reactions(
            comment,
            comments.reaction_action,
            view_entity,
        ))
}

struct ReviewCommentActionsMenuState {
    pub(crate) comment_id: String,
    pub(crate) thread_id: String,
    pub(crate) comment_body: String,
    pub(crate) comment_url: Option<String>,
    pub(crate) can_update: bool,
    pub(crate) can_delete: bool,
    pub(crate) active_edit: bool,
    pub(crate) edit_submitting: bool,
    pub(crate) action_running: bool,
    pub(crate) view_entity: Entity<PullRequestDetailView>,
}

fn render_review_comment_actions_menu(state: ReviewCommentActionsMenuState) -> impl IntoElement {
    let ReviewCommentActionsMenuState {
        comment_id,
        thread_id,
        comment_body,
        comment_url,
        can_update,
        can_delete,
        active_edit,
        edit_submitting,
        action_running,
        view_entity,
    } = state;

    Popover::new(format!("comment-actions-{comment_id}"))
        .appearance(false)
        .anchor(Anchor::TopRight)
        .trigger(ImmediateTooltip::new(
            format!("comment-actions-trigger-{comment_id}-tooltip"),
            "Comment actions",
            Button::new(format!("comment-actions-trigger-{comment_id}"))
                .accessibility_label("Comment actions")
                .icon(Octicon::KebabHorizontal)
                .xsmall()
                .compact()
                .ghost()
                .debug_selector({
                    let selector = format!("inline-review-comment-actions-{comment_id}");
                    move || selector.clone()
                }),
        ))
        .content(move |_, _window, popover_cx| {
            let popover: Entity<PopoverState> = popover_cx.entity().clone();

            dropdown_menu_surface(popover_cx, 176.0).p_0p5().child(
                div()
                    .flex()
                    .flex_col()
                    .when_some(comment_url.clone(), |element, comment_url| {
                        let view_entity = view_entity.clone();
                        element.child(
                            render_review_comment_action_button(
                                format!("copy-comment-link-{comment_id}"),
                                Octicon::Copy,
                                "Copy link",
                                false,
                                &popover,
                                move |_, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        comment_url.clone(),
                                    ));
                                    view_entity.update(cx, |view, cx| {
                                        view.set_status("Copied comment link", cx);
                                    });
                                },
                            )
                            .accessibility_label("Copy link")
                            .debug_selector({
                                let selector =
                                    format!("inline-review-comment-copy-link-{comment_id}");
                                move || selector.clone()
                            }),
                        )
                    })
                    .child({
                        let view_entity = view_entity.clone();
                        let thread_id = thread_id.clone();
                        let comment_body = comment_body.clone();
                        render_review_comment_action_button(
                            format!("quote-reply-comment-{comment_id}"),
                            Octicon::CommentDiscussion,
                            "Quote reply",
                            false,
                            &popover,
                            move |window, cx| {
                                view_entity.update(cx, |view, cx| {
                                    view.open_review_thread_quote_reply(
                                        thread_id.clone(),
                                        comment_body.clone(),
                                        window,
                                        cx,
                                    );
                                });
                            },
                        )
                        .accessibility_label("Quote reply")
                        .debug_selector({
                            let selector =
                                format!("inline-review-comment-quote-reply-{comment_id}");
                            move || selector.clone()
                        })
                    })
                    .when(can_update || can_delete, |element| {
                        element.child(div().my_0p5().border_t_1().border_color(color::border()))
                    })
                    .when(can_update, |element| {
                        let view_entity = view_entity.clone();
                        let edited_comment_id = comment_id.clone();
                        let comment_body = comment_body.clone();
                        element.child(
                            render_review_comment_action_button(
                                format!("edit-comment-{comment_id}"),
                                Octicon::Pencil,
                                "Edit",
                                false,
                                &popover,
                                move |window, cx| {
                                    view_entity.update(cx, |view, cx| {
                                        view.open_review_comment_edit(
                                            edited_comment_id.clone(),
                                            comment_body.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                },
                            )
                            .accessibility_label("Edit comment")
                            .disabled(active_edit || edit_submitting || action_running)
                            .debug_selector({
                                let selector = format!("inline-review-comment-edit-{comment_id}");
                                move || selector.clone()
                            }),
                        )
                    })
                    .when(can_delete, |element| {
                        let view_entity = view_entity.clone();
                        let deleted_comment_id = comment_id.clone();
                        element.child(
                            render_review_comment_action_button(
                                format!("delete-comment-{comment_id}"),
                                Octicon::Trash,
                                "Delete",
                                action_running,
                                &popover,
                                move |window, cx| {
                                    view_entity.update(cx, |view, cx| {
                                        view.confirm_delete_review_comment(
                                            deleted_comment_id.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                },
                            )
                            .accessibility_label("Delete comment")
                            .loading(action_running)
                            .disabled(action_running || edit_submitting),
                        )
                    }),
            )
        })
}

impl PullRequestDetailView {
    /// Deleting cannot be undone, so it asks first.
    pub(in crate::pull_request_detail) fn confirm_delete_review_comment(
        &mut self,
        comment_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.root::<Root>().flatten().is_none() {
            return;
        }
        let view = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let delete = {
                let view = view.clone();
                let comment_id = comment_id.clone();
                move |cx: &mut App| {
                    view.update(cx, |view, cx| {
                        view.delete_review_comment(comment_id.clone(), cx);
                    });
                }
            };
            palette_dialog(dialog, 420.)
                .on_ok({
                    let delete = delete.clone();
                    move |_, _, cx| {
                        delete(cx);
                        true
                    }
                })
                .child(render_palette_title(
                    Icon::new(Octicon::Trash).text_color(color::danger()),
                    "Delete this comment?",
                ))
                .child(
                    render_palette_hints(&[("↵", "Delete"), ("Esc", "Cancel")])
                        .h(px(44.))
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("cancel-delete-comment")
                                        .label("Cancel")
                                        .small()
                                        .ghost()
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("confirm-delete-comment")
                                        .label("Delete")
                                        .small()
                                        .danger()
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            delete(cx);
                                        }),
                                ),
                        ),
                )
        });
    }
}

/// One row of the menu. Running its action also closes the menu.
fn render_review_comment_action_button(
    id: String,
    icon: Octicon,
    label: &'static str,
    loading: bool,
    popover: &Entity<PopoverState>,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let popover = popover.clone();
    Button::new(id)
        .small()
        .ghost()
        .w_full()
        .justify_start()
        .child(render_review_comment_action_menu_item(icon, label, loading))
        .on_click(move |_, window, cx| {
            action(window, cx);
            popover.update(cx, |popover, cx| {
                popover.dismiss(window, cx);
            });
        })
}

fn render_review_comment_action_menu_item(
    icon: Octicon,
    label: &'static str,
    loading: bool,
) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .justify_start()
        .gap_2()
        .child(if loading {
            Spinner::new().small().into_any_element()
        } else {
            Icon::new(icon).small().into_any_element()
        })
        .child(div().min_w_0().flex_1().text_left().child(label))
}

fn render_review_comment_edit_composer(
    comment_id: String,
    review_comment_edit_input: Entity<TextareaState>,
    edit_body_empty: bool,
    edit_submitting: bool,
    edit_error: Option<String>,
    view_entity: Entity<PullRequestDetailView>,
) -> impl IntoElement {
    div()
        .child(
            div()
                .mt_2()
                .w_full()
                .border_1()
                .border_color(color::border_strong())
                .bg(color::input_background())
                .px_2()
                .py_1()
                .child(
                    Textarea::new(&review_comment_edit_input)
                        .w_full()
                        .appearance(false)
                        .bordered(false),
                ),
        )
        .when_some(edit_error, |element, error| {
            element.child(render_inline_error(error).pt_1())
        })
        .child(
            div()
                .pt_1()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(
                    Button::new(format!("cancel-comment-edit-{comment_id}"))
                        .label("Cancel")
                        .xsmall()
                        .ghost()
                        .disabled(edit_submitting)
                        .debug_selector({
                            let selector =
                                format!("inline-review-comment-edit-cancel-{comment_id}");
                            move || selector.clone()
                        })
                        .on_click({
                            let view_entity = view_entity.clone();
                            move |_, window, cx| {
                                view_entity.update(cx, |view, cx| {
                                    view.cancel_review_comment_edit(window, cx);
                                });
                            }
                        }),
                )
                .child(
                    Button::new(format!("save-comment-edit-{comment_id}"))
                        .label("Save")
                        .xsmall()
                        .primary()
                        .loading(edit_submitting)
                        .disabled(edit_body_empty || edit_submitting)
                        .debug_selector({
                            let selector = format!("inline-review-comment-edit-save-{comment_id}");
                            move || selector.clone()
                        })
                        .on_click({
                            let view_entity = view_entity.clone();
                            let comment_id = comment_id.clone();
                            move |_, _, cx| {
                                view_entity.update(cx, |view, cx| {
                                    view.submit_review_comment_edit(comment_id.clone(), cx);
                                });
                            }
                        }),
                ),
        )
}

pub(crate) fn review_comment_action_visibility(comment: &ReviewComment) -> (bool, bool) {
    (comment.viewer_can_update, comment.viewer_can_delete)
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::review_comment;

    use super::*;

    #[test]
    fn exposes_review_comment_action_visibility() {
        let mut comment = review_comment();

        assert_eq!(review_comment_action_visibility(&comment), (false, false));

        comment.viewer_can_update = true;
        comment.viewer_can_delete = true;

        assert_eq!(review_comment_action_visibility(&comment), (true, true));
    }
}
