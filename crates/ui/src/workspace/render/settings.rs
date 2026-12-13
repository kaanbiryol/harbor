use crate::gpui_component::{
    Icon, Root, Selectable, Sizable, StyledExt, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogEntrance,
};
use gpui::{App, Context, Entity, IntoElement, Window, div, prelude::*, px};

use crate::{
    icons::Octicon,
    visual::color,
    widgets::palette_overlay::{palette_dialog, render_palette_hints, render_palette_title},
    workspace::{AppView, SettingsSection},
};

mod account;
mod auth_methods;
mod auth_status;
pub(super) mod preferences;

impl AppView {
    pub(in crate::workspace) fn open_settings_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.root::<Root>().flatten().is_none() {
            return;
        }

        let view = cx.entity().clone();
        let on_close_view = view.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            palette_dialog(dialog, 760.)
                // The default slides in from the top of the window, which feels heavy for a
                // settings panel; a short fade and settle reads as opening in place.
                .entrance(DialogEntrance::FadeSlide)
                .on_close({
                    let on_close_view = on_close_view.clone();
                    move |_, _, cx| {
                        on_close_view.update(cx, |view, cx| {
                            view.settings.open = false;
                            view.set_status("Closed settings".to_string(), cx);
                        });
                    }
                })
                .content({
                    let view = view.clone();
                    move |content, _, cx| {
                        content
                            .child(render_palette_title(
                                Icon::new(Octicon::Gear).text_color(color::text_muted()),
                                "Settings",
                            ))
                            .child(
                                div()
                                    .p_4()
                                    .child(render_settings_dialog_content(view.clone(), cx)),
                            )
                            .child(render_palette_hints(&[("Esc", "Close")]))
                    }
                })
        });
    }
}

fn render_settings_dialog_content(view: Entity<AppView>, cx: &mut App) -> impl IntoElement {
    let state = view.read(cx);
    let section = state.settings.section;
    let error = state.preferences.error.clone();
    let loading = state.preferences.loading;
    let content = match section {
        SettingsSection::GitHub => render_github_settings(view.clone(), cx).into_any_element(),
        _ => preferences::render_preferences(view.clone(), section, cx),
    };

    // A fixed height keeps the dialog from resizing as sections switch.
    div()
        .h(px(480.))
        .min_w_0()
        .flex()
        .gap_5()
        .child(
            div()
                .w(px(180.))
                .flex_none()
                .flex()
                .flex_col()
                .gap_0p5()
                .pr_3()
                .border_r_1()
                .border_color(color::border_subtle())
                .children(SettingsSection::ALL.map(|item| {
                    let view = view.clone();
                    // Button centers its own icon and label, so lay them out in a
                    // full-width child to align sidebar entries to the left.
                    Button::new(("settings-section", item as usize))
                        .accessibility_label(item.label())
                        .ghost()
                        .w_full()
                        .selected(item == section)
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(item.icon()).small())
                                .child(item.label()),
                        )
                        .on_click(move |_, _, cx| {
                            view.update(cx, |view, cx| {
                                view.settings.section = item;
                                cx.notify();
                            });
                        })
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_lg()
                        .font_semibold()
                        .text_color(color::text_primary())
                        .child(section.label()),
                )
                .when(loading, |element| {
                    element.child(
                        div()
                            .text_sm()
                            .text_color(color::text_muted())
                            .child("Loading settings…"),
                    )
                })
                .when_some(error, |element, error| {
                    element.child(div().text_sm().text_color(color::danger()).child(error))
                })
                .child(
                    div()
                        .id("settings-section-content")
                        .debug_selector(|| "settings-section-content".to_string())
                        .flex_1()
                        .min_h_0()
                        .pr_1()
                        .overflow_y_scroll()
                        .child(content),
                ),
        )
}

fn render_github_settings(view: Entity<AppView>, cx: &mut App) -> impl IntoElement {
    let view_state = view.read(cx);
    let auth_switch_status = view_state.auth_switch_status().cloned();
    let mut content = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_5()
        .child(view_state.render_github_settings_account_for_dialog(view.clone()));

    if let Some(status) = auth_switch_status {
        content = content.child(auth_status::render_auth_switch_status(status, view.clone()));
    }

    content.child(view_state.render_auth_method_rows_for_dialog(view.clone()))
}
