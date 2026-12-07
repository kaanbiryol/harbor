use crate::gpui_component::{
    Disableable, Icon, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    popover::Popover,
};
use gpui::{Anchor, Context, IntoElement, div, prelude::*};

use crate::{
    dropdown::{dropdown_menu_item, dropdown_menu_surface},
    icons::Octicon,
    visual::color,
    workspace::{AppView, PullRequestInboxCacheKey, PullRequestInboxMode},
};

impl AppView {
    fn pull_request_inbox_mode_count(&self, mode: PullRequestInboxMode) -> Option<usize> {
        let repository = self.repository_state.configured_repo()?;
        let key = PullRequestInboxCacheKey::new(repository.clone(), mode);

        if mode == self.pull_request_inbox.mode() {
            if self.has_active_pull_request_filters() {
                return self.pull_request_inbox.total_count();
            }
            return self
                .account
                .inbox_cache
                .stored_count(&key)
                .or_else(|| self.pull_request_inbox.total_count())
                .or_else(|| {
                    (!self.pull_request_inbox.has_next_page())
                        .then_some(self.pull_request_inbox.pull_requests.len())
                });
        }

        self.account.inbox_cache.snapshot_count(&key)
    }

    pub(super) fn render_pull_request_inbox_header(
        &self,
        current_mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(color::border())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(self.render_pull_request_inbox_mode_dropdown(current_mode, cx))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(self.render_pull_request_filters(cx))
                            .child(self.render_pull_request_inbox_search(cx))
                            .child(
                                Button::new("refresh-pull-request-inbox")
                                    .accessibility_label("Refresh pull requests")
                                    .ghost()
                                    .small()
                                    .compact()
                                    .icon(Octicon::Sync)
                                    .tooltip("Refresh pull requests")
                                    .loading(self.pull_request_inbox.load.is_loading())
                                    .disabled(!self.repository_state.has_configured_repo())
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.reload_pull_request_inbox(cx);
                                    })),
                            ),
                    ),
            )
            .when(self.has_active_pull_request_filters(), |element| {
                element.child(self.render_pull_request_filter_chips(cx))
            })
    }

    fn render_pull_request_inbox_mode_dropdown(
        &self,
        current_mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let modes =
            PullRequestInboxMode::ALL.map(|mode| (mode, self.pull_request_inbox_mode_count(mode)));
        let current_count = self.pull_request_inbox_mode_count(current_mode);
        let view = cx.entity().clone();

        Popover::new("pull-request-inbox-mode-popover")
            .appearance(false)
            .anchor(Anchor::TopLeft)
            .trigger(
                Button::new("pull-request-inbox-mode")
                    .accessibility_label("Pull request list")
                    .ghost()
                    .small()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_color(color::text_primary())
                            .font_medium()
                            .child(current_mode.label())
                            .when_some(current_count, |element, count| {
                                element.child(
                                    div()
                                        .font_normal()
                                        .text_color(color::text_muted())
                                        .child(count.to_string()),
                                )
                            })
                            .child(
                                Icon::new(Octicon::ChevronDown)
                                    .xsmall()
                                    .text_color(color::text_muted()),
                            ),
                    ),
            )
            .content(move |_, _, popover_cx| {
                let popover = popover_cx.entity().clone();
                dropdown_menu_surface(popover_cx, 200.0).p_1().children(
                    modes.iter().enumerate().map(|(index, (mode, count))| {
                        let mode = *mode;
                        let view = view.clone();
                        let popover = popover.clone();
                        dropdown_menu_item(
                            ("pull-request-inbox-mode-option", index),
                            mode.label(),
                            *count,
                            mode == current_mode,
                            false,
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            view.update(cx, |view, cx| {
                                view.select_pull_request_inbox_mode(mode, cx);
                            });
                            popover.update(cx, |popover, cx| {
                                popover.dismiss(window, cx);
                            });
                        })
                    }),
                )
            })
    }
}
