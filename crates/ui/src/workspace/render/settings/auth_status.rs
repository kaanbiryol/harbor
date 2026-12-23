use crate::gpui_component::{Sizable, StyledExt, button::Button};
use gpui::{Entity, IntoElement, div, prelude::*};

use crate::{
    visual::{Tone, color, tone_colors},
    workspace::{AppView, AuthSwitchStatus, SignInSurface},
};

pub(super) fn render_auth_switch_status(
    status: AuthSwitchStatus,
    view: Entity<AppView>,
) -> impl IntoElement {
    let is_error = matches!(status, AuthSwitchStatus::Failed(_));
    div()
        .border_1()
        .border_color(if is_error {
            tone_colors(Tone::Danger).border
        } else {
            color::border()
        })
        .bg(if is_error {
            color::danger_background()
        } else {
            color::content_background()
        })
        .rounded_lg()
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_medium()
                .text_color(if is_error {
                    color::danger()
                } else {
                    color::text_primary()
                })
                .child(status.label()),
        )
        .child(
            div()
                .text_sm()
                .text_color(color::text_muted())
                .child(status.message()),
        )
        .when_some(
            waiting_oauth_status(status),
            |element, (user_code, verification_uri)| {
                element
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .bg(color::app_background())
                            .font_semibold()
                            .text_base()
                            .child(user_code),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(color::text_muted())
                            .child(verification_uri),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("settings-copy-github-oauth-code")
                                    .accessibility_label("Copy device code")
                                    .small()
                                    .outline()
                                    .child("Copy")
                                    .on_click({
                                        let view = view.clone();
                                        move |_, _, cx| {
                                            view.update(cx, |view, cx| {
                                                view.copy_github_device_code(
                                                    SignInSurface::Settings,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            )
                            .child(
                                Button::new("settings-open-github-oauth-code")
                                    .accessibility_label("Open GitHub verification page")
                                    .small()
                                    .outline()
                                    .child("Open")
                                    .on_click({
                                        let view = view.clone();
                                        move |_, _, cx| {
                                            view.update(cx, |view, cx| {
                                                view.open_github_device_verification(
                                                    SignInSurface::Settings,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            ),
                    )
            },
        )
}

fn waiting_oauth_status(status: AuthSwitchStatus) -> Option<(String, String)> {
    match status {
        AuthSwitchStatus::WaitingOAuth {
            user_code,
            verification_uri,
        } => Some((user_code, verification_uri)),
        _ => None,
    }
}
