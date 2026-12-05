use crate::gpui_component::{Disableable, Icon, Sizable, StyledExt, button::Button};
use gpui::{AnyElement, Entity, IntoElement, div, prelude::*, px};

use crate::{
    actions::{SwitchGitHubAuthToGhCli, SwitchGitHubAuthToOAuth},
    icons::Octicon,
    visual::color,
    workspace::{AppView, GitHubAuthSource},
};

impl AppView {
    pub(super) fn render_auth_method_rows_for_dialog(
        &self,
        view: Entity<AppView>,
    ) -> impl IntoElement {
        render_auth_method_rows(self, view)
    }
}

fn render_auth_method_rows(view_state: &AppView, view: Entity<AppView>) -> impl IntoElement {
    let current_source = view_state.current_github_auth_source();
    let oauth_reason = if current_source == Some(GitHubAuthSource::OAuth) {
        None
    } else {
        view_state
            .github_oauth_unavailable_reason()
            .map(str::to_string)
    };
    let cli_reason = if current_source == Some(GitHubAuthSource::GhCli) {
        None
    } else {
        view_state
            .github_cli_availability()
            .unavailable_reason()
            .map(str::to_string)
    };

    let mut rows = div().flex().flex_col().child(
        div()
            .pb_1()
            .text_xs()
            .font_medium()
            .text_color(color::text_muted())
            .child("Sign-in method"),
    );

    rows = rows.child(render_auth_method_row(
        Octicon::MarkGithub,
        "GitHub OAuth",
        "Device login. Harbor stores the OAuth token in app credentials.",
        current_source == Some(GitHubAuthSource::OAuth),
        oauth_reason.as_deref(),
        render_auth_method_action(
            "settings-switch-github-oauth",
            "Switch to GitHub sign-in",
            current_source == Some(GitHubAuthSource::OAuth),
            oauth_reason.is_some(),
            {
                let view = view.clone();
                move |_, window, cx| {
                    view.update(cx, |view, cx| {
                        view.switch_github_auth_to_oauth(&SwitchGitHubAuthToOAuth, window, cx);
                    });
                }
            },
        ),
    ));

    rows = rows.child(render_auth_method_row(
        Octicon::Terminal,
        "GitHub CLI",
        "Reuse your authenticated gh session. Harbor does not copy its token.",
        current_source == Some(GitHubAuthSource::GhCli),
        cli_reason.as_deref(),
        render_auth_method_action(
            "settings-switch-github-cli",
            "Switch to GitHub CLI",
            current_source == Some(GitHubAuthSource::GhCli),
            cli_reason.is_some(),
            move |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.switch_github_auth_to_gh_cli(&SwitchGitHubAuthToGhCli, window, cx);
                });
            },
        ),
    ));

    rows
}

fn render_auth_method_action(
    id: &'static str,
    accessibility_label: &'static str,
    selected: bool,
    disabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    if selected {
        render_current_auth_badge().into_any_element()
    } else {
        Button::new(id)
            .accessibility_label(accessibility_label)
            .small()
            .outline()
            .child("Switch")
            .disabled(disabled)
            .on_click(on_click)
            .into_any_element()
    }
}

fn render_current_auth_badge() -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(color::text_secondary())
        .child(
            Icon::new(Octicon::Check)
                .xsmall()
                .text_color(color::accent()),
        )
        .child("Current")
}

fn render_auth_method_row(
    icon: Octicon,
    title: &'static str,
    description: &'static str,
    selected: bool,
    disabled_reason: Option<&str>,
    action: impl IntoElement,
) -> impl IntoElement {
    div()
        .border_t_1()
        .border_color(color::border_subtle())
        .py_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(if selected {
                            color::accent()
                        } else {
                            color::text_secondary()
                        })
                        .child(Icon::new(icon).small()),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .font_medium()
                                .text_color(color::text_primary())
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color::text_muted())
                                .child(description),
                        )
                        .when_some(disabled_reason.map(str::to_string), |element, reason| {
                            element
                                .child(div().text_xs().text_color(color::warning()).child(reason))
                        }),
                ),
        )
        .child(div().flex_none().child(action))
}
