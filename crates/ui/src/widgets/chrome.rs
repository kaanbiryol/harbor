use crate::gpui_component::{
    Icon, Selectable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle},
    skeleton::Skeleton,
    tab::Tab,
    tooltip::Tooltip,
};
use gpui::{
    AnyElement, Div, ElementId, IntoElement, RenderOnce, Rgba, Role, SharedString, div, prelude::*,
    px, rgb,
};

use harbor_domain::{CheckConclusion, CheckStatus, checks::ChecksOutcome};

use crate::icons::Octicon;
use crate::visual::{Tone, color, layout, tone_colors};

#[derive(IntoElement)]
pub(crate) struct ImmediateTooltip<T>
where
    T: IntoElement + 'static,
{
    id: ElementId,
    label: SharedString,
    trigger: T,
}

impl<T> ImmediateTooltip<T>
where
    T: IntoElement + 'static,
{
    pub(crate) fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        trigger: T,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            trigger,
        }
    }
}

impl<T> Selectable for ImmediateTooltip<T>
where
    T: IntoElement + Selectable + 'static,
{
    fn selected(mut self, selected: bool) -> Self {
        self.trigger = self.trigger.selected(selected);
        self
    }

    fn is_selected(&self) -> bool {
        self.trigger.is_selected()
    }
}

impl<T> RenderOnce for ImmediateTooltip<T>
where
    T: IntoElement + 'static,
{
    fn render(self, _: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let label = self.label;

        div()
            .id(self.id)
            .child(self.trigger)
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
    }
}

/// A list without a surrounding box: a top hairline, with each row drawing its own divider.
pub(crate) fn render_panel_card() -> Div {
    div()
        .w_full()
        .min_w_0()
        .border_t_1()
        .border_color(color::border())
}

/// The rounded field around a comment input; its actions go inside it, in a row below the text.
pub(crate) fn render_composer_frame() -> Div {
    div()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(color::border())
        .bg(color::input_background())
        .px_1()
}

pub(crate) fn render_empty_state(
    icon: Octicon,
    title: impl Into<String>,
    description: impl Into<String>,
) -> Div {
    div().flex_1().min_h_0().w_full().flex().child(
        Empty::new().px_5().py_8().gap_2().header(
            EmptyHeader::new()
                .max_w(px(420.0))
                .media(
                    EmptyMedia::new()
                        .size(px(44.0))
                        .rounded_full()
                        .border_1()
                        .border_color(color::border_strong())
                        .bg(color::row_selected_subtle())
                        .child(Icon::new(icon).large().text_color(color::accent())),
                )
                .title(
                    EmptyTitle::new()
                        .text_lg()
                        .font_semibold()
                        .text_color(color::text_primary())
                        .child(title.into()),
                )
                .description(
                    EmptyDescription::new()
                        .text_color(color::text_muted())
                        .child(description.into()),
                ),
        ),
    )
}

pub(crate) fn render_loading_panel_skeleton(
    selector: &'static str,
    row_count: usize,
    row_height: f32,
) -> AnyElement {
    render_panel_card()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(render_loading_skeleton_rows(
            selector, row_count, row_height,
        ))
        .into_any_element()
}

pub(crate) fn render_loading_skeleton_rows(
    selector: &'static str,
    row_count: usize,
    row_height: f32,
) -> AnyElement {
    div()
        .debug_selector(move || selector.to_string())
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .children(
            (0..row_count)
                .map(move |index| render_loading_skeleton_row(selector, index, row_height)),
        )
        .into_any_element()
}

fn render_loading_skeleton_row(
    selector: &'static str,
    index: usize,
    row_height: f32,
) -> AnyElement {
    let primary = Skeleton::new()
        .w(if index % 3 == 1 { px(168.0) } else { px(220.0) })
        .max_w_full()
        .h(px(10.0))
        .rounded_sm();
    let content = if row_height >= 44.0 {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(primary)
            .child(
                Skeleton::new()
                    .secondary()
                    .w(if index.is_multiple_of(2) {
                        px(112.0)
                    } else {
                        px(144.0)
                    })
                    .max_w_full()
                    .h(px(8.0))
                    .rounded_sm(),
            )
            .into_any_element()
    } else {
        div().flex_1().min_w_0().child(primary).into_any_element()
    };
    let leading = if row_height >= 44.0 {
        Skeleton::new().size(px(18.0)).rounded_full()
    } else {
        Skeleton::new().size(px(18.0)).rounded_sm()
    };

    div()
        .debug_selector(move || format!("{selector}-row-{index}"))
        .h(px(row_height))
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .border_b_1()
        .border_color(color::border_subtle())
        .child(leading)
        .child(content)
        .child(
            Skeleton::new()
                .secondary()
                .w(if index.is_multiple_of(2) {
                    px(52.0)
                } else {
                    px(72.0)
                })
                .h(px(9.0))
                .rounded_sm(),
        )
        .into_any_element()
}

pub(crate) fn render_error_panel_card(message: impl Into<String>) -> impl IntoElement {
    let colors = tone_colors(Tone::Danger);

    div()
        .w_full()
        .min_w_0()
        .border_1()
        .border_color(colors.border)
        .bg(colors.background)
        .p_3()
        .text_color(colors.text)
        .child(message.into())
}

pub(crate) fn render_file_review_button(id: impl Into<ElementId>, reviewed: bool) -> Button {
    Button::new(id)
        .accessibility_label(if reviewed {
            "Mark as unreviewed"
        } else {
            "Mark as reviewed"
        })
        .child(render_checkbox(reviewed))
        .small()
        .compact()
        .ghost()
        .tooltip(if reviewed {
            "Mark as unreviewed"
        } else {
            "Mark as reviewed"
        })
}

/// The square checkbox for viewed files and filter choices.
pub(crate) fn render_checkbox(checked: bool) -> Div {
    let checkbox = div()
        .size(px(14.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.));
    if checked {
        checkbox.bg(color::accent()).child(
            Icon::new(Octicon::Check)
                .size(px(10.))
                .text_color(color::content_background()),
        )
    } else {
        checkbox.border_1().border_color(color::border_strong())
    }
}

pub(crate) fn render_diff_stats(additions: u32, deletions: u32) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .font_medium()
        .child(
            div()
                .text_color(diff_stat_color(additions, color::success()))
                .child(format!("+{additions}")),
        )
        .child(
            div()
                .text_color(diff_stat_color(deletions, color::danger()))
                .child(format!("-{deletions}")),
        )
}

fn diff_stat_color(count: u32, active_color: Rgba) -> Rgba {
    if count == 0 {
        color::text_muted()
    } else {
        active_color
    }
}

/// Muted labels on the other tabs make the selected one stand out from the segmented bar.
/// `trailing` sits inside the label so a count reads as part of it, not after the tab's padding.
pub(crate) fn navigation_tab(
    label: &'static str,
    selected: bool,
    trailing: Option<AnyElement>,
) -> Tab {
    Tab::new().aria_label(label).child(
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(layout::scaled(13.0))
            .font_medium()
            .text_color(if selected {
                color::text_primary()
            } else {
                color::text_muted()
            })
            .child(label)
            .children(trailing),
    )
}

pub(crate) fn render_tab_count(count: usize, tone: Tone) -> impl IntoElement {
    div()
        .flex_none()
        .text_size(layout::scaled(12.0))
        .text_color(match tone {
            Tone::Neutral => color::text_muted(),
            _ => tone_colors(tone).text,
        })
        .child(count.to_string())
}

/// A status spelled out next to its icon, in the color of its tone.
pub(crate) fn render_status_label(
    icon: Octicon,
    label: impl Into<SharedString>,
    tone: Tone,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(tone_colors(tone).text)
        .child(Icon::new(icon).size(px(14.)))
        .child(label.into())
}

pub(crate) fn render_inline_error(message: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(color::danger())
        .child(message.into())
}

pub(crate) fn ci_status_tone(conclusion: Option<CheckConclusion>, status: CheckStatus) -> Tone {
    match (status, conclusion) {
        (CheckStatus::Completed, Some(CheckConclusion::Success)) => Tone::Success,
        (CheckStatus::Completed, Some(CheckConclusion::Skipped | CheckConclusion::Neutral)) => {
            Tone::Neutral
        }
        (
            CheckStatus::Completed,
            Some(CheckConclusion::Cancelled | CheckConclusion::ActionRequired),
        ) => Tone::Warning,
        (
            CheckStatus::Completed,
            Some(CheckConclusion::TimedOut | CheckConclusion::Failure) | None,
        ) => Tone::Danger,
        (CheckStatus::InProgress, _) => Tone::Info,
        (CheckStatus::Queued, _) => Tone::Warning,
    }
}

pub(crate) fn ci_status_icon(conclusion: Option<CheckConclusion>, status: CheckStatus) -> Octicon {
    match (status, conclusion) {
        (CheckStatus::Completed, Some(CheckConclusion::Success)) => Octicon::CheckCircle,
        (CheckStatus::Completed, Some(CheckConclusion::Skipped | CheckConclusion::Neutral)) => {
            Octicon::Skip
        }
        (
            CheckStatus::Completed,
            Some(CheckConclusion::TimedOut | CheckConclusion::ActionRequired),
        ) => Octicon::Alert,
        (
            CheckStatus::Completed,
            Some(CheckConclusion::Cancelled | CheckConclusion::Failure) | None,
        ) => Octicon::XCircle,
        (CheckStatus::InProgress, _) => Octicon::Sync,
        (CheckStatus::Queued, _) => Octicon::Clock,
    }
}

pub(crate) fn render_status_indicator(
    id: &'static str,
    icon: Octicon,
    tone: Tone,
    tooltip: &'static str,
) -> impl IntoElement {
    let text_color = tone_colors(tone).text;

    div()
        .id(id)
        .role(Role::Image)
        .aria_label(tooltip)
        .flex_none()
        .h(px(16.))
        .w(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(text_color)
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .child(Icon::new(icon).xsmall().text_color(text_color))
}

pub(crate) fn render_check_indicator(outcome: ChecksOutcome) -> impl IntoElement {
    let (icon, tone, tooltip) = match outcome {
        ChecksOutcome::Failed => (Octicon::XCircle, Tone::Danger, "CI failed"),
        ChecksOutcome::Pending => (Octicon::Clock, Tone::Warning, "CI pending"),
        ChecksOutcome::Passed => (Octicon::Check, Tone::Neutral, "CI passed"),
    };

    render_status_indicator("pr-ci-status", icon, tone, tooltip)
}

pub(crate) fn parse_label_color(color: &str) -> Option<Rgba> {
    let color = color.trim().trim_start_matches('#');
    if color.len() != 6 || !color.chars().all(|character| character.is_ascii_hexdigit()) {
        return None;
    }

    u32::from_str_radix(color, 16).ok().map(rgb)
}

#[cfg(test)]
mod tests {
    use super::{diff_stat_color, parse_label_color};
    use crate::visual::color;

    #[test]
    fn zero_diff_stats_use_muted_text() {
        assert_eq!(diff_stat_color(0, color::danger()), color::text_muted());
        assert_eq!(diff_stat_color(1, color::danger()), color::danger());
    }

    #[test]
    fn parses_github_label_colors() {
        assert!(parse_label_color("34d399").is_some());
        assert!(parse_label_color("#34d399").is_some());
        assert!(parse_label_color("bad").is_none());
        assert!(parse_label_color("zzzzzz").is_none());
    }
}
