use crate::workspace::Overlay;
use std::collections::HashMap;

use crate::gpui_component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::Input,
    list::ListItem,
    popover::Popover,
};
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, KeyDownEvent, UniformList,
    UniformListScrollHandle, div, prelude::*, px, uniform_list,
};
use harbor_domain::pull_request_filters::{PullRequestFilterMenuRow, filter_menu_option_row};

use crate::{
    icons::Octicon,
    people::render_avatar,
    visual::{color, layout},
    widgets::{
        ImmediateTooltip,
        dropdown::{dropdown_menu_section, dropdown_menu_separator, dropdown_menu_surface},
        parse_label_color, render_checkbox,
    },
    workspace::{AppView, PullRequestFilterFacet, PullRequestFilterOption},
};

impl AppView {
    pub(super) fn render_pull_request_filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().clone();
        let filter_query_input = self.inbox_ui.filter_query_input.clone();
        let has_current_repository = self.current_repository().is_some();
        let has_pull_requests = !self.pull_request_inbox.rows().is_empty();
        let has_active_filter = self.has_active_pull_request_filters();
        let active_count = self.pull_request_filter_count();
        let tooltip = if active_count == 0 {
            "Filter pull requests".to_string()
        } else if active_count == 1 {
            "1 active pull request filter".to_string()
        } else {
            format!("{active_count} active pull request filters")
        };

        Popover::new("pull-request-filter-popover")
            .appearance(false)
            .anchor(gpui::Anchor::TopRight)
            .open(self.is_overlay_open(Overlay::InboxFilters))
            .on_open_change({
                let view = view.clone();
                let filter_query_input = filter_query_input.clone();
                move |open, window, cx| {
                    filter_query_input.update(cx, |input, cx| {
                        if *open {
                            input.focus(window, cx);
                        } else {
                            input.set_value("", window, cx);
                        }
                    });
                    view.update(cx, |view, cx| {
                        view.set_overlay_open(Overlay::InboxFilters, *open, cx);
                        if *open {
                            view.reset_pull_request_filter_selection();
                            view.set_status("Pull request filters opened".to_string(), cx);
                        }
                        cx.notify();
                    });
                }
            })
            .trigger({
                let button = Button::new("filter-pull-request-inbox")
                    .accessibility_label("Filter pull requests")
                    .small()
                    .compact()
                    .icon(Octicon::Sliders)
                    .disabled(!has_current_repository || !has_pull_requests);

                let button = if has_active_filter {
                    button.outline()
                } else {
                    button.ghost()
                };

                ImmediateTooltip::new("filter-pull-request-inbox-tooltip", tooltip, button)
            })
            .content(move |_, window, popover_cx| {
                let (rows, label_colors, selection, scroll_handle, has_query) = {
                    let view = view.read(popover_cx);
                    (
                        view.pull_request_filter_menu_rows(popover_cx),
                        view.pull_request_label_colors(),
                        view.inbox_ui.filter_selection,
                        view.inbox_ui.filter_scroll.clone(),
                        !view
                            .inbox_ui
                            .filter_query_input
                            .read(popover_cx)
                            .value()
                            .trim()
                            .is_empty(),
                    )
                };
                let menu_max_height = (window.viewport_size().height - px(16.))
                    .max(px(160.))
                    .min(px(520.));
                let highlighted_row = filter_menu_option_row(&rows, selection);
                let reset_view = view.clone();

                dropdown_menu_surface(popover_cx, 280.0)
                    .id("pull-request-filter-menu")
                    .debug_selector(|| "pull-request-filter-menu".to_string())
                    .on_key_down({
                        let view = view.clone();
                        move |event, _, cx| handle_pull_request_filter_key(event, &view, cx)
                    })
                    .max_h(menu_max_height)
                    .flex()
                    .flex_col()
                    .p_1()
                    .child(
                        Input::new(&filter_query_input)
                            .small()
                            .appearance(false)
                            .cleanable(true)
                            .prefix(
                                Icon::new(Octicon::Search)
                                    .xsmall()
                                    .text_color(color::text_muted()),
                            ),
                    )
                    .child(dropdown_menu_separator())
                    .map(|menu| {
                        if rows.is_empty() {
                            menu.child(render_pull_request_filter_empty_row(if has_query {
                                "No matching filters"
                            } else {
                                "No filters for the loaded pull requests"
                            }))
                        } else {
                            menu.child(render_pull_request_filter_rows(
                                rows,
                                highlighted_row,
                                label_colors,
                                &scroll_handle,
                                view.clone(),
                            ))
                        }
                    })
                    .when(has_active_filter, |menu| {
                        menu.child(dropdown_menu_separator()).child(
                            ListItem::new("reset-pull-request-filters")
                                .h(layout::scaled(28.))
                                .px_2()
                                .py_0()
                                .rounded_xs()
                                .on_click(move |_, _, cx| {
                                    reset_view.update(cx, |view, cx| {
                                        view.clear_pull_request_filters(cx);
                                    });
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .text_size(layout::scaled(13.))
                                        .text_color(color::text_secondary())
                                        .child(
                                            Icon::new(Octicon::X)
                                                .xsmall()
                                                .text_color(color::text_muted()),
                                        )
                                        .child("Clear filters"),
                                ),
                        )
                    })
            })
    }

    pub(super) fn render_pull_request_filter_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().clone();

        div()
            .debug_selector(|| "pull-request-filter-chips".to_string())
            .flex_none()
            .pl_5()
            .pr_3()
            .pb_2()
            .border_b_1()
            .border_color(color::border())
            .flex()
            .items_center()
            .gap_1()
            .flex_wrap()
            .children(
                self.active_pull_request_filter_chips()
                    .into_iter()
                    .map(|chip| {
                        let view = view.clone();
                        let label = chip.label();
                        let chip_id = format!(
                            "pull-request-filter-chip-{}-{}",
                            chip.facet.key(),
                            chip.value
                        );

                        Button::new(chip_id)
                            .accessibility_label(format!("Remove filter {label}"))
                            .small()
                            .outline()
                            .max_w(px(232.))
                            .min_w_0()
                            .gap_1()
                            .text_xs()
                            .text_color(color::text_secondary())
                            .on_click(move |_, _, cx| {
                                view.update(cx, |view, cx| {
                                    view.remove_pull_request_filter(chip.facet, &chip.value, cx);
                                });
                            })
                            .child(div().min_w_0().truncate().child(label))
                            .child(
                                Icon::new(Octicon::X)
                                    .xsmall()
                                    .text_color(color::text_muted()),
                            )
                    }),
            )
            .into_any_element()
    }
}

/// Headers and options share one row height so the whole menu is a single virtualized list.
const FILTER_MENU_ROW_HEIGHT: f32 = 28.;
const FILTER_MENU_MAX_VISIBLE_ROWS: usize = 14;

fn render_pull_request_filter_rows(
    rows: Vec<PullRequestFilterMenuRow>,
    highlighted_row: Option<usize>,
    label_colors: HashMap<String, Option<String>>,
    scroll_handle: &UniformListScrollHandle,
    view: Entity<AppView>,
) -> UniformList {
    let list_height = layout::scaled(
        FILTER_MENU_ROW_HEIGHT * rows.len().min(FILTER_MENU_MAX_VISIBLE_ROWS) as f32,
    );

    uniform_list(
        "pull-request-filter-options",
        rows.len(),
        move |range, _, _| {
            range
                .filter_map(|index| {
                    Some(match rows.get(index)? {
                        PullRequestFilterMenuRow::Section(facet) => {
                            dropdown_menu_section(facet.section_label())
                                .h(layout::scaled(FILTER_MENU_ROW_HEIGHT))
                                .flex()
                                .items_end()
                                .into_any_element()
                        }
                        PullRequestFilterMenuRow::Option(option) => {
                            render_pull_request_filter_option(
                                option,
                                highlighted_row == Some(index),
                                &label_colors,
                                view.clone(),
                            )
                        }
                    })
                })
                .collect::<Vec<_>>()
        },
    )
    .track_scroll(scroll_handle)
    .h(list_height)
    .w_full()
    .min_h_0()
}

fn render_pull_request_filter_option(
    option: &PullRequestFilterOption,
    highlighted: bool,
    label_colors: &HashMap<String, Option<String>>,
    view: Entity<AppView>,
) -> AnyElement {
    let facet = option.facet;
    let value = option.value.clone();
    let leading = match facet {
        PullRequestFilterFacet::Author | PullRequestFilterFacet::Assignee => {
            render_avatar(&option.value, None, 16.)
        }
        PullRequestFilterFacet::Label => div()
            .size(px(8.))
            .mx(px(4.))
            .flex_none()
            .rounded_full()
            .bg(label_colors
                .get(&option.value)
                .and_then(|color| color.as_deref())
                .and_then(parse_label_color)
                .unwrap_or_else(color::text_muted))
            .into_any_element(),
    };

    ListItem::new(format!(
        "pull-request-filter-{}-{}",
        facet.key(),
        option.value
    ))
    .h(layout::scaled(FILTER_MENU_ROW_HEIGHT))
    .w_full()
    .min_w_0()
    .px_2()
    .py_0()
    .rounded_xs()
    .when(highlighted, |item| item.bg(color::row_selected()))
    .on_click(move |_, _, cx| {
        view.update(cx, |view, cx| {
            view.toggle_pull_request_filter(facet, value.clone(), cx);
        });
    })
    .child(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .child(render_checkbox(option.selected))
            .child(leading)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(layout::scaled(13.))
                    .text_color(color::text_primary())
                    .child(option.value.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child(option.count.to_string()),
            ),
    )
    .into_any_element()
}

fn handle_pull_request_filter_key(event: &KeyDownEvent, view: &Entity<AppView>, cx: &mut App) {
    if event.keystroke.modifiers.modified() {
        return;
    }

    let delta = match event.keystroke.key.as_str() {
        "up" => -1,
        "down" => 1,
        // Handled here so the search field never sees it: its Enter also reports a text change,
        // which would reset the highlight.
        "enter" => {
            cx.stop_propagation();
            view.update(cx, |view, cx| {
                view.toggle_highlighted_pull_request_filter(cx);
            });
            return;
        }
        _ => return,
    };
    cx.stop_propagation();
    view.update(cx, |view, cx| {
        view.move_pull_request_filter_selection(delta, cx);
    });
}

fn render_pull_request_filter_empty_row(label: &'static str) -> impl IntoElement {
    div()
        .px_2()
        .py_2()
        .text_sm()
        .text_color(color::text_muted())
        .child(label)
}
