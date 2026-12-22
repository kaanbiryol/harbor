use std::rc::Rc;

use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    popover::Popover,
    switch::Switch,
    tooltip::Tooltip,
};
use gpui::{App, Context, CursorStyle, IntoElement, Render, Window, div, prelude::*, px};
use harbor_domain::pull_request_signals::PullRequestInboxGroup;

use crate::{
    actions::{INBOX_SECTION_REORDER_CONTEXT, MoveInboxSectionDown, MoveInboxSectionUp},
    icons::Octicon,
    visual::color,
    widgets::dropdown::dropdown_menu_surface,
};

#[derive(Clone, Copy)]
pub(super) struct SectionOption {
    pub(super) group: PullRequestInboxGroup,
    pub(super) visible: bool,
}

pub(super) struct SectionOptions {
    /// In display order.
    pub(super) sections: Vec<SectionOption>,
    pub(super) customized: bool,
    pub(super) error: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) enum SectionChange {
    /// Moves a section to where another one is.
    Move {
        moved: PullRequestInboxGroup,
        target: PullRequestInboxGroup,
    },
    SetVisible(PullRequestInboxGroup, bool),
    Reset,
}

type OnSectionChange = Rc<dyn Fn(SectionChange, &mut App)>;

/// Moves the item of the group `moved` to where the one of `target` is.
pub(super) fn move_section<T>(
    items: &mut [T],
    group: impl Fn(&T) -> PullRequestInboxGroup,
    moved: PullRequestInboxGroup,
    target: PullRequestInboxGroup,
) {
    let from = items.iter().position(|item| group(item) == moved);
    let to = items.iter().position(|item| group(item) == target);
    if let (Some(from), Some(to)) = (from, to) {
        if from < to {
            items[from..=to].rotate_left(1);
        } else {
            items[to..=from].rotate_right(1);
        }
    }
}

/// The button that shows, hides and reorders the sections of the list called `name`.
pub(super) fn render_section_options(
    name: &'static str,
    disabled: bool,
    options: impl Fn(&App) -> SectionOptions + 'static,
    on_change: impl Fn(SectionChange, &mut App) + 'static,
) -> impl IntoElement {
    let on_change: OnSectionChange = Rc::new(on_change);

    Popover::new("inbox-customization")
        .anchor(gpui::Anchor::TopRight)
        .appearance(false)
        .trigger(
            Button::new("inbox-display-options")
                .accessibility_label(format!("{name} display options"))
                .icon(Octicon::Rows)
                .tooltip("Display options")
                .ghost()
                .small()
                .compact()
                .disabled(disabled),
        )
        .content(move |_, _, cx| {
            let SectionOptions {
                sections,
                customized,
                error,
            } = options(cx);
            let reset = on_change.clone();
            dropdown_menu_surface(cx, 248.)
                .debug_selector(|| "inbox-customization-popover".to_string())
                .border_color(color::border())
                .p_1()
                .child(
                    div()
                        .px_2()
                        .h_7()
                        .flex()
                        .items_center()
                        .text_xs()
                        .font_medium()
                        .text_color(color::text_muted())
                        .child(format!("{name} sections")),
                )
                .children(
                    (0..sections.len())
                        .filter_map(|index| render_section_control(index, &sections, &on_change)),
                )
                .when(customized, |element| {
                    element.child(
                        div()
                            .mt_1()
                            .pt_1()
                            .px_1()
                            .flex()
                            .border_t_1()
                            .border_color(color::border())
                            .child(
                                Button::new("reset-inbox-layout")
                                    .ghost()
                                    .small()
                                    .compact()
                                    .accessibility_label(format!("Reset {name} layout"))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(color::text_secondary())
                                            .child("Reset to default"),
                                    )
                                    .on_click(move |_, _, cx| reset(SectionChange::Reset, cx)),
                            ),
                    )
                })
                .when_some(error, |element, error| {
                    element.child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(color::danger())
                            .child(error),
                    )
                })
        })
}

fn render_section_control(
    index: usize,
    sections: &[SectionOption],
    on_change: &OnSectionChange,
) -> Option<impl IntoElement + use<>> {
    let SectionOption {
        group,
        visible: enabled,
    } = *sections.get(index)?;
    let label = group.label();
    let last_visible = enabled && sections.iter().filter(|section| section.visible).count() == 1;
    let neighbor = |offset| {
        index
            .checked_add_signed(offset)
            .and_then(|index| sections.get(index))
            .map(|section| section.group)
    };
    let (previous, next) = (neighbor(-1), neighbor(1));
    let move_up = on_change.clone();
    let move_down = on_change.clone();
    let drop_change = on_change.clone();
    let label_change = on_change.clone();
    let switch_change = on_change.clone();

    Some(
        div()
            .id(("inbox-section", group as usize))
            .debug_selector(move || format!("inbox-section-{}", group as usize))
            .h_8()
            .pl_1()
            .pr_2()
            .flex()
            .items_center()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(|style| style.bg(color::row_selected_subtle()))
            .drag_over::<DraggedSection>(move |style, dragged, _, _| {
                if dragged.0 == group {
                    style
                } else {
                    style
                        .bg(color::row_selected_active())
                        .border_color(color::accent().opacity(0.65))
                }
            })
            .on_drop(move |dragged: &DraggedSection, _, cx| {
                drop_change(
                    SectionChange::Move {
                        moved: dragged.0,
                        target: group,
                    },
                    cx,
                );
            })
            .child(
                div()
                    .id("reorder-inbox-section")
                    .debug_selector(move || format!("inbox-section-grip-{}", group as usize))
                    .size_6()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor(CursorStyle::OpenHand)
                    .focusable()
                    .tab_stop(true)
                    .key_context(INBOX_SECTION_REORDER_CONTEXT)
                    .aria_label(format!("Reorder {label} with the Up and Down arrow keys"))
                    .focus_visible(|style| style.bg(color::row_selected_active()))
                    .tooltip(|window, cx| {
                        Tooltip::new("Drag to reorder · ↑ / ↓ when focused").build(window, cx)
                    })
                    .on_drag(DraggedSection(group), |dragged, _, _, cx| {
                        cx.new(|_| *dragged)
                    })
                    .on_action(move |_: &MoveInboxSectionUp, _, cx| {
                        if let Some(target) = previous {
                            move_up(
                                SectionChange::Move {
                                    moved: group,
                                    target,
                                },
                                cx,
                            );
                        }
                    })
                    .on_action(move |_: &MoveInboxSectionDown, _, cx| {
                        if let Some(target) = next {
                            move_down(
                                SectionChange::Move {
                                    moved: group,
                                    target,
                                },
                                cx,
                            );
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children((0..3).map(|_| {
                                div().flex().gap(px(2.)).children((0..2).map(|_| {
                                    div().size(px(2.)).rounded_full().bg(color::text_muted())
                                }))
                            })),
                    ),
            )
            .child(
                div()
                    .id("inbox-section-label")
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .when(!last_visible, |element| {
                        element.cursor_pointer().on_click(move |_, _, cx| {
                            label_change(SectionChange::SetVisible(group, !enabled), cx)
                        })
                    })
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .text_color(if enabled {
                                color::text_primary()
                            } else {
                                color::text_muted()
                            })
                            .child(label),
                    ),
            )
            .child(
                Switch::new(("show-inbox-section", group as usize))
                    .small()
                    .color(color::accent().opacity(0.8))
                    .accessibility_label(format!("Show {label}"))
                    .checked(enabled)
                    .disabled(last_visible)
                    .when(last_visible, |switch| {
                        switch.tooltip("Keep at least one section visible")
                    })
                    .on_click(move |enabled, _, cx| {
                        switch_change(SectionChange::SetVisible(group, *enabled), cx)
                    }),
            ),
    )
}

#[derive(Clone, Copy)]
struct DraggedSection(PullRequestInboxGroup);

impl Render for DraggedSection {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .ml_4()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color::border_strong())
            .bg(color::elevated_background())
            .text_sm()
            .text_color(color::text_primary())
            .child(self.0.label())
    }
}
