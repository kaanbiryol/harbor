use crate::gpui_component::{
    Icon, Root, Sizable, WindowExt,
    button::{Button, ButtonVariants},
};
use gpui::{Context, Window, div, prelude::*, px};
use harbor_domain::{PullRequestState, pull_request_signals::MergeBlocker};

use crate::{
    actions::{ConfirmMergePullRequest, MergePullRequest},
    icons::Octicon,
    pull_request_detail::{PullRequestDetailCacheKey, PullRequestDetailView},
    visual::color,
    widgets::palette_overlay::{palette_dialog, render_palette_hints, render_palette_title},
};

impl PullRequestDetailView {
    pub(crate) fn confirm_merge_pull_request(
        &mut self,
        _: &ConfirmMergePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pr) = self.selected_pull_request() else {
            return;
        };
        if pr.state != PullRequestState::Open {
            self.set_status(MergeBlocker::NotOpen.message(pr.number), cx);
            return;
        }
        if window.root::<Root>().flatten().is_none() {
            return;
        }
        let title = format!("Squash and merge #{}?", pr.number);
        let pull_request_title = pr.title.clone();
        let target = PullRequestDetailCacheKey::for_pull_request(pr);
        let view = cx.entity().clone();

        window.open_dialog(cx, move |dialog, _, _| {
            palette_dialog(dialog, 520.)
                .on_ok({
                    let view = view.clone();
                    let target = target.clone();
                    move |_, window, cx| {
                        view.update(cx, |view, cx| {
                            view.merge_confirmed_pull_request(&target, window, cx);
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
                                            let target = target.clone();
                                            move |_, window, cx| {
                                                window.close_dialog(cx);
                                                view.update(cx, |view, cx| {
                                                    view.merge_confirmed_pull_request(
                                                        &target, window, cx,
                                                    );
                                                });
                                            }
                                        }),
                                ),
                        ),
                )
        });
    }

    /// The dialog names the pull request it opened for; another one may be open by the time
    /// it is confirmed.
    pub(in crate::pull_request_detail) fn merge_confirmed_pull_request(
        &mut self,
        target: &PullRequestDetailCacheKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selected_pull_request_matches(target) {
            self.report_error(
                "Did not merge: the open pull request changed after this confirmation opened"
                    .to_string(),
                cx,
            );
            return;
        }
        self.merge_pr(&MergePullRequest, window, cx);
    }
}
