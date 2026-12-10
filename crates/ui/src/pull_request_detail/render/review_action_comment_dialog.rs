use crate::gpui_component::{
    Disableable, Icon, Root, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    input::Textarea,
};
use gpui::{Context, Window, div, prelude::*, px};

use crate::{
    icons::Octicon,
    palette::{palette_dialog, render_palette_hints, render_palette_title},
    pull_request_detail::{PullRequestDetailView, ReviewActionCommentTarget},
    visual::color,
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn open_review_action_comment_dialog_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.root::<Root>().flatten().is_none() {
            return;
        }

        let view = cx.entity().clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let state = view.read(cx);
            let Some(target) = state.review_action_comment.target else {
                return dialog;
            };
            let title = match &state.review_action_comment.pull_request {
                Some(pull_request) => {
                    format!(
                        "{} · #{}",
                        target.title(),
                        pull_request.pull_request().number
                    )
                }
                None => target.title().to_string(),
            };
            let icon = match target {
                ReviewActionCommentTarget::Approve => {
                    Icon::new(Octicon::Check).text_color(color::success())
                }
                ReviewActionCommentTarget::RequestChanges => {
                    Icon::new(Octicon::CommentDiscussion).text_color(color::warning())
                }
            };
            let input = state.review_action_comment.input.clone();
            let body_empty = input.read(cx).value().trim().is_empty();
            let action_running = state.action_runtime.pull_request_action_kind()
                == Some(crate::actions::PullRequestActionKind::Review);
            let submit_disabled = state.action_runtime.pull_request_action_running()
                || (target.requires_body() && body_empty);

            palette_dialog(dialog, 560.)
                .on_close({
                    let view = view.clone();
                    move |_, _, cx| {
                        view.update(cx, |view, cx| view.close_review_action_comment_dialog(cx));
                    }
                })
                .child(render_palette_title(icon, title))
                .child(
                    div().px_3().py_2().child(
                        Textarea::new(&input)
                            .w_full()
                            .appearance(false)
                            .bordered(false),
                    ),
                )
                .child(
                    render_palette_hints(&[("⌘↵", target.submit_label()), ("Esc", "Cancel")])
                        .h(px(44.))
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("cancel-review-action-comment")
                                        .label("Cancel")
                                        .small()
                                        .ghost()
                                        .on_click({
                                            let view = view.clone();
                                            move |_, window, cx| {
                                                window.close_dialog(cx);
                                                view.update(cx, |view, cx| {
                                                    view.close_review_action_comment_dialog(cx)
                                                });
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("submit-review-action-comment")
                                        .label(target.submit_label())
                                        .small()
                                        .primary()
                                        .loading(action_running)
                                        .disabled(submit_disabled)
                                        .on_click({
                                            let view = view.clone();
                                            move |_, window, cx| {
                                                view.update(cx, |view, cx| {
                                                    view.submit_review_action_comment_dialog(
                                                        window, cx,
                                                    )
                                                });
                                            }
                                        }),
                                ),
                        ),
                )
        });
    }
}
