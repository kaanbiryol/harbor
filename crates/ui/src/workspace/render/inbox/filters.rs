use std::collections::HashMap;

use crate::gpui_component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::Input,
    list::ListItem,
    popover::Popover,
};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use crate::{
    dropdown::{dropdown_menu_section, dropdown_menu_separator, dropdown_menu_surface},
    icons::Octicon,
    panels::{ImmediateTooltip, parse_label_color, people::render_avatar, render_checkbox},
    visual::{color, layout},
    workspace::{AppView, PullRequestFilterFacet, PullRequestFilterOption},
};

impl AppView {
    pub(super) fn render_pull_request_filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().clone();
        let filter_query_input = self.inbox_ui.filter_query_input.clone();
        let has_current_repository = self.current_repository().is_some();
        let has_pull_requests = !self.pull_request_inbox.pull_requests.is_empty();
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
            .open(self.inbox_ui.filter_popover_open)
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
                        view.inbox_ui.filter_popover_open = *open;
                        if *open {
                            view.repository_state.repository_switcher_open = false;
                            view.inbox_ui.search_open = false;
                            view.file_filter_popover_open = false;
                            view.review_action_comment.target = None;
                            view.status = "Pull request filters opened".to_string();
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
                let (sections, label_colors, query) = {
                    let view = view.read(popover_cx);
                    (
                        view.pull_request_filter_sections(),
                        view.pull_request_label_colors(),
                        view.inbox_ui
                            .filter_query_input
                            .read(popover_cx)
                            .value()
                            .trim()
                            .to_lowercase(),
                    )
                };
                let menu_max_height = (window.viewport_size().height - px(16.))
                    .max(px(160.))
                    .min(px(520.));
                let options = [
                    (PullRequestFilterFacet::Author, sections.authors),
                    (PullRequestFilterFacet::Label, sections.labels),
                    (PullRequestFilterFacet::Assignee, sections.assignees),
                ]
                .into_iter()
                .map(|(facet, mut options)| {
                    options.retain(|option| option.value.to_lowercase().contains(&query));
                    (facet, options)
                })
                .filter(|(_, options)| !options.is_empty())
                .collect::<Vec<_>>();
                let reset_view = view.clone();

                dropdown_menu_surface(popover_cx, 280.0)
                    .debug_selector(|| "pull-request-filter-menu".to_string())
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
                    .child(
                        div()
                            .id("pull-request-filter-options")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .map(|list| {
                                if options.is_empty() {
                                    list.child(render_pull_request_filter_empty_row(
                                        if query.is_empty() {
                                            "No filters for the loaded pull requests"
                                        } else {
                                            "No matching filters"
                                        },
                                    ))
                                } else {
                                    list.children(options.into_iter().flat_map(
                                        |(facet, options)| {
                                            render_pull_request_filter_section(
                                                facet,
                                                options,
                                                &label_colors,
                                                view.clone(),
                                            )
                                        },
                                    ))
                                }
                            }),
                    )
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
            .pt_2()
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

fn render_pull_request_filter_section(
    facet: PullRequestFilterFacet,
    options: Vec<PullRequestFilterOption>,
    label_colors: &HashMap<String, Option<String>>,
    view: gpui::Entity<AppView>,
) -> Vec<AnyElement> {
    let mut elements = Vec::with_capacity(options.len() + 1);
    elements.push(
        dropdown_menu_section(facet.section_label())
            .pt_2()
            .into_any_element(),
    );
    for option in options {
        let view = view.clone();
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

        elements.push(
            ListItem::new(format!(
                "pull-request-filter-{}-{}",
                facet.key(),
                option.value
            ))
            .h(layout::scaled(28.))
            .w_full()
            .min_w_0()
            .px_2()
            .py_0()
            .rounded_xs()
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
                            .child(option.value),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(option.count.to_string()),
                    ),
            )
            .into_any_element(),
        );
    }
    elements
}

fn render_pull_request_filter_empty_row(label: &'static str) -> impl IntoElement {
    div()
        .px_2()
        .py_2()
        .text_sm()
        .text_color(color::text_muted())
        .child(label)
}
