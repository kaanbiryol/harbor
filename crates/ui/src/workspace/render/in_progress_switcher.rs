use gpui::{AnyElement, Context, Div, IntoElement, div, prelude::*, px};
use harbor_domain::in_progress::{InProgressPullRequest, PanelTab};

use crate::{
    actions::{
        ClosePanel, IN_PROGRESS_SWITCHER_CONTEXT, OpenHighlightedInProgress, OpenInProgressRow,
        RemoveInProgress, SwitchToNextInProgress, TogglePinInProgress,
    },
    gpui_component::{
        Icon, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        input::Input,
        tooltip::Tooltip,
    },
    icons::Octicon,
    visual::{Tone, color},
    widgets::{
        inline_code_text,
        palette_overlay::{palette_layer, palette_panel, render_palette_hints},
        render_check_indicator, render_status_indicator,
    },
    workspace::AppView,
};

const ROW_GROUP: &str = "in-progress-row";

impl AppView {
    pub(in crate::workspace) fn render_in_progress_button(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let count = self.account.in_progress.list.entries().len();
        if count == 0 {
            return None;
        }
        Some(
            Button::new("in-progress")
                .accessibility_label("Pull requests in progress")
                .ghost()
                .small()
                .compact()
                .tooltip_with_action(
                    "Switch between pull requests in progress",
                    &SwitchToNextInProgress,
                    None,
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(color::text_secondary())
                        .child(Icon::new(Octicon::Stack).small())
                        .child(count.to_string()),
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.step_in_progress(1, window, cx);
                }))
                .into_any_element(),
        )
    }

    pub(in crate::workspace) fn render_in_progress_switcher(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let switcher = &self.in_progress_switcher;
        let rows = self
            .in_progress_rows(cx)
            .into_iter()
            .enumerate()
            .map(|(index, row)| self.render_in_progress_row(index, row, cx))
            .collect::<Vec<_>>();
        let footer = if switcher.discarding.is_some() {
            render_palette_hints(&[
                ("⌃X", "or click × again to discard the unsent draft"),
                ("Esc", "Cancel"),
            ])
            .text_color(color::warning())
        } else {
            render_palette_hints(&[
                ("↑↓", "Move"),
                ("↵", "Open"),
                ("⌃1-9", "Open by number"),
                ("⌃P", "Pin"),
                ("⌃X", "Remove"),
                ("Esc", "Cancel"),
            ])
        };

        palette_layer(
            // Dimming the window on every switch would look like a flicker.
            gpui::transparent_black().into(),
            cx.listener(|view, _, window, cx| view.cancel_in_progress_switcher(window, cx)),
            palette_panel("in-progress-switcher")
                .key_context(IN_PROGRESS_SWITCHER_CONTEXT)
                .on_action(
                    cx.listener(|view, _: &OpenHighlightedInProgress, window, cx| {
                        view.open_highlighted_in_progress(window, cx);
                    }),
                )
                .on_action(cx.listener(|view, action: &OpenInProgressRow, window, cx| {
                    if action.index < view.in_progress_rows(cx).len() {
                        view.in_progress_switcher.highlight(action.index);
                        view.open_highlighted_in_progress(window, cx);
                    }
                }))
                .on_action(cx.listener(|view, _: &TogglePinInProgress, _, cx| {
                    view.toggle_highlighted_in_progress_pin(cx);
                }))
                .on_action(cx.listener(|view, _: &RemoveInProgress, window, cx| {
                    view.remove_highlighted_in_progress(window, cx);
                }))
                .on_action(cx.listener(|view, _: &ClosePanel, window, cx| {
                    view.cancel_in_progress_switcher(window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .h(px(48.))
                        .flex_none()
                        .border_b_1()
                        .border_color(color::border())
                        .child(
                            Icon::new(Octicon::Search)
                                .small()
                                .text_color(color::text_muted()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&switcher.search_input).appearance(false)),
                        ),
                )
                .child(
                    div()
                        .id("in-progress-rows")
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .p_1()
                        .overflow_y_scroll()
                        .track_scroll(&switcher.scroll)
                        .when(rows.is_empty(), |element| {
                            element.child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .text_color(color::text_muted())
                                    .child("No matching pull requests in progress"),
                            )
                        })
                        .children(rows),
                )
                .child(footer),
        )
    }

    fn render_in_progress_row(
        &self,
        index: usize,
        row: &InProgressPullRequest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pull_request = &row.pull_request;
        let reference = pull_request.reference();
        let detail = self.detail.read(cx);
        let (number_color, title_color) = if self.is_open_in_progress_row(row) {
            (color::accent(), color::accent())
        } else {
            (color::text_muted(), color::text_primary())
        };
        let has_draft = detail.has_unsent_draft(&reference, cx);
        let is_highlighted = index == self.in_progress_switcher.highlighted;
        let is_discarding = self.in_progress_switcher.discarding.as_ref() == Some(&reference);
        let remove_label = if is_discarding {
            "Discard the draft and remove"
        } else {
            "Remove from list"
        };
        let mut subtitle = format!("{} #{}", pull_request.repo.name, pull_request.number);
        let place = detail.place_label(&reference);
        if place != PanelTab::default().label() {
            subtitle = format!("{subtitle} · {place}");
        }

        div()
            .id(("in-progress-row", index))
            .group(ROW_GROUP)
            .debug_selector(move || format!("in-progress-row-{index}"))
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .when(is_highlighted, |element| element.bg(color::row_selected()))
            .hover(|element| element.bg(color::row_hover()))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.in_progress_switcher.highlight(index);
                view.open_highlighted_in_progress(window, cx);
            }))
            .child(
                div()
                    .flex_none()
                    .w(px(8.))
                    .text_xs()
                    .text_color(number_color)
                    .when(index < 9, |element| element.child(format!("{}", index + 1))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_medium()
                            .text_color(title_color)
                            .child(inline_code_text(&pull_request.title)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(subtitle),
                    ),
            )
            .child(render_in_progress_signals(row, has_draft))
            .when(row.pinned, |element| {
                element.child(
                    Button::new(("in-progress-unpin", index))
                        .accessibility_label("Unpin")
                        .debug_selector(move || format!("in-progress-unpin-{index}"))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(Octicon::Pin).text_color(color::accent()))
                        .tooltip("Unpin")
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            view.target_in_progress_row(index, window, cx);
                            view.toggle_highlighted_in_progress_pin(cx);
                        })),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(20.))
                    .children(pull_request.checks_summary.outcome().map(|outcome| {
                        centered()
                            .when(is_discarding, |element| element.opacity(0.))
                            .group_hover(ROW_GROUP, |style| style.opacity(0.))
                            .child(render_check_indicator(outcome))
                    }))
                    .child(
                        centered()
                            .when(!is_discarding, |element| element.opacity(0.))
                            .group_hover(ROW_GROUP, |style| style.opacity(1.))
                            .child(
                                Button::new(("in-progress-remove", index))
                                    .accessibility_label(remove_label)
                                    .debug_selector(move || format!("in-progress-remove-{index}"))
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(Octicon::X).when(is_discarding, |icon| {
                                        icon.text_color(color::warning())
                                    }))
                                    .tooltip(remove_label)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        cx.stop_propagation();
                                        view.target_in_progress_row(index, window, cx);
                                        view.remove_highlighted_in_progress(window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn centered() -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
}

/// Icons like the ones of an inbox row, whose tooltips spell them out.
fn render_in_progress_signals(row: &InProgressPullRequest, has_draft: bool) -> Div {
    let files = row.viewed_files;
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .when(files.viewed > 0, |element| {
            let tooltip = format!("{} of {} files viewed", files.viewed, files.total);
            element.child(
                div()
                    .id("in-progress-files")
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child(Icon::new(Octicon::File).xsmall())
                    .child(format!("{}/{}", files.viewed, files.total))
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)),
            )
        })
        .when(has_draft, |element| {
            element.child(render_status_indicator(
                "in-progress-draft",
                Octicon::Pencil,
                Tone::Warning,
                "Unsent draft",
            ))
        })
        .when(row.has_new_commits(), |element| {
            element.child(render_status_indicator(
                "in-progress-commits",
                Octicon::GitCommit,
                Tone::Info,
                "New commits",
            ))
        })
}
