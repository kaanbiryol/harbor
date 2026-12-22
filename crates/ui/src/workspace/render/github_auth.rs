use crate::gpui_component::{
    Icon, Sizable, StyledExt,
    avatar::Avatar,
    button::{Button, ButtonVariants},
    list::ListItem,
    popover::Popover,
};
use gpui::{Anchor, AnyElement, App, Context, Entity, IntoElement, div, prelude::*, px};

use crate::{
    actions::SignOutOfGitHub,
    icons::Octicon,
    people::avatar_url,
    visual::color,
    widgets::{ImmediateTooltip, dropdown::dropdown_menu_surface},
    workspace::{AppView, GitHubAuthSource, GitHubAuthStatus},
};

impl AppView {
    pub(super) fn render_github_auth_control(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().clone();
        let status = self.auth_status().clone();
        let trigger = render_github_auth_trigger(&status);

        Popover::new("github-auth-popover")
            .appearance(false)
            .anchor(Anchor::BottomRight)
            .open(self.github_auth_popover_open())
            .on_open_change({
                let view = view.clone();
                move |open, _window, cx| {
                    view.update(cx, |view, cx| {
                        if *open {
                            view.open_github_auth_popover(cx);
                        } else {
                            view.dismiss_github_auth_popover(cx);
                        }
                    });
                }
            })
            .trigger(trigger)
            .content(move |_, _window, popover_cx| {
                render_github_auth_popover(status.clone(), view.clone(), popover_cx)
            })
    }
}

fn render_github_auth_trigger(status: &GitHubAuthStatus) -> ImmediateTooltip<Button> {
    let (button, tooltip) = match status {
        GitHubAuthStatus::SignedIn { login, .. } => (
            Button::new("github-account")
                .accessibility_label("GitHub account")
                .ghost()
                .small()
                .compact()
                .rounded(px(999.0))
                .child(render_github_account_avatar(login.as_deref(), 16.0)),
            "GitHub account",
        ),
        _ => (
            Button::new("github-auth")
                .accessibility_label(status.label())
                .ghost()
                .small()
                .compact()
                .icon(Octicon::MarkGithub)
                .child(status.label()),
            status.label(),
        ),
    };

    ImmediateTooltip::new("github-auth-tooltip", tooltip, button)
}

fn render_github_auth_popover(
    status: GitHubAuthStatus,
    view: Entity<AppView>,
    cx: &App,
) -> AnyElement {
    match status {
        GitHubAuthStatus::SignedIn { login, source } => {
            render_github_account_popover(login, source, view, cx).into_any_element()
        }
        GitHubAuthStatus::Failed(error) => {
            render_github_error_popover(error, cx).into_any_element()
        }
        // Signing in has the window to itself, without the status bar this opens from.
        GitHubAuthStatus::Loading
        | GitHubAuthStatus::SignedOut
        | GitHubAuthStatus::MissingClientId
        | GitHubAuthStatus::SigningIn { .. } => div().into_any_element(),
    }
}

fn render_github_error_popover(error: String, cx: &App) -> impl IntoElement {
    dropdown_menu_surface(cx, 300.0)
        .p_3()
        .child(div().text_sm().text_color(color::danger()).child(error))
}

fn render_github_account_popover(
    login: Option<String>,
    source: GitHubAuthSource,
    view: Entity<AppView>,
    cx: &App,
) -> impl IntoElement {
    let account_label = login
        .clone()
        .unwrap_or_else(|| "GitHub account".to_string());

    dropdown_menu_surface(cx, 200.0)
        .p_1()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1p5()
                .child(render_github_account_avatar(login.as_deref(), 24.0))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .font_medium()
                                .text_color(color::text_primary())
                                .child(account_label),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color::text_muted())
                                .child(source.label()),
                        ),
                ),
        )
        .child(
            div()
                .mt_1()
                .border_t_1()
                .border_color(color::border())
                .pt_1()
                .child(
                    render_github_account_menu_row(
                        "github-account-settings",
                        Octicon::Gear,
                        "Settings",
                        false,
                    )
                    .on_click({
                        let view = view.clone();
                        move |_, window, cx| {
                            view.update(cx, |view, cx| {
                                view.open_github_settings(window, cx);
                            });
                        }
                    }),
                ),
        )
        .child(
            render_github_account_menu_row(
                "github-account-sign-out",
                Octicon::ArrowRight,
                "Sign out",
                true,
            )
            .on_click(move |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.sign_out_of_github(&SignOutOfGitHub, window, cx);
                });
            }),
        )
}

fn render_github_account_menu_row(
    id: &'static str,
    icon: Octicon,
    label: &'static str,
    danger: bool,
) -> ListItem {
    let (text_color, icon_color) = if danger {
        (color::danger(), color::danger())
    } else {
        (color::text_primary(), color::text_muted())
    };

    ListItem::new(id)
        .h_7()
        .w_full()
        .px_2()
        .py_0()
        .rounded_xs()
        .text_sm()
        .text_color(text_color)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).xsmall().text_color(icon_color))
                .child(div().flex_1().child(label)),
        )
}

fn render_github_account_avatar(login: Option<&str>, size: f32) -> AnyElement {
    match login.and_then(avatar_url) {
        Some(avatar_url) => Avatar::new()
            .rounded_full()
            .src(avatar_url)
            .name(login.unwrap_or("GitHub").to_string())
            .with_size(px(size))
            .into_any_element(),
        None => Avatar::new()
            .rounded_full()
            .placeholder(Octicon::MarkGithub)
            .with_size(px(size))
            .into_any_element(),
    }
}
