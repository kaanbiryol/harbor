use crate::gpui_component::{Icon, Sizable, StyledExt, scroll::Scrollbar, spinner::Spinner};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, uniform_list};

mod filters;
mod rows;

use rows::{render_changed_file_row, render_changed_folder_row};

use crate::{
    icons::Octicon,
    pull_request_detail::{ChangedFileTreeRow, PullRequestDetailView},
    visual::{Tone, color, layout, tone_colors},
    widgets::{render_empty_state, render_error_panel_card, render_loading_skeleton_rows},
};

fn render_changed_files_loading() -> AnyElement {
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(render_loading_skeleton_rows(
            "changed-files-loading-skeleton",
            16,
            layout::CHANGED_FILE_TREE_ROW_HEIGHT,
        ))
        .into_any_element()
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn render_changed_files_sidebar(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .debug_selector(|| "changed-files-sidebar".to_string())
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(color::panel_background())
            .overflow_hidden()
            .child(self.render_changed_files_header(cx))
            .child(self.render_changed_files_body(cx))
    }

    pub(super) fn render_changed_files_body(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.selected.detail.files_load.is_loading() && self.selected.detail.files().is_empty() {
            return render_changed_files_loading();
        }

        if let Some(error) = self.selected.detail.files_load.error() {
            return div()
                .flex_1()
                .p_3()
                .child(render_error_panel_card(error.to_string()))
                .into_any_element();
        }

        if self.selected.detail.files().is_empty() {
            return render_empty_state(
                Octicon::File,
                "No changed files",
                "This pull request does not contain any file changes.",
            )
            .debug_selector(|| "changed-files-empty-state".to_string())
            .into_any_element();
        }

        let tree_rows = self.changed_file_tree_rows(cx);
        if tree_rows.is_empty() {
            return render_empty_state(
                Octicon::Search,
                "No matching files",
                "Adjust or clear the changed-file filters to see more results.",
            )
            .debug_selector(|| "changed-files-filtered-empty-state".to_string())
            .into_any_element();
        }

        self.render_changed_files_list(tree_rows, cx)
            .into_any_element()
    }

    pub(super) fn render_changed_files_list(
        &self,
        tree_rows: std::sync::Arc<[ChangedFileTreeRow]>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let row_count = tree_rows.len();

        let list = uniform_list(
            "changed-files-list",
            row_count,
            cx.processor(move |view, range: std::ops::Range<usize>, _window, cx| {
                let mut rows = Vec::with_capacity(range.len());

                for row_index in range {
                    let Some(row) = tree_rows.get(row_index) else {
                        continue;
                    };
                    match row {
                        ChangedFileTreeRow::Folder(folder_row) => {
                            rows.push(render_changed_folder_row(folder_row, cx));
                        }
                        ChangedFileTreeRow::File(file_row) => {
                            let Some(file) = view.selected.detail.files().get(file_row.file_index)
                            else {
                                continue;
                            };
                            rows.push(render_changed_file_row(
                                file_row,
                                file,
                                file_row.file_index == view.active_file_index(),
                                view.selected
                                    .changed_files
                                    .reviewed_file_paths
                                    .contains(&file.path),
                                cx,
                            ));
                        }
                    }
                }

                rows
            }),
        )
        .track_scroll(&self.file_list_scroll)
        .size_full();

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(list)
            .child(Scrollbar::vertical(&self.file_list_scroll))
    }

    pub(super) fn render_changed_files_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let reviewed_count = self.reviewed_file_count();
        let total_count = self.selected.detail.files().len();
        let reviewed_color = if total_count > 0 && reviewed_count == total_count {
            tone_colors(Tone::Success).text
        } else {
            color::text_muted()
        };
        let visible_count = self.visible_file_indices(cx).len();
        let has_active_filter = self.has_active_changed_file_filters();
        let visible_count_label = if has_active_filter {
            format!("{visible_count}/{total_count}")
        } else {
            total_count.to_string()
        };

        div()
            .border_b_1()
            .border_color(color::border())
            .bg(color::content_background())
            .child(
                div()
                    .h(layout::scaled(layout::CHANGED_FILE_TOOLBAR_HEIGHT))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(Octicon::File)
                                    .xsmall()
                                    .text_color(color::text_muted()),
                            )
                            .when(
                                self.selected.detail.files_load.is_loading() && total_count > 0,
                                |element| element.child(Spinner::new().small()),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "changed-files-title".to_string())
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(color::text_primary())
                                    .child("Changed files"),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(if has_active_filter {
                                        color::accent()
                                    } else {
                                        color::text_muted()
                                    })
                                    .child(visible_count_label),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(reviewed_color)
                                    .child(format!("{reviewed_count}/{total_count} reviewed")),
                            )
                            .child(self.render_changed_files_filter_control(cx)),
                    ),
            )
    }
}
