use crate::gpui_component::{Icon, Sizable, StyledExt, dialog::Dialog};
use gpui::{
    App, Div, IntoElement, MouseButton, MouseDownEvent, Rgba, SharedString, Stateful, Window,
    deferred, div, prelude::*, px, rgba,
};

use crate::{
    actions::DIALOG_BUTTONS_CONTEXT,
    visual::{color, layout},
};

pub(crate) fn render_key_hint(key: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px_1()
        .min_w(layout::scaled(16.))
        .flex()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(color::border_strong())
        .bg(color::elevated_background())
        .text_size(layout::scaled(11.))
        .line_height(layout::scaled(16.))
        .text_color(color::text_muted())
        .child(key.into())
}

/// The shortcut that sends a comment box, shown inside its button.
pub(crate) fn render_submit_key_hint() -> Div {
    div()
        .flex()
        .gap_1()
        .child(render_key_hint("⌘"))
        .child(render_key_hint("↵"))
}

/// A centered panel over the whole window, shared by pull request search and the command menu.
pub(crate) fn render_palette_overlay(
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    panel: impl IntoElement,
) -> impl IntoElement {
    // Matches the dialog overlay, so the palettes and dialogs dim the window alike.
    palette_layer(
        rgba(0x0000008c),
        move |_, window, cx| on_dismiss(window, cx),
        panel,
    )
}

pub(crate) fn palette_layer(
    backdrop: Rgba,
    on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    panel: impl IntoElement,
) -> impl IntoElement {
    deferred(
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_start()
            .justify_center()
            .pt(px(96.))
            .bg(backdrop)
            // Without this, the click that closes the palette also lands on the list below.
            .occlude()
            .on_mouse_down(MouseButton::Left, on_dismiss)
            .child(panel),
    )
    .with_priority(1)
}

pub(crate) fn palette_panel(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .occlude()
        .w(px(600.))
        .max_h(px(520.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded_lg()
        .border_1()
        .border_color(color::border_strong())
        .bg(color::elevated_background())
        .shadow_lg()
}

/// Frames a dialog like the search and command panels, so every modal shares one look.
pub(crate) fn palette_dialog(dialog: Dialog, width: f32) -> Dialog {
    dialog
        .close_button(false)
        .w(px(width))
        .margin_top(px(96.))
        .p_0()
        .gap_0()
        .bg(color::elevated_background())
        .border_color(color::border_strong())
}

/// The buttons of a palette-framed dialog, where Enter presses the focused one.
pub(crate) fn dialog_buttons() -> Div {
    div()
        .key_context(DIALOG_BUTTONS_CONTEXT)
        .ml_auto()
        .flex()
        .items_center()
        .gap_1()
}

/// The title row of a palette-framed dialog, matching the search field row of the palettes.
pub(crate) fn render_palette_title(icon: Icon, title: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .h(px(48.))
        .border_b_1()
        .border_color(color::border())
        .child(icon.small().flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_medium()
                .text_color(color::text_primary())
                .child(title.into()),
        )
}

pub(crate) fn render_palette_hints(hints: &[(&'static str, &'static str)]) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .h(px(32.))
        .border_t_1()
        .border_color(color::border())
        .text_xs()
        .text_color(color::text_muted())
        .children(hints.iter().map(|(key, label)| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(render_key_hint(*key))
                .child(*label)
        }))
}
