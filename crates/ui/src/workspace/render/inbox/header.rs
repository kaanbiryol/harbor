use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
};
use gpui::{Context, IntoElement, div, prelude::*};

use crate::{
    icons::Octicon,
    visual::color,
    workspace::{AppView, PullRequestInboxCacheKey, PullRequestInboxMode},
};

impl AppView {
    pub(super) fn pull_request_inbox_mode_count(
        &self,
        mode: PullRequestInboxMode,
    ) -> Option<usize> {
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

    pub(in crate::workspace::render) fn render_pull_request_inbox_header(
        &self,
        current_mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .pl_5()
            .pr_3()
            .border_b_1()
            .border_color(color::border())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .child(
                                div()
                                    .font_medium()
                                    .text_color(color::text_primary())
                                    .child(current_mode.label()),
                            )
                            .children(self.pull_request_inbox_mode_count(current_mode).map(
                                |count| {
                                    div()
                                        .text_color(color::text_muted())
                                        .child(count.to_string())
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(self.render_pull_request_filters(cx))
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
}
