mod cache;
mod state;

pub(crate) use cache::ChangedFileTreeCache;
pub(crate) use state::ChangedFilesUiState;

use std::{collections::HashSet, sync::Arc};

use gpui::{App, Context, ListOffset, ScrollStrategy, px};
use harbor_domain::{DiffFile, FileViewedState};

use crate::{
    actions::PanelTab,
    diff::ParsedDiff,
    pull_request_detail::panels::{
        ContinuousDiffLayoutInput, continuous_diff_items, diff_file_item_index,
        hint_diff_row_heights, sync_diff_list_state,
    },
};

use super::{
    ChangedFileTreeRow, ChangedFileTypeFilter, PullRequestDetailView, changed_file_type_filters,
};
use crate::pull_request_detail::PullRequestDetailCacheKey;

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn active_file(&self) -> Option<&DiffFile> {
        self.selected.detail.files().get(self.active_file_index())
    }

    pub(crate) fn active_file_index(&self) -> usize {
        self.selected.file_index()
    }

    pub(crate) fn active_hunk_index(&self) -> usize {
        self.selected.hunk_index()
    }

    pub(in crate::pull_request_detail) fn diff_files(&self) -> &[DiffFile] {
        self.selected.detail.files()
    }

    pub(in crate::pull_request_detail) fn parsed_diffs(&self) -> &[Option<ParsedDiff>] {
        self.selected.detail.diffs()
    }

    pub(crate) fn reviewed_file_paths(&self) -> &HashSet<String> {
        &self.selected.changed_files.reviewed_file_paths
    }

    pub(in crate::pull_request_detail) fn changed_file_tree_rows(
        &self,
        _cx: &App,
    ) -> Arc<[ChangedFileTreeRow]> {
        self.account.changed_file_cache.rows(
            self.selected.detail.shared_files(),
            &self.selected.changed_files,
        )
    }

    pub(in crate::pull_request_detail) fn visible_file_indices(&self, _cx: &App) -> Arc<[usize]> {
        self.account.changed_file_cache.visible_indices(
            self.selected.detail.shared_files(),
            &self.selected.changed_files,
        )
    }

    pub(in crate::pull_request_detail) fn reviewed_file_count(&self) -> usize {
        self.selected
            .detail
            .files()
            .iter()
            .filter(|file| {
                self.selected
                    .changed_files
                    .reviewed_file_paths
                    .contains(&file.path)
            })
            .count()
    }

    pub(in crate::pull_request_detail) fn changed_file_type_filters(
        &self,
    ) -> Vec<ChangedFileTypeFilter> {
        changed_file_type_filters(
            self.selected.detail.files(),
            &self.selected.changed_files.excluded_file_type_filters,
        )
    }

    pub(in crate::pull_request_detail) fn has_active_changed_file_filters(&self) -> bool {
        self.selected.changed_files.has_active_filters()
    }

    pub(in crate::pull_request_detail) fn has_owned_file_filter_data(&self) -> bool {
        !self.selected.changed_files.owned_file_paths.is_empty()
    }

    pub(in crate::pull_request_detail) fn file_tree_row_index_for_file(
        &self,
        file_index: usize,
        cx: &App,
    ) -> Option<usize> {
        self.changed_file_tree_rows(cx)
            .iter()
            .position(|row| matches!(row, ChangedFileTreeRow::File(file_row) if file_row.file_index == file_index))
    }

    fn diff_item_index_for_file(&self, file_index: usize) -> Option<usize> {
        diff_file_item_index(&self.diff_list_items, file_index)
    }

    pub(crate) fn sync_diff_list_items(&mut self, cx: &mut Context<Self>) {
        self.prepare_diff_display(cx);
        let visible_file_indices = self.visible_file_indices(cx);
        let next_items = continuous_diff_items(ContinuousDiffLayoutInput {
            files: self.selected.detail.files(),
            diffs: self.selected.detail.diffs(),
            visible_file_indices: &visible_file_indices,
            reviewed_file_paths: &self.selected.changed_files.reviewed_file_paths,
            expanded_diff_file_paths: &self.selected.changed_files.expanded_diff_file_paths,
            collapsed_diff_file_paths: &self.selected.changed_files.collapsed_diff_file_paths,
            review_threads: self.diff_review_threads(),
            review_composer: self.review_state.review_composer_state.inline_composer(),
        });
        // GPUI drops every height hint on a list's first layout, so hinting a list that was
        // never laid out only costs a full pass over its rows.
        let laid_out = self.diff_list_state.viewport_bounds().size.width > px(0.0);
        if sync_diff_list_state(&self.diff_list_state, &mut self.diff_list_items, next_items)
            && laid_out
        {
            hint_diff_row_heights(
                &self.diff_list_state,
                self.context.preferences.code_font_size,
            );
        }
    }

    pub(super) fn clear_diff_list_items(&mut self) {
        sync_diff_list_state(&self.diff_list_state, &mut self.diff_list_items, Vec::new());
    }

    pub(in crate::pull_request_detail) fn scroll_diff_list_to_item(&mut self, item_index: usize) {
        self.diff_list_state.scroll_to(ListOffset {
            item_ix: item_index,
            offset_in_item: px(0.0),
        });
    }

    pub(in crate::pull_request_detail) fn reset_diff_list_scroll(&mut self) {
        self.scroll_diff_list_to_item(0);
    }

    /// Selects the first file of the changed-file tree, which lists folders before root files,
    /// so it is not always the first file GitHub returned.
    pub(in crate::pull_request_detail) fn select_first_visible_file(&mut self, cx: &App) {
        self.selected.reset_diff_selection();
        if let Some(file_index) = self.visible_file_indices(cx).first().copied() {
            self.selected.select_file_index(file_index);
        }
    }

    /// Syncs the diff list, first selecting the first visible file when the filters hide the
    /// active one. Large pull requests have hundreds of thousands of diff rows, so callers sync
    /// once through this rather than again after it.
    pub(in crate::pull_request_detail) fn sync_diff_list_with_visible_active_file(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let visible_files = self.visible_file_indices(cx);
        let reselected_file_index = visible_files
            .first()
            .copied()
            .filter(|_| !visible_files.contains(&self.active_file_index()));
        if let Some(file_index) = reselected_file_index {
            self.selected.select_file_index(file_index);
            self.review_state.clear_composer();
        }
        self.sync_diff_list_items(cx);

        if let Some(file_index) = reselected_file_index {
            if let Some(row_index) = self.file_tree_row_index_for_file(file_index, cx) {
                self.file_list_scroll
                    .scroll_to_item(row_index, ScrollStrategy::Center);
            }
            if let Some(item_index) = self.diff_item_index_for_file(file_index) {
                self.scroll_diff_list_to_item(item_index);
            } else {
                self.reset_diff_list_scroll();
            }
        }
    }

    pub(super) fn prune_reviewed_file_paths(&mut self) {
        let file_paths = self
            .selected
            .detail
            .files()
            .iter()
            .map(|file| file.path.clone())
            .collect::<HashSet<_>>();
        self.selected.changed_files.retain_paths(&file_paths);
    }

    pub(crate) fn sync_reviewed_file_paths_from_files(&mut self) {
        self.selected.changed_files.reviewed_file_paths = self
            .selected
            .detail
            .files()
            .iter()
            .filter(|file| file.viewed_state == FileViewedState::Viewed)
            .map(|file| file.path.clone())
            .collect();
        self.prune_reviewed_file_paths();
    }

    fn set_changed_file_reviewed_by_path(&mut self, path: &str, reviewed: bool) {
        self.selected.changed_files.set_reviewed(path, reviewed);
        let viewed_state = if reviewed {
            FileViewedState::Viewed
        } else {
            FileViewedState::Unviewed
        };
        self.selected
            .detail
            .set_file_viewed_state(path, viewed_state);
    }

    pub(in crate::pull_request_detail) fn reset_changed_file_filters(&mut self) {
        self.selected.changed_files.reset_filters();
    }

    pub(in crate::pull_request_detail) fn select_file(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self
            .selected
            .detail
            .files()
            .get(index)
            .map(|file| file.path.clone())
        {
            self.selected.select_file_index(index);
            self.active_tab = PanelTab::Diff;
            self.review_state.clear_composer();
            self.sync_diff_list_items(cx);
            if let Some(row_index) = self.file_tree_row_index_for_file(index, cx) {
                self.file_list_scroll
                    .scroll_to_item(row_index, ScrollStrategy::Center);
            }
            if let Some(item_index) = self.diff_item_index_for_file(index) {
                self.scroll_diff_list_to_item(item_index);
            }
            self.set_status(format!("Selected {path}"), cx);
        }

        cx.notify();
    }

    pub(crate) fn toggle_diff_file_section(&mut self, file_index: usize, cx: &mut Context<Self>) {
        let Some(file) = self.selected.detail.files().get(file_index) else {
            self.set_status("No changed file section to toggle".to_string(), cx);
            return;
        };

        let path = file.path.clone();
        let status = if self.selected.changed_files.toggle_diff_section(&path) {
            format!("Expanded {path}")
        } else {
            format!("Collapsed {path}")
        };
        self.set_status(status, cx);

        self.sync_diff_list_items(cx);
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn toggle_changed_file_folder(
        &mut self,
        folder_path: String,
        cx: &mut Context<Self>,
    ) {
        let status = if self.selected.changed_files.toggle_folder(&folder_path) {
            format!("Expanded {folder_path}")
        } else {
            format!("Collapsed {folder_path}")
        };

        self.sync_diff_list_with_visible_active_file(cx);
        self.set_status(status, cx);
    }

    pub(crate) fn toggle_changed_file_reviewed(
        &mut self,
        file_index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .selected
            .detail
            .files()
            .get(file_index)
            .map(|file| file.path.clone())
        else {
            self.set_status("No changed file to mark reviewed".to_string(), cx);
            return;
        };

        let Some(pull_request) = self.selected_pull_request().cloned() else {
            self.set_status(
                "No pull request selected for file viewed sync".to_string(),
                cx,
            );
            return;
        };
        if pull_request.node_id.is_empty() {
            self.set_status(
                "Cannot sync file viewed state without a pull request node ID".to_string(),
                cx,
            );
            cx.notify();
            return;
        }

        let reviewed = !self
            .selected
            .changed_files
            .reviewed_file_paths
            .contains(&path);
        self.set_changed_file_reviewed_by_path(&path, reviewed);

        let github_api = self.github_api_for_request();
        let pull_request_node_id = pull_request.node_id.clone();
        let sync_path = path.clone();
        self.spawn_for_pull_request(
            PullRequestDetailCacheKey::for_pull_request(&pull_request),
            "failed to update pull request file viewed state",
            {
                let sync_path = sync_path.clone();
                async move {
                    if reviewed {
                        github_api
                            .mark_pull_request_file_viewed(&pull_request_node_id, &sync_path)
                            .await
                    } else {
                        github_api
                            .unmark_pull_request_file_viewed(&pull_request_node_id, &sync_path)
                            .await
                    }
                }
            },
            move |view, result, is_still_selected, cx| {
                let Err(error) = result else {
                    return;
                };

                if is_still_selected
                    && view
                        .selected
                        .changed_files
                        .reviewed_file_paths
                        .contains(&sync_path)
                        == reviewed
                {
                    view.set_changed_file_reviewed_by_path(&sync_path, !reviewed);
                    view.sync_diff_list_items(cx);
                }
                let message = if reviewed {
                    format!("Failed to mark {sync_path} as reviewed: {error}")
                } else {
                    format!("Failed to mark {sync_path} as unreviewed: {error}")
                };
                view.report_error(message, cx);
            },
            cx,
        )
        .detach();

        let reviewed_count = self.reviewed_file_count();
        let total_count = self.selected.detail.files().len();

        self.sync_diff_list_items(cx);
        self.set_status(
            if reviewed {
                format!("Marked {path} as reviewed ({reviewed_count}/{total_count})")
            } else {
                format!("Marked {path} as unreviewed ({reviewed_count}/{total_count})")
            },
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn toggle_changed_file_type_filter(
        &mut self,
        file_type: String,
        cx: &mut Context<Self>,
    ) {
        let included = self
            .selected
            .changed_files
            .toggle_file_type_filter(&file_type);
        let visible_count = self.visible_file_indices(cx).len();

        self.sync_diff_list_with_visible_active_file(cx);
        self.set_status(
            if included {
                format!("Included {file_type} files ({visible_count} visible)")
            } else {
                format!("Excluded {file_type} files ({visible_count} visible)")
            },
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn include_all_changed_file_types(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.selected
            .changed_files
            .excluded_file_type_filters
            .clear();
        self.sync_diff_list_with_visible_active_file(cx);
        let visible_count = self.visible_file_indices(cx).len();
        self.set_status(
            format!("Included all file types ({visible_count} visible)"),
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn show_all_changed_files(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.selected.changed_files.show_files_owned_by_current_user = false;
        self.sync_diff_list_with_visible_active_file(cx);
        let visible_count = self.visible_file_indices(cx).len();
        self.set_status(
            format!("Showing all changed files ({visible_count} visible)"),
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn toggle_files_owned_by_current_user_filter(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if !self.has_owned_file_filter_data() {
            self.set_status(
                "No owned-file metadata is available for this pull request".to_string(),
                cx,
            );
            return;
        }

        let showing_owned = self.selected.changed_files.toggle_owned_file_filter();
        self.sync_diff_list_with_visible_active_file(cx);
        let visible_count = self.visible_file_indices(cx).len();

        self.set_status(
            if showing_owned {
                format!("Showing {visible_count} files owned by you")
            } else {
                format!("Showing {visible_count} changed files")
            },
            cx,
        );
    }

    pub(crate) fn refresh_owned_file_filters(&mut self, cx: &mut Context<Self>) {
        let detail_key = self.selected_pull_request_detail_key();
        let current_user_login = self.context.login.clone();
        let repository_path = self.current_repository_local_path().cloned();
        let (Some(current_user_login), Some(repository_path), false) = (
            current_user_login,
            repository_path,
            self.selected.detail.files().is_empty(),
        ) else {
            let filter_changed = self.has_owned_file_filter_data()
                || self.selected.changed_files.show_files_owned_by_current_user;
            self.selected.changed_files.owned_file_paths.clear();
            self.selected.changed_files.show_files_owned_by_current_user = false;
            if filter_changed {
                self.sync_diff_list_items(cx);
            }
            cx.notify();
            return;
        };

        let files = self.selected.detail.shared_files();
        let selected_repository = self.current_repository().cloned();
        self.spawn_in_session(
            "failed to update file ownership filters",
            async move {
                harbor_git::codeowners_owned_paths(
                    &repository_path,
                    files.iter().map(|file| file.path.as_str()),
                    &current_user_login,
                )
            },
            move |view, result, cx| {
                if view.selected_pull_request_detail_key() != detail_key
                    || view.current_repository().cloned() != selected_repository
                {
                    return;
                }

                let paths = result.unwrap_or_else(|error| {
                    tracing::warn!(%error, "failed to read CODEOWNERS");
                    Default::default()
                });
                let changed_files = &mut view.selected.changed_files;
                let mut filter_changed = paths != changed_files.owned_file_paths;
                changed_files.owned_file_paths = paths;
                if changed_files.owned_file_paths.is_empty()
                    && changed_files.show_files_owned_by_current_user
                {
                    changed_files.show_files_owned_by_current_user = false;
                    filter_changed = true;
                }
                if filter_changed {
                    view.sync_diff_list_with_visible_active_file(cx);
                }
            },
            cx,
        )
        .detach();
    }
}
