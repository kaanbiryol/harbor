use crate::gpui_component::{
    Icon, Root, Sizable, WindowExt,
    button::{Button, ButtonVariants},
};
use gpui::{Context, Window, div, prelude::*, px};

use crate::{
    actions::{ConfirmMergePullRequest, MergePullRequest, OpenSelectedPullRequest},
    icons::Octicon,
    palette::{palette_dialog, render_palette_hints, render_palette_title},
    pull_request_detail::PullRequestDetailView,
    visual::color,
    workspace::AppView,
};

impl AppView {
    pub(in crate::workspace) fn open_selected_pull_request(
        &mut self,
        _: &OpenSelectedPullRequest,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pull_request_inbox.is_visible()
            && let Some(pull_request) = self.selected_pull_request().cloned()
        {
            self.open_pull_request_value(pull_request, cx);
        }
    }
}

impl PullRequestDetailView {
    pub(in crate::workspace) fn confirm_merge_pull_request(
        &mut self,
        _: &ConfirmMergePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pr) = self.selected_pull_request() else {
            return;
        };
        if window.root::<Root>().flatten().is_none() {
            return;
        }
        let title = format!("Squash and merge #{}?", pr.number);
        let pull_request_title = pr.title.clone();
        let view = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, _| {
            palette_dialog(dialog, 520.)
                .on_ok({
                    let view = view.clone();
                    move |_, window, cx| {
                        view.update(cx, |view, cx| {
                            view.merge_pr(&MergePullRequest, window, cx);
                        });
                        true
                    }
                })
                .child(render_palette_title(
                    Icon::new(Octicon::GitPullRequest).text_color(color::success()),
                    title.clone(),
                ))
                .child(
                    div()
                        .px_3()
                        .py_3()
                        .text_sm()
                        .text_color(color::text_secondary())
                        .child(pull_request_title.clone()),
                )
                .child(
                    render_palette_hints(&[("↵", "Merge"), ("Esc", "Cancel")])
                        .h(px(44.))
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("cancel-merge-confirmation")
                                        .label("Cancel")
                                        .small()
                                        .ghost()
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("confirm-merge")
                                        .label("Squash and merge")
                                        .small()
                                        .primary()
                                        .on_click({
                                            let view = view.clone();
                                            move |_, window, cx| {
                                                window.close_dialog(cx);
                                                view.update(cx, |view, cx| {
                                                    view.merge_pr(&MergePullRequest, window, cx);
                                                });
                                            }
                                        }),
                                ),
                        ),
                )
        });
    }
}
