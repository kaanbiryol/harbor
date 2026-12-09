use crate::gpui_component::{
    Icon, Sizable, StyledExt,
    menu::{ContextMenuExt, PopupMenuItem},
};
use gpui::{AnyElement, Context, div, prelude::*, px};
use harbor_domain::DiffFile;

use crate::labels::leading_truncated_path;
use crate::{
    file_icons::render_file_icon,
    icons::Octicon,
    panels::{render_diff_stats, render_file_review_button},
    pull_request_detail::{ChangedFileFolderRow, ChangedFileRow, PullRequestDetailView},
    visual::{color, layout},
    workspace::async_updates::SessionUpdateExt,
};

pub(super) fn render_changed_folder_row(
    folder: &ChangedFileFolderRow,
    cx: &mut Context<PullRequestDetailView>,
) -> AnyElement {
    let folder_path = folder.path.clone();
    let chevron = if folder.expanded {
        Octicon::ChevronDown
    } else {
        Octicon::ChevronRight
    };
    let folder_icon = if folder.expanded {
        Octicon::FileDirectoryOpen
    } else {
        Octicon::FileDirectory
    };

    div()
        .id(format!("folder-row-{}", folder.path))
        .h(layout::scaled(layout::CHANGED_FILE_TREE_ROW_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .overflow_hidden()
        .pl(file_tree_padding(folder.depth))
        .pr_2()
        .gap_2()
        .text_sm()
        .cursor_pointer()
        .hover(|style| style.bg(color::row_hover()))
        .on_click(cx.listener(move |view, _, _, cx| {
            view.toggle_changed_file_folder(folder_path.clone(), cx);
        }))
        .child(Icon::new(chevron).xsmall().text_color(color::text_muted()))
        .child(
            Icon::new(folder_icon)
                .xsmall()
                .text_color(color::text_muted()),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .font_medium()
                .text_color(color::text_secondary())
                .child(leading_truncated_path(&folder.name, 48)),
        )
        .into_any_element()
}

pub(super) fn render_changed_file_row(
    row: &ChangedFileRow,
    file: &DiffFile,
    selected: bool,
    reviewed: bool,
    cx: &mut Context<PullRequestDetailView>,
) -> AnyElement {
    let index = row.file_index;
    let review_button = render_file_review_button(format!("file-reviewed-{index}"), reviewed);
    let view = cx.weak_entity();

    div()
        .id(("file-row", index))
        .h(layout::scaled(layout::CHANGED_FILE_TREE_ROW_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .overflow_hidden()
        .pl(file_tree_padding(row.depth))
        .pr_2()
        .gap_2()
        .group(CHANGED_FILE_ROW_GROUP)
        .when(selected, |element| element.bg(color::row_selected_active()))
        .hover(move |style| {
            if selected {
                style
            } else {
                style.bg(color::row_hover())
            }
        })
        .on_click(cx.listener(move |view, _, _, cx| {
            view.select_file(index, cx);
        }))
        // Viewed files fade back so the ones left to review stand out.
        .child(
            div()
                .flex_none()
                .when(reviewed, |icon| icon.opacity(0.5))
                .child(render_file_icon(file.status)),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_sm()
                        .text_color(if reviewed {
                            color::text_muted()
                        } else {
                            color::text_primary()
                        })
                        .child(row.name.clone()),
                ),
        )
        .child(
            render_diff_stats(file.additions, file.deletions)
                .when(reviewed, |stats| stats.opacity(0.5)),
        )
        // An unchecked box only shows on hover, so unviewed rows stay quiet.
        .child(
            div()
                .flex_none()
                .when(!reviewed, |checkbox| {
                    checkbox
                        .opacity(0.)
                        .group_hover(CHANGED_FILE_ROW_GROUP, |style| style.opacity(1.))
                })
                .child(review_button.on_click(cx.listener(move |view, _, _, cx| {
                    view.toggle_changed_file_reviewed(index, cx);
                }))),
        )
        .context_menu(move |menu, _, _| {
            let context = "failed to run changed file context menu item";
            let copy_view = view.clone();
            let open_view = view.clone();
            let review_view = view.clone();
            let review_label = if reviewed {
                "Mark as Not Reviewed"
            } else {
                "Mark as Reviewed"
            };
            menu.item(PopupMenuItem::new("Copy Path").on_click(move |_, _, cx| {
                copy_view.update_or_log(cx, context, |view, cx| view.copy_file_path_at(index, cx));
            }))
            .item(
                PopupMenuItem::new("Open on GitHub").on_click(move |_, _, cx| {
                    open_view.update_or_log(cx, context, |view, cx| {
                        view.open_file_on_github_at(index, cx)
                    });
                }),
            )
            .separator()
            .item(PopupMenuItem::new(review_label).on_click(move |_, _, cx| {
                review_view.update_or_log(cx, context, |view, cx| {
                    view.toggle_changed_file_reviewed(index, cx)
                });
            }))
        })
        .into_any_element()
}

const CHANGED_FILE_ROW_GROUP: &str = "changed-file-row";

fn file_tree_padding(depth: usize) -> gpui::Pixels {
    px(layout::CHANGED_FILE_TREE_BASE_INDENT
        + depth as f32 * layout::CHANGED_FILE_TREE_DEPTH_INDENT)
}
