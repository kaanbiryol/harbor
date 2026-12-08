use crate::gpui_component::{
    ActiveTheme, Disableable, Icon, Sizable, StyledExt,
    button::{Button, ButtonVariants},
};
use gpui::{Context, IntoElement, div, prelude::*, px};

use crate::{
    actions::{SignInToGitHub, UseGitHubCli},
    icons::Octicon,
    visual::color,
    workspace::AppView,
};

use super::auth_preview::{render_auth_option_reason, render_signed_out_workspace_preview};

impl AppView {
    pub(super) fn render_signed_out_github_gate(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let oauth_reason = self.github_oauth_unavailable_reason();
        let cli_availability = self.github_cli_availability();
        let cli_retry = cli_availability.can_retry();
        let cli_label = if cli_retry {
            "Retry GitHub CLI"
        } else {
            "Use GitHub CLI"
        };

        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .border_1()
            .border_color(color::border())
            .bg(color::panel_background())
            .child(render_signed_out_workspace_preview(
                cx.theme().mono_font_family.clone(),
            ))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(360.))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .border_1()
                            .border_color(color::border_strong())
                            .bg(color::panel_background())
                            .shadow_lg()
                            .child(
                                div()
                                    .size(px(44.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(color::border_strong())
                                    .bg(color::row_selected_subtle())
                                    .child(Icon::new(Octicon::MarkGithub).large()),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_semibold()
                                    .text_color(color::text_primary())
                                    .child("Connect GitHub"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(color::text_muted())
                                    .child("Choose how Harbor should authenticate with GitHub."),
                            )
                            .child(
                                Button::new("github-auth-empty-state-sign-in")
                                    .accessibility_label("Continue with GitHub")
                                    .primary()
                                    .large()
                                    .icon(Octicon::MarkGithub)
                                    .child("Continue with GitHub")
                                    .w_full()
                                    .disabled(oauth_reason.is_some())
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.sign_in_to_github(&SignInToGitHub, window, cx);
                                    })),
                            )
                            .when_some(oauth_reason, |element, reason| {
                                element.child(render_auth_option_reason(reason))
                            })
                            .child(
                                Button::new("github-auth-empty-state-gh-cli")
                                    .accessibility_label(cli_label)
                                    .large()
                                    .icon(if cli_retry {
                                        Octicon::Sync
                                    } else {
                                        Octicon::Terminal
                                    })
                                    .child(cli_label)
                                    .w_full()
                                    .disabled(!cli_availability.can_use())
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.use_github_cli(&UseGitHubCli, window, cx);
                                    })),
                            )
                            .when_some(cli_availability.unavailable_reason(), |element, reason| {
                                if cli_retry {
                                    element.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .rounded_sm()
                                            .bg(color::warning_background())
                                            .p_2()
                                            .child(
                                                Icon::new(Octicon::Alert)
                                                    .small()
                                                    .flex_none()
                                                    .text_color(color::warning()),
                                            )
                                            .child(render_auth_option_reason(reason)),
                                    )
                                } else {
                                    element.child(render_auth_option_reason(reason))
                                }
                            }),
                    ),
            )
    }
}
