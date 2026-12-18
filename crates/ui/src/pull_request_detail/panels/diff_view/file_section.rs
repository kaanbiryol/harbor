use crate::gpui_component::{Icon, Sizable, StyledExt, clipboard::Clipboard};
use gpui::{AnyElement, Entity, IntoElement, div, prelude::*, px};
use harbor_domain::{DiffFile, FileStatus};

use crate::{
    icons::Octicon,
    pull_request_detail::PullRequestDetailView,
    visual::{color, font},
    widgets::file_icons::render_file_icon,
};

use super::{DIFF_FILE_HEADER_HEIGHT, DIFF_ROW_HEIGHT};
use crate::labels::leading_truncated_path;
use crate::widgets::{render_diff_stats, render_file_review_button};

pub(super) fn render_diff_file_section_header(
    file_index: usize,
    file: DiffFile,
    active: bool,
    reviewed: bool,
    expanded: bool,
    sticky: bool,
    view_entity: Entity<PullRequestDetailView>,
) -> AnyElement {
    let header_id = if sticky {
        format!("sticky-diff-file-header-{file_index}")
    } else {
        format!("diff-file-header-{file_index}")
    };
    let review_button = render_file_review_button(
        format!(
            "{}-diff-file-reviewed-{file_index}",
            if sticky { "sticky" } else { "row" }
        ),
        reviewed,
    );
    let review_button = review_button
        .child(
            div()
                .text_xs()
                .text_color(color::text_muted())
                .child("Viewed"),
        )
        .on_click({
            let view_entity = view_entity.clone();
            move |_, _, cx| {
                view_entity.update(cx, |view, cx| {
                    view.toggle_changed_file_reviewed(file_index, cx);
                });
                cx.stop_propagation();
            }
        });
    let path = file.path.clone();
    let display_path = leading_truncated_path(&path, 72);
    let copy_path = path.clone();
    let copied_status_path = path.clone();
    let copy_button = Clipboard::new(format!(
        "{}-diff-file-path-copy-{file_index}",
        if sticky { "sticky" } else { "row" }
    ))
    .tooltip("Copy file path")
    .value(copy_path)
    .on_copied({
        let view_entity = view_entity.clone();
        move |_, _, cx| {
            view_entity.update(cx, |view, cx| {
                view.set_status(format!("Copied {copied_status_path}"), cx);
            });
        }
    });
    let toggle_section_view_entity = view_entity.clone();
    let chevron = if expanded {
        Octicon::ChevronDown
    } else {
        Octicon::ChevronRight
    };

    div()
        .id(header_id)
        .h(px(DIFF_FILE_HEADER_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3()
        .border_b_1()
        .border_color(if active || sticky {
            color::border()
        } else {
            color::border_subtle()
        })
        .bg(if active {
            color::row_selected_active()
        } else if reviewed {
            color::content_background()
        } else {
            color::elevated_background()
        })
        .font_family(font::UI)
        .text_color(color::text_primary())
        .whitespace_nowrap()
        .cursor_pointer()
        .when(sticky, |element| element.shadow_lg())
        .hover(move |element| {
            if active {
                element
            } else {
                element.bg(color::row_hover())
            }
        })
        .on_click(move |_, _, cx| {
            toggle_section_view_entity.update(cx, |view, cx| {
                view.toggle_diff_file_section(file_index, cx);
            });
            cx.stop_propagation();
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap_2()
                .child(Icon::new(chevron).xsmall().text_color(color::text_muted()))
                .child(render_file_icon(file.status))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_sm()
                        .font_medium()
                        .text_color(if reviewed {
                            color::text_muted()
                        } else {
                            color::text_primary()
                        })
                        .child(display_path),
                )
                .child(div().flex_none().child(copy_button)),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .child(render_diff_stats(file.additions, file.deletions))
                .child(review_button),
        )
        .into_any_element()
}

/// GitHub sends no patch for a file renamed without changes, which has no diff to show,
/// nor for files past its diff size limits.
fn is_renamed_without_changes(file: &DiffFile) -> bool {
    file.status == FileStatus::Renamed && file.additions == 0 && file.deletions == 0
}

pub(super) fn render_diff_unavailable_row(row_index: usize, file: &DiffFile) -> impl IntoElement {
    let renamed_without_changes = is_renamed_without_changes(file);
    div()
        .id(format!("diff-unavailable-{row_index}"))
        .h(px(DIFF_ROW_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .px_2()
        .bg(color::content_background())
        .font_family(font::UI)
        .text_color(if renamed_without_changes {
            color::text_muted()
        } else {
            color::warning()
        })
        .whitespace_nowrap()
        .child(if renamed_without_changes {
            "Renamed without changes."
        } else {
            "Diff unavailable via GitHub API. Local checkout fallback will be added."
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::patched_diff_file;

    #[test]
    fn only_renames_with_no_line_changes_count_as_renamed_without_changes() {
        let renamed = DiffFile {
            status: FileStatus::Renamed,
            additions: 0,
            deletions: 0,
            patch: None,
            ..patched_diff_file()
        };
        assert!(is_renamed_without_changes(&renamed));
        assert!(!is_renamed_without_changes(&DiffFile {
            additions: 3,
            ..renamed.clone()
        }));
        // GitHub reports files past its diff limits with zero changes and no patch too.
        assert!(!is_renamed_without_changes(&DiffFile {
            status: FileStatus::Added,
            ..renamed
        }));
    }
}
