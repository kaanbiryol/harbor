mod file_section;
mod inline_review_layout;
mod inline_reviews;
mod layout;
mod line_style;
mod row_render;
mod row_state;

use std::{collections::HashSet, sync::Arc};

use crate::gpui_component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    scroll::Scrollbar,
};
use gpui::{Context, IntoElement, ListState, MouseButton, div, list, prelude::*, px};
use harbor_domain::{DiffFile, PullRequestCommit, short_commit_sha};

use crate::icons::Octicon;
use crate::visual::{
    color, font,
    layout::{CHANGED_FILE_TOOLBAR_HEIGHT, scaled},
};
use crate::{load_status::LoadStatus, pull_request_detail::PullRequestDetailView};
use harbor_domain::diff_reviews::ReviewThreadIndex;

use crate::{
    pull_request_detail::{panels::ReviewRowFrameState, render::header_chip},
    widgets::render_error_panel_card,
};
use file_section::render_diff_file_section_header;
pub(crate) use inline_review_layout::review_line_target_for_line;
use layout::continuous_diff_section_for_item;
pub(crate) use layout::{
    ContinuousDiffLayoutInput, DiffListItem, continuous_diff_items, diff_file_item_index,
    diff_hunk_item_index, diff_line_height, hint_diff_row_heights, sync_diff_list_state,
};
use row_render::render_diff_list_item;
pub(super) use row_render::render_line_number;
use row_state::DiffRowRenderState;

use crate::widgets::{render_empty_state, render_loading_panel_skeleton};

const MIN_LINE_NUMBER_WIDTH: f32 = 32.0;
const LINE_NUMBER_PADDING: f32 = 10.0;
const LINE_NUMBER_DIGIT_WIDTH: f32 = 9.5;
const DIFF_CODE_FONT_SIZE: f32 = 12.5;
const DIFF_ROW_HEIGHT: f32 = 20.0;
const INLINE_REVIEW_FONT_SIZE: f32 = 13.0;
const DIFF_FILE_HEADER_HEIGHT: f32 = 44.0;
const REVIEW_COMPOSER_MAX_WIDTH: f32 = 820.0;
const REVIEW_MARKER_WIDTH: f32 = 24.0;
const PREFIX_WIDTH: f32 = 16.0;

pub(crate) struct DiffPanelRenderInput<'a> {
    pub(crate) preferences: &'a harbor_domain::preferences::AppPreferences,
    pub(crate) display: &'a crate::pull_request_detail::diff_display::DiffDisplayState,
    pub(crate) files: &'a [DiffFile],
    pub(crate) visible_file_indices: &'a [usize],
    pub(crate) reviewed_file_paths: &'a HashSet<String>,
    pub(crate) review_thread_index: Arc<ReviewThreadIndex>,
    pub(crate) active_file_index: usize,
    pub(crate) commit_sha: Option<&'a str>,
    pub(crate) commits: &'a [PullRequestCommit],
    pub(crate) load: &'a LoadStatus,
    pub(crate) list_state: ListState,
    pub(crate) list_items: Arc<[DiffListItem]>,
    pub(crate) row_frame: ReviewRowFrameState,
}

pub(crate) fn render_diff_panel(
    input: DiffPanelRenderInput<'_>,
    cx: &mut Context<PullRequestDetailView>,
) -> impl IntoElement {
    if input.load.is_loading() && input.files.is_empty() {
        return div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(render_loading_panel_skeleton(
                "diff-loading-skeleton",
                24,
                DIFF_ROW_HEIGHT,
            ))
            .into_any_element();
    }

    if let Some(error) = input.load.error() {
        return div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p_3()
            .child(render_error_panel_card(error.to_string()))
            .into_any_element();
    }

    if input.visible_file_indices.is_empty() {
        let (title, description) = if input.files.is_empty() {
            (
                "No changed files",
                "This pull request does not contain any file changes to preview.",
            )
        } else {
            (
                "No matching files",
                "Adjust or clear the changed-file filters to see more results.",
            )
        };

        return render_empty_state(Octicon::File, title, description)
            .debug_selector(|| "diff-empty-state".to_string())
            .into_any_element();
    }

    let wrap_lines = input.preferences.wrap_diff_lines;
    let content_width = (!wrap_lines).then(|| {
        let font = gpui::font(cx.theme().mono_font_family.clone());
        let font_id = cx.text_system().resolve_font(&font);
        let character_width =
            cx.text_system()
                .layout_width(font_id, px(input.preferences.code_font_size), 'm');
        let gutter_width = 2.0
            * (10.0 * LINE_NUMBER_DIGIT_WIDTH + LINE_NUMBER_PADDING)
            * input.preferences.code_font_size
            / DIFF_CODE_FONT_SIZE;
        character_width * input.display.columns as f32
            + px(gutter_width + PREFIX_WIDTH + REVIEW_MARKER_WIDTH)
    });
    let logical_scroll_top = input.list_state.logical_scroll_top();
    let sticky_section = continuous_diff_section_for_item(
        input.files,
        input.reviewed_file_paths,
        &input.list_items,
        logical_scroll_top.item_ix,
    )
    .filter(|section| {
        section.header_item_index != logical_scroll_top.item_ix
            || logical_scroll_top.offset_in_item > px(0.0)
    });
    let view_entity = cx.entity().clone();
    let processor_view_entity = view_entity.clone();
    let list_items_for_render = input.list_items.clone();
    let review_thread_index = input.review_thread_index.clone();
    let row_frame = input.row_frame.clone();
    let commit_scope = input
        .commit_sha
        .map(|sha| render_commit_scope_banner(sha, input.commits, cx).into_any_element());

    div()
        .image_cache(gpui::retain_all("diff-review-avatar-cache"))
        .id("diff-panel")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
        // A drag that selects lines can end anywhere, also outside the rows and the panel.
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|view, _, window, cx| view.finish_review_line_selection(window, cx)),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|view, _, window, cx| view.finish_review_line_selection(window, cx)),
        )
        .when_some(commit_scope, |element, scope| element.child(scope))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .bg(color::content_background())
                .overflow_hidden()
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .id("diff-horizontal-viewport")
                                .debug_selector(|| "diff-horizontal-viewport".to_string())
                                .size_full()
                                .when(!wrap_lines, |element| {
                                    element.overflow_x_scroll().restrict_scroll_to_axis()
                                })
                                .track_scroll(&input.display.horizontal_scroll)
                                .child(
                                    list(
                                        input.list_state.clone(),
                                        cx.processor(
                                            move |view, item_index: usize, _window, _cx| {
                                                let row_state = DiffRowRenderState::from_view(
                                                    view,
                                                    &row_frame,
                                                    processor_view_entity.clone(),
                                                    review_thread_index.clone(),
                                                );

                                                render_diff_list_item(
                                                    list_items_for_render.get(item_index),
                                                    view.diff_files(),
                                                    view.parsed_diffs(),
                                                    view.reviewed_file_paths(),
                                                    &row_state,
                                                    item_index,
                                                )
                                            },
                                        ),
                                    )
                                    .h_full()
                                    .min_w_full()
                                    .w_full()
                                    .when_some(content_width, |element, width| element.w(width))
                                    .min_h_0()
                                    .text_xs(),
                                ),
                        )
                        .when(!wrap_lines, |element| {
                            element.child(Scrollbar::horizontal(&input.display.horizontal_scroll))
                        })
                        .when_some(sticky_section, {
                            let view_entity = view_entity.clone();
                            move |element, section| {
                                let Some(file) = input.files.get(section.file_index).cloned()
                                else {
                                    return element;
                                };

                                element.child(
                                    div()
                                        .absolute()
                                        .top(px(0.0))
                                        .left(px(0.0))
                                        .right(px(0.0))
                                        .child(render_diff_file_section_header(
                                            section.file_index,
                                            file,
                                            section.file_index == input.active_file_index,
                                            section.reviewed,
                                            section.expanded,
                                            true,
                                            view_entity.clone(),
                                        )),
                                )
                            }
                        })
                        // Painted after the sticky header so the thumb stays visible over it.
                        // The list is as wide as its longest line, so the track follows the
                        // visible viewport rather than the list bounds.
                        .child(Scrollbar::vertical(&input.list_state).viewport_from_layout()),
                ),
        )
        .into_any_element()
}

fn render_commit_scope_banner(
    sha: &str,
    commits: &[PullRequestCommit],
    cx: &mut Context<PullRequestDetailView>,
) -> impl IntoElement {
    let subject = commits
        .iter()
        .find(|commit| commit.sha == sha)
        .map(|commit| commit.subject().to_string());

    div()
        .flex()
        .flex_none()
        .w_full()
        .h(scaled(CHANGED_FILE_TOOLBAR_HEIGHT))
        .items_center()
        .gap_2()
        .px_3()
        .border_b_1()
        .border_color(color::border())
        .bg(color::content_background())
        .text_sm()
        .child(
            header_chip(div())
                .font_family(font::MONO)
                .child(
                    Icon::new(Octicon::GitCommit)
                        .xsmall()
                        .text_color(color::accent()),
                )
                .child(short_commit_sha(sha).to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(color::text_primary())
                .children(subject),
        )
        .child(
            Button::new("show-full-pull-request-diff")
                .label("Show all changes")
                .small()
                .ghost()
                .on_click(cx.listener(|view, _, _, cx| {
                    view.show_full_pull_request_diff(cx);
                })),
        )
}
