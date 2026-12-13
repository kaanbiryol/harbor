use crate::gpui_component::{
    Icon, Sizable,
    button::{Button, ButtonVariants},
    clipboard::Clipboard,
    popover::Popover,
    scroll::ScrollableElement,
};
use gpui::{Anchor, Context, IntoElement, div, prelude::*, px};

use crate::{
    date_time::natural_time_label,
    icons::Octicon,
    visual::color,
    widgets::{ImmediateTooltip, dropdown::dropdown_menu_surface},
    workspace::AppView,
};

impl AppView {
    /// The bottom-right error indicator; hidden until something fails.
    pub(super) fn render_error_log_control(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if self.error_log.is_empty() {
            return None;
        }

        let view = cx.entity();
        let count = self.error_log.len();
        let unseen = self.error_log.unseen() > 0;
        let tooltip = if count == 1 {
            "1 error".to_string()
        } else {
            format!("{count} errors")
        };
        let trigger = Button::new("error-log")
            .accessibility_label(tooltip.clone())
            .ghost()
            .small()
            .compact()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(if unseen {
                        color::danger()
                    } else {
                        color::text_muted()
                    })
                    .child(Icon::new(Octicon::Alert).xsmall())
                    .child(count.to_string()),
            );

        Some(
            Popover::new("error-log-popover")
                .appearance(false)
                .anchor(Anchor::BottomRight)
                .on_open_change({
                    let view = view.clone();
                    move |open, _, cx| {
                        if *open {
                            view.update(cx, |view, cx| {
                                view.error_log.mark_seen();
                                cx.notify();
                            });
                        }
                    }
                })
                .trigger(ImmediateTooltip::new("error-log-tooltip", tooltip, trigger))
                .content(move |_, _, popover_cx| render_error_log_panel(&view, popover_cx)),
        )
    }
}

fn render_error_log_panel(
    view: &gpui::Entity<AppView>,
    cx: &mut Context<crate::gpui_component::popover::PopoverState>,
) -> gpui::Div {
    let entries = view
        .read(cx)
        .error_log
        .entries()
        .cloned()
        .collect::<Vec<_>>();
    let clear_view = view.clone();
    let popover = cx.entity();

    dropdown_menu_surface(cx, 440.)
        .debug_selector(|| "error-log-panel".to_string())
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .h(px(40.))
                .border_b_1()
                .border_color(color::border())
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(color::text_primary())
                        .child("Errors"),
                )
                .child(
                    Button::new("clear-error-log")
                        .label("Clear")
                        .xsmall()
                        .ghost()
                        .on_click(move |_, window, cx| {
                            clear_view.update(cx, |view, cx| {
                                view.error_log.clear();
                                cx.notify();
                            });
                            popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                        }),
                ),
        )
        .child(
            div()
                .id("error-log-entries")
                .max_h(px(420.))
                .overflow_y_scrollbar()
                .children(entries.into_iter().map(|entry| {
                    let (title, detail) = entry.title_and_detail();
                    let title = title.to_string();
                    let detail = detail.map(str::to_string);
                    div()
                        .id(("error-log-entry", entry.id))
                        .flex()
                        .gap_2()
                        .px_3()
                        .py_2p5()
                        .border_b_1()
                        .border_color(color::border())
                        .child(
                            Icon::new(Octicon::XCircle)
                                .xsmall()
                                .flex_none()
                                .mt_0p5()
                                .text_color(color::danger()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_baseline()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_sm()
                                                .text_color(color::text_primary())
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_xs()
                                                .text_color(color::text_muted())
                                                .child(natural_time_label(entry.at)),
                                        ),
                                )
                                .when_some(detail, |element, detail| {
                                    element.child(
                                        div()
                                            .text_xs()
                                            .text_color(color::text_secondary())
                                            .child(detail),
                                    )
                                }),
                        )
                        .child(
                            Clipboard::new(("copy-error", entry.id))
                                .tooltip("Copy error")
                                .value(entry.message.clone()),
                        )
                })),
        )
}
