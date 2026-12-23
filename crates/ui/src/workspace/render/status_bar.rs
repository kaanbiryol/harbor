use crate::gpui_component::{
    Icon, Sizable,
    button::{Button, ButtonVariants},
    progress::ProgressCircle,
    spinner::Spinner,
    status_bar::StatusBar,
    tooltip::Tooltip,
};
use gpui::{Context, IntoElement, SharedString, div, prelude::*};

use crate::{
    actions::{KEY_CONTEXT, RefreshView, ToggleSidebar},
    icons::Octicon,
    load_status::LoadStatus,
    visual::color,
    widgets::palette_overlay::render_key_hint,
    workspace::{AppView, MainView, PullRequestInboxMode},
};

use super::rate_limits::{
    GitHubRateLimitIndicator, github_rate_limit_indicator, github_rate_limit_indicator_color,
};

const SHOW_STATUS_BAR_RATE_LIMITS: bool = true;

impl AppView {
    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar_collapsed = self.inbox_ui.sidebar_collapsed;
        let sidebar_toggle_tooltip = if sidebar_collapsed {
            "Expand sidebar"
        } else {
            "Collapse sidebar"
        };
        let rate_limit_indicator = if SHOW_STATUS_BAR_RATE_LIMITS {
            let rate_limits = self.github_api.latest_rate_limits();
            let fallback_rate_limit = self.github_api.latest_rate_limit();
            github_rate_limit_indicator(&rate_limits, fallback_rate_limit.as_ref())
        } else {
            None
        };

        StatusBar::new()
            .bg(color::app_background())
            .text_color(color::text_muted())
            .border_t_1()
            .border_color(color::border())
            .when(!self.is_pull_request_open(), |element| {
                element.child(
                    Button::new("toggle-sidebar")
                        .accessibility_label(sidebar_toggle_tooltip)
                        .ghost()
                        .small()
                        .compact()
                        .icon(Icon::new(Octicon::Sidebar).text_color(color::text_muted()))
                        .tooltip_with_action(
                            sidebar_toggle_tooltip,
                            &ToggleSidebar,
                            Some(KEY_CONTEXT),
                        )
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.toggle_sidebar(&ToggleSidebar, window, cx);
                        })),
                )
            })
            .child(self.render_status_message(cx))
            .when(
                self.is_main_view_open(MainView::PullRequests)
                    || self.is_main_view_open(MainView::ForYou),
                |element| {
                    let lists_closed = self.main_view == MainView::PullRequests
                        && self.pull_request_inbox.mode() == PullRequestInboxMode::Closed;
                    element.right(render_list_key_hints(self.main_view, lists_closed))
                },
            )
            .when_some(self.render_error_log_control(cx), |element, control| {
                element.right(control)
            })
            .when_some(rate_limit_indicator, |element, indicator| {
                element.right(render_rate_limit_indicator(indicator))
            })
            .right(self.render_github_auth_control(cx))
    }

    fn render_status_message(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let inbox_load = self
            .is_main_view_open(MainView::PullRequests)
            .then_some(&self.pull_request_inbox.load);
        let (message, refreshing, inbox_error) = match inbox_load {
            Some(LoadStatus::Loading) => ("Refreshing inbox…", true, None),
            Some(LoadStatus::Failed(error)) => ("Couldn't refresh inbox", false, Some(error)),
            _ => (self.status.as_str(), false, None),
        };

        div()
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .gap_2()
            .when(refreshing, |status| {
                status
                    .debug_selector(|| "inbox-refresh-progress".to_string())
                    .child(Spinner::new().xsmall().color(color::text_muted().into()))
            })
            .when(inbox_error.is_some(), |status| {
                status.child(
                    Icon::new(Octicon::Alert)
                        .xsmall()
                        .text_color(color::warning()),
                )
            })
            .child(
                div()
                    .id("workspace-status-message")
                    .min_w_0()
                    .truncate()
                    .child(message.to_owned())
                    .when_some(inbox_error, |label, error| {
                        let error: SharedString = error.clone().into();
                        label.tooltip(move |window, cx| {
                            Tooltip::new(error.clone()).build(window, cx)
                        })
                    }),
            )
            .when(inbox_error.is_some(), |status| {
                status.child(
                    Button::new("retry-inbox-refresh")
                        .label("Retry")
                        .ghost()
                        .compact()
                        .xsmall()
                        .tooltip_with_action("Retry inbox refresh", &RefreshView, Some(KEY_CONTEXT))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.refresh_view(&RefreshView, window, cx);
                        })),
                )
            })
    }
}

fn render_list_key_hints(main_view: MainView, lists_closed: bool) -> impl IntoElement {
    let hint = |key: &'static str, label: &'static str| {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(render_key_hint(key))
            .child(div().pl_0p5().child(label))
    };

    div()
        .debug_selector(|| "inbox-key-hints".to_string())
        .flex_none()
        .flex()
        .items_center()
        .gap_4()
        .pr_2()
        .text_xs()
        .text_color(color::text_muted())
        .child(hint("↑↓", "Move"))
        .child(hint("↵", "Open"))
        .when(!lists_closed, |element| {
            element.child(
                div()
                    .debug_selector(|| "inbox-review-key-hints".to_string())
                    .flex()
                    .gap_4()
                    .child(hint("A", "Approve"))
                    .child(hint("M", "Merge")),
            )
        })
        .when(main_view == MainView::PullRequests, |element| {
            element
                .child(hint("C", "Check out"))
                .child(hint("⌘O", "Open on GitHub"))
                .child(hint("⌘P", "Search"))
        })
        .child(hint("⌘K", "Commands"))
}

fn render_rate_limit_indicator(indicator: GitHubRateLimitIndicator) -> impl IntoElement {
    let details = indicator.details;

    div()
        .id("github-rate-limit-indicator")
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size_5()
        .tooltip(move |window, cx| {
            let details = details.clone();
            Tooltip::element(move |_, _| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .whitespace_nowrap()
                    .children(details.iter().map(|detail| div().child(detail.clone())))
            })
            .build(window, cx)
        })
        .child(
            ProgressCircle::new("github-rate-limit-progress")
                .small()
                .value(indicator.value)
                .color(github_rate_limit_indicator_color(indicator.tone)),
        )
}
