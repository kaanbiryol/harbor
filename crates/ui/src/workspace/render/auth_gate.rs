use crate::gpui_component::{
    Disableable, Icon, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    spinner::Spinner,
};
use gpui::{Context, Div, IntoElement, div, img, prelude::*, px};

use crate::{
    actions::{SignInToGitHub, UseGitHubCli},
    icons::Octicon,
    visual::{Tone, color, font, layout, tone_colors},
    workspace::{AppView, GitHubAuthStatus, SignInSurface},
};

const BUTTON_HEIGHT: f32 = 36.;

impl AppView {
    /// The whole window below the title bar while nobody is signed in. Every step of signing in
    /// happens here.
    pub(super) fn render_github_auth_gate(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let step = match self.auth_status() {
            GitHubAuthStatus::Loading | GitHubAuthStatus::SignedIn { .. } => div()
                .debug_selector(|| "auth-gate-loading".to_string())
                .child(render_progress("Checking GitHub sign-in…")),
            GitHubAuthStatus::SigningIn { user_code, .. } => {
                self.render_device_code_step(user_code, cx)
            }
            GitHubAuthStatus::SignedOut | GitHubAuthStatus::MissingClientId => {
                self.render_sign_in_method_step(None, cx)
            }
            GitHubAuthStatus::Failed(error) => self.render_sign_in_method_step(Some(error), cx),
        };

        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_5()
            .p_4()
            .child(img("harbor.png").size(px(80.)))
            .child(
                step.w(layout::scaled(320.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_5(),
            )
    }

    fn render_sign_in_method_step(&self, error: Option<&String>, cx: &mut Context<Self>) -> Div {
        let oauth_reason = self.github_oauth_unavailable_reason();
        let cli_availability = self.github_cli_availability();
        let cli_retry = cli_availability.can_retry();
        let (cli_label, cli_icon) = if cli_retry {
            ("Retry GitHub CLI", Octicon::Sync)
        } else {
            ("Use GitHub CLI", Octicon::Terminal)
        };

        div()
            .debug_selector(|| "auth-gate-methods".to_string())
            .child(render_heading(
                "Connect to GitHub",
                "Sign in to load your pull requests.",
            ))
            .when_some(error, |element, error| {
                let colors = tone_colors(Tone::Danger);
                element.child(
                    div()
                        .debug_selector(|| "auth-gate-error".to_string())
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.background)
                        .text_sm()
                        .text_color(colors.text)
                        .child(format!("Couldn't sign in: {error}")),
                )
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        Button::new("auth-gate-github")
                            .accessibility_label("Continue with GitHub")
                            .primary()
                            .icon(Octicon::MarkGithub)
                            .child("Continue with GitHub")
                            .w_full()
                            .h(layout::scaled(BUTTON_HEIGHT))
                            .disabled(oauth_reason.is_some())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.sign_in_to_github(&SignInToGitHub, window, cx);
                            })),
                    )
                    .when_some(oauth_reason, |element, reason| {
                        element.child(render_method_reason(reason, false))
                    })
                    .child(
                        Button::new("auth-gate-github-cli")
                            .accessibility_label(cli_label)
                            .outline()
                            .icon(cli_icon)
                            .child(cli_label)
                            .w_full()
                            .h(layout::scaled(BUTTON_HEIGHT))
                            .disabled(!cli_availability.can_use())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.use_github_cli(&UseGitHubCli, window, cx);
                            })),
                    )
                    .when_some(cli_availability.unavailable_reason(), |element, reason| {
                        element.child(render_method_reason(reason, cli_retry))
                    }),
            )
    }

    fn render_device_code_step(&self, user_code: &str, cx: &mut Context<Self>) -> Div {
        div()
            .debug_selector(|| "auth-gate-device-code".to_string())
            .child(render_heading(
                "Enter this code on GitHub",
                "It's copied. Paste it in your browser.",
            ))
            .child(
                div()
                    .w_full()
                    .py_3()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color::border_strong())
                    .bg(color::input_background())
                    .text_center()
                    .text_2xl()
                    .font_family(font::MONO)
                    .font_semibold()
                    .child(user_code.to_string()),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("auth-gate-copy-code")
                            .accessibility_label("Copy device code")
                            .outline()
                            .icon(Octicon::Copy)
                            .child("Copy code")
                            .flex_1()
                            .h(layout::scaled(BUTTON_HEIGHT))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.copy_github_device_code(SignInSurface::Gate, cx);
                            })),
                    )
                    .child(
                        Button::new("auth-gate-open-github")
                            .accessibility_label("Open GitHub verification page")
                            .primary()
                            .icon(Octicon::LinkExternal)
                            .child("Open GitHub")
                            .flex_1()
                            .h(layout::scaled(BUTTON_HEIGHT))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.open_github_device_verification(SignInSurface::Gate, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(render_progress("Waiting for GitHub…"))
                    .child(
                        Button::new("auth-gate-cancel")
                            .accessibility_label("Cancel sign-in")
                            .ghost()
                            .small()
                            .child("Cancel")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.cancel_github_device_sign_in(cx);
                            })),
                    ),
            )
    }
}

fn render_heading(title: &'static str, description: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .text_center()
        .child(div().text_xl().font_semibold().child(title))
        .child(
            div()
                .text_sm()
                .text_color(color::text_muted())
                .child(description),
        )
}

fn render_progress(label: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .text_color(color::text_muted())
        .child(Spinner::new().small().color(color::text_muted().into()))
        .child(label)
}

fn render_method_reason(reason: &'static str, is_warning: bool) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .gap_1p5()
        .text_xs()
        .text_color(color::text_muted())
        .when(is_warning, |element| {
            element.child(
                Icon::new(Octicon::Alert)
                    .xsmall()
                    .flex_none()
                    .text_color(color::warning()),
            )
        })
        .child(div().min_w_0().text_center().child(reason))
}
