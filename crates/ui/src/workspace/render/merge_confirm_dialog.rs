use crate::gpui_component::{
    Root, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogFooter,
};
use gpui::{Context, Window, div, prelude::*, px};

use crate::{
    actions::{ConfirmMergePullRequest, MergePullRequest, OpenSelectedPullRequest},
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
        if self.pull_request_inbox.is_visible() {
            self.open_pull_request(self.selected_pull_request_index(), cx);
        }
    }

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
            dialog
                .title(title.clone())
                .w(px(440.))
                .child(
                    div()
                        .text_sm()
                        .text_color(color::text_secondary())
                        .child(pull_request_title.clone()),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-merge-confirmation")
                                .label("Cancel")
                                .small()
                                .outline()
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
                )
        });
    }
}
