mod repository_switcher_rows;
mod switchers;

use crate::gpui_component::{Sizable, StyledExt, TitleBar, button::Button, tooltip::Tooltip};
use gpui::{Anchor, Context, IntoElement, Window, div, prelude::*, px};

use crate::{
    actions::{ClosePanel, SelectNextPullRequest, SelectPreviousPullRequest},
    icons::Octicon,
    visual::color,
    workspace::{AppView, inbox::inbox_mode_label},
};

impl AppView {
    fn header_repository_label(&self) -> String {
        self.current_repository()
            .map(|repository| repository.name.clone())
            .unwrap_or_else(|| "repository".to_string())
    }

    pub(super) fn render_title_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_fullscreen = window.is_fullscreen();
        let show_auth_control = self.github_auth_gate_visible();
        let is_pull_request_open = !show_auth_control && self.is_pull_request_open();
        let left_controls = div()
            .flex()
            .h_full()
            .min_w_0()
            .items_center()
            .gap_1()
            .when(show_auth_control, |element| {
                element.child(
                    div()
                        .when(!is_fullscreen, |element| element.pl_2())
                        .font_medium()
                        .text_color(color::text_secondary())
                        .child("Harbor"),
                )
            })
            .when(is_pull_request_open, |element| {
                element
                    .pl_2()
                    .gap_2()
                    .text_sm()
                    .text_color(color::text_muted())
                    .child(
                        div()
                            .id("pull-request-back-to-list")
                            .cursor_pointer()
                            .hover(|style| style.text_color(color::text_primary()))
                            .tooltip(|window, cx| {
                                Tooltip::new("Back to list")
                                    .action(&ClosePanel, None)
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.close_panel(&ClosePanel, window, cx);
                            }))
                            .child(inbox_mode_label(self.pull_request_inbox.mode())),
                    )
                    .children(self.selected_pull_request(cx).map(|pr| {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(render_breadcrumb_separator())
                            .child(
                                div()
                                    .text_color(color::text_secondary())
                                    .child(format!("#{}", pr.number)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .child(
                                        Button::new("previous-pull-request")
                                            .accessibility_label("Previous pull request")
                                            .icon(Octicon::ChevronUp)
                                            .xsmall()
                                            .outline()
                                            .tooltip_with_action(
                                                "Previous pull request",
                                                &SelectPreviousPullRequest,
                                                None,
                                            )
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.select_previous(
                                                    &SelectPreviousPullRequest,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("next-pull-request")
                                            .accessibility_label("Next pull request")
                                            .icon(Octicon::ChevronDown)
                                            .xsmall()
                                            .outline()
                                            .tooltip_with_action(
                                                "Next pull request",
                                                &SelectNextPullRequest,
                                                None,
                                            )
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.select_next(
                                                    &SelectNextPullRequest,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            )
                    }))
            });

        TitleBar::new()
            .bg(color::app_background())
            .border_color(color::border())
            .when(is_fullscreen, |title_bar| title_bar.pl(px(0.)))
            .child(
                div()
                    .flex()
                    .h_full()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pr_2()
                    .child(left_controls)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(show_auth_control, |element| {
                                element.child(self.render_github_auth_control(Anchor::TopRight, cx))
                            })
                            .when(
                                !show_auth_control
                                    && self.notification_checks_enabled()
                                    && self.github_api.has_auth(),
                                |element| element.child(self.notification_inbox.clone()),
                            ),
                    ),
            )
    }
}

fn render_breadcrumb_separator() -> impl IntoElement {
    div().text_color(color::text_disabled()).child("›")
}
