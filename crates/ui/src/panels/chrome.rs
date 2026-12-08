use crate::gpui_component::{
    Icon, Selectable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    dialog::Dialog,
    empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle},
    skeleton::Skeleton,
    tab::Tab,
    tag::Tag,
    tooltip::Tooltip,
};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ListState, MouseButton, RenderOnce, SharedString,
    Stateful, Window, deferred, div, prelude::*, px, rgba,
};

use harbor_domain::{CheckConclusion, CheckStatus};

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

fn diff_stat_color(count: u32, active_color: gpui::Rgba) -> gpui::Rgba {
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

pub(crate) fn render_status_pill(label: impl Into<SharedString>, tone: Tone) -> Tag {
    let colors = tone_colors(tone);

    Tag::custom(
        colors.background.into(),
        colors.text.into(),
        colors.border.into(),
    )
    .flex_none()
    .rounded_xs()
    .px_1()
    .py_0p5()
    .text_xs()
    .font_medium()
    .child(label.into())
}

pub(crate) fn count_label(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
}

pub(crate) fn render_inline_error(message: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(color::danger())
        .child(message.into())
}

pub(crate) fn ci_status_tone(
    conclusion: Option<impl Into<CheckConclusion>>,
    status: impl Into<CheckStatus>,
) -> Tone {
    match (status.into(), conclusion.map(Into::into)) {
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

pub(crate) fn ci_status_icon(
    conclusion: Option<impl Into<CheckConclusion>>,
    status: impl Into<CheckStatus>,
) -> Octicon {
    match (status.into(), conclusion.map(Into::into)) {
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

pub(crate) fn sync_virtual_list_item_count(list_state: &ListState, item_count: usize) {
    let current_item_count = list_state.item_count();
    if current_item_count == item_count {
        return;
    }

    if current_item_count == 0 {
        list_state.reset(item_count);
    } else {
        list_state.splice(0..current_item_count, item_count);
    }
}

pub(crate) fn leading_truncated_path(path: &str, max_chars: usize) -> String {
    let path_char_count = path.chars().count();
    if path_char_count <= max_chars || max_chars == 0 {
        return path.to_string();
    }

    let marker = "...";
    if max_chars <= marker.len() {
        return trailing_chars(path, max_chars);
    }

    let segments = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    let Some(file_name) = segments.last().copied() else {
        return format!("{marker}{}", trailing_chars(path, max_chars - marker.len()));
    };

    let slash_marker = ".../";
    if file_name.chars().count() + slash_marker.len() > max_chars {
        return format!(
            "{marker}{}",
            trailing_chars(file_name, max_chars - marker.len())
        );
    }

    let mut suffix = file_name.to_string();
    for segment in segments[..segments.len().saturating_sub(1)].iter().rev() {
        let candidate = format!("{segment}/{suffix}");
        if candidate.chars().count() + slash_marker.len() > max_chars {
            break;
        }
        suffix = candidate;
    }

    format!("{slash_marker}{suffix}")
}

fn trailing_chars(text: &str, max_chars: usize) -> String {
    let char_count = text.chars().count();
    text.chars()
        .skip(char_count.saturating_sub(max_chars))
        .collect()
}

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

/// A centered panel over the whole window, shared by pull request search and the command menu.
pub(crate) fn render_palette_overlay(
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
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
            // Matches the dialog overlay, so the palettes and dialogs dim the window alike.
            .bg(rgba(0x0000008c))
            // Without this, the click that closes the palette also lands on the list below.
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                on_dismiss(window, cx)
            })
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

#[cfg(test)]
mod tests {
    use gpui::{ListAlignment, ListOffset, ListState, px};

    use super::{diff_stat_color, leading_truncated_path, sync_virtual_list_item_count};
    use crate::visual::color;

    #[test]
    fn zero_diff_stats_use_muted_text() {
        assert_eq!(diff_stat_color(0, color::danger()), color::text_muted());
        assert_eq!(diff_stat_color(1, color::danger()), color::danger());
    }

    #[test]
    fn sync_virtual_list_item_count_keeps_empty_list_at_top_when_items_arrive() {
        let list_state = ListState::new(0, ListAlignment::Top, px(160.0));
        list_state.scroll_to(ListOffset::default());

        sync_virtual_list_item_count(&list_state, 6);

        let scroll_top = list_state.logical_scroll_top();
        assert_eq!(scroll_top.item_ix, 0);
        assert_eq!(scroll_top.offset_in_item, px(0.0));
    }

    #[test]
    fn leaves_short_paths_unchanged() {
        assert_eq!(leading_truncated_path("src/lib.rs", 16), "src/lib.rs");
    }

    #[test]
    fn truncates_paths_from_the_front() {
        assert_eq!(
            leading_truncated_path(
                "android/libraries/services/src/main/kotlin/com/acme/android/Service.kt",
                48,
            ),
            ".../src/main/kotlin/com/acme/android/Service.kt"
        );
    }

    #[test]
    fn preserves_the_end_of_very_long_file_names() {
        assert_eq!(
            leading_truncated_path("src/generated/really_long_generated_file_name.rs", 24),
            "...enerated_file_name.rs"
        );
    }
}
