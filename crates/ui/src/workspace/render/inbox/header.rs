use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    popover::Popover,
    switch::Switch,
    tooltip::Tooltip,
};
use gpui::{Context, CursorStyle, Entity, IntoElement, Render, Window, div, prelude::*, px};
use harbor_domain::preferences::{InboxLayout, InboxSection};

use crate::{
    actions::{
        INBOX_SECTION_REORDER_CONTEXT, MoveInboxSectionDown, MoveInboxSectionUp,
        OpenPullRequestSearch,
    },
    icons::Octicon,
    visual::{color, layout},
    widgets::dropdown::dropdown_menu_surface,
    workspace::{AppView, PullRequestInboxCacheKey, PullRequestInboxMode, inbox::inbox_mode_label},
};

impl AppView {
    pub(super) fn pull_request_inbox_label(&self, mode: PullRequestInboxMode) -> &'static str {
        if mode == PullRequestInboxMode::Open && self.pull_request_inbox_has_hidden_sections() {
            "Inbox"
        } else {
            inbox_mode_label(mode)
        }
    }

    pub(super) fn pull_request_inbox_mode_count(
        &self,
        mode: PullRequestInboxMode,
    ) -> Option<usize> {
        let repository = self.repository_state.configured_repo()?;
        let key = PullRequestInboxCacheKey::new(repository.clone(), mode);

        if mode == self.pull_request_inbox.mode() {
            if self.has_active_pull_request_filters()
                || self.pull_request_inbox.pagination().has_open_sections()
            {
                return self.pull_request_inbox.total_count();
            }
            return self
                .account
                .inbox_cache
                .stored_count(&key)
                .or_else(|| self.pull_request_inbox.total_count())
                .or_else(|| {
                    (!self.pull_request_inbox.has_next_page())
                        .then_some(self.pull_request_inbox.rows().len())
                });
        }

        self.account.inbox_cache.snapshot_count(&key)
    }

    pub(in crate::workspace::render) fn render_pull_request_inbox_header(
        &self,
        current_mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .pl_5()
            .pr_3()
            .border_b_1()
            .border_color(color::border())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(self.render_inbox_view_chips(current_mode, cx))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("open-inbox-search")
                                    .accessibility_label("Search pull requests")
                                    .icon(Octicon::Search)
                                    .tooltip("Search pull requests (⌘P)")
                                    .ghost()
                                    .small()
                                    .compact()
                                    .disabled(self.current_repository().is_none())
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.open_pull_request_search(
                                            &OpenPullRequestSearch,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(self.render_pull_request_filters(cx))
                            .when(current_mode == PullRequestInboxMode::Open, |element| {
                                element.child(self.render_inbox_display_options(cx))
                            }),
                    ),
            )
            .when(self.has_active_pull_request_filters(), |element| {
                element.child(self.render_pull_request_filter_chips(cx))
            })
    }

    /// The views offered as chips. Review requests and the viewer's own pull requests are
    /// All open sections, opened from their section headers, so they only get a chip while open.
    fn inbox_view_chip_modes(
        &self,
        current_mode: PullRequestInboxMode,
    ) -> impl Iterator<Item = PullRequestInboxMode> {
        PullRequestInboxMode::ALL.into_iter().filter(move |&mode| {
            mode == current_mode
                || !matches!(
                    mode,
                    PullRequestInboxMode::NeedsReview | PullRequestInboxMode::Authored
                )
        })
    }

    fn render_inbox_view_chips(
        &self,
        current_mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("pull-request-views")
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .overflow_x_scroll()
            .children(self.inbox_view_chip_modes(current_mode).map(|mode| {
                let selected = mode == current_mode;
                let label = if mode == PullRequestInboxMode::Open {
                    self.pull_request_inbox_label(mode)
                } else {
                    inbox_mode_label(mode)
                };
                div()
                    .id(("pull-request-view", mode as usize))
                    .flex_none()
                    .h(layout::scaled(24.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .rounded(px(12.))
                    .text_sm()
                    .cursor_pointer()
                    .text_color(if selected {
                        color::text_primary()
                    } else {
                        color::text_secondary()
                    })
                    .when(selected, |element| {
                        element.font_medium().bg(color::row_selected())
                    })
                    .hover(|style| style.bg(color::row_hover()))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.select_pull_request_inbox_mode(mode, cx);
                    }))
                    .child(label)
                    .children(self.pull_request_inbox_mode_count(mode).map(|count| {
                        div()
                            .font_normal()
                            .text_color(color::text_muted())
                            .child(count.to_string())
                    }))
            }))
    }

    fn render_inbox_display_options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();

        Popover::new("inbox-customization")
            .anchor(gpui::Anchor::TopRight)
            .appearance(false)
            .trigger(
                Button::new("inbox-display-options")
                    .accessibility_label("Inbox display options")
                    .icon(Octicon::Rows)
                    .tooltip("Display options")
                    .ghost()
                    .small()
                    .compact()
                    .disabled(
                        self.preferences.loading || !self.repository_state.has_configured_repo(),
                    ),
            )
            .content(move |_, _, cx| {
                let reset_view = view.clone();
                let workspace = view.read(cx);
                let layout = workspace.pull_request_inbox_layout();
                let error = workspace.preferences.error.clone();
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
                            .child("Inbox sections"),
                    )
                    .children(
                        layout
                            .order
                            .into_iter()
                            .map(|section| render_section_control(section, layout, &view)),
                    )
                    .when(layout != InboxLayout::default(), |element| {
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
                                        .accessibility_label("Reset inbox layout")
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(color::text_secondary())
                                                .child("Reset to default"),
                                        )
                                        .on_click(move |_, _, cx| {
                                            reset_view.update(cx, |view, cx| {
                                                view.update_pull_request_inbox_layout(
                                                    |layout| *layout = InboxLayout::default(),
                                                    cx,
                                                );
                                            });
                                        }),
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
}

fn render_section_control(
    section: InboxSection,
    layout: InboxLayout,
    view: &Entity<AppView>,
) -> impl IntoElement {
    let label = section.group().label();
    let enabled = layout.sections.shows(section);
    let last_visible = enabled && layout.sections.single().is_some();
    let switch_view = view.clone();
    let drop_view = view.clone();
    let keyboard_view = view.clone();
    let move_section = move |offset, cx: &mut gpui::App| {
        keyboard_view.update(cx, |view, cx| {
            view.update_pull_request_inbox_layout(
                |layout| {
                    if let Some(from) = layout.order.iter().position(|item| *item == section)
                        && let Some(to) = from
                            .checked_add_signed(offset)
                            .filter(|to| *to < layout.order.len())
                    {
                        layout.order.swap(from, to);
                    }
                },
                cx,
            );
        });
    };
    let move_down = move_section.clone();
    let set_visibility = move |enabled, cx: &mut gpui::App| {
        switch_view.update(cx, |view, cx| {
            view.update_pull_request_inbox_layout(
                |layout| layout.sections.set(section, enabled),
                cx,
            );
        });
    };
    let toggle_label = set_visibility.clone();
    div()
        .id(("inbox-section", section as usize))
        .debug_selector(move || format!("inbox-section-{}", section as usize))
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
            if dragged.0 == section {
                style
            } else {
                style
                    .bg(color::row_selected_active())
                    .border_color(color::accent().opacity(0.65))
            }
        })
        .on_drop(move |dragged: &DraggedSection, _, cx| {
            drop_view.update(cx, |view, cx| {
                view.update_pull_request_inbox_layout(
                    |layout| {
                        let from = layout.order.iter().position(|item| *item == dragged.0);
                        let to = layout.order.iter().position(|item| *item == section);
                        if let (Some(from), Some(to)) = (from, to) {
                            if from < to {
                                layout.order[from..=to].rotate_left(1);
                            } else {
                                layout.order[to..=from].rotate_right(1);
                            }
                        }
                    },
                    cx,
                );
            });
        })
        .child(
            div()
                .id("reorder-inbox-section")
                .debug_selector(move || format!("inbox-section-grip-{}", section as usize))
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
                .on_drag(DraggedSection(section), |dragged, _, _, cx| {
                    cx.new(|_| *dragged)
                })
                .on_action(move |_: &MoveInboxSectionUp, _, cx| move_section(-1, cx))
                .on_action(move |_: &MoveInboxSectionDown, _, cx| move_down(1, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children((0..3).map(|_| {
                            div().flex().gap(px(2.)).children(
                                (0..2).map(|_| {
                                    div().size(px(2.)).rounded_full().bg(color::text_muted())
                                }),
                            )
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
                    element
                        .cursor_pointer()
                        .on_click(move |_, _, cx| toggle_label(!enabled, cx))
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
            Switch::new(("show-inbox-section", section as usize))
                .small()
                .color(color::accent().opacity(0.8))
                .accessibility_label(format!("Show {label}"))
                .checked(enabled)
                .disabled(last_visible)
                .when(last_visible, |switch| {
                    switch.tooltip("Keep at least one section visible")
                })
                .on_click(move |enabled, _, cx| set_visibility(*enabled, cx)),
        )
}

#[derive(Clone, Copy)]
struct DraggedSection(InboxSection);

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
            .child(self.0.group().label())
    }
}
