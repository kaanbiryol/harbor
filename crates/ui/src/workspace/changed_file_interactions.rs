use std::{collections::HashSet, sync::Arc};

use gpui::{App, AppContext, Context, ListOffset, ScrollStrategy, px};
use harbor_domain::{DiffFile, FileViewedState};

use crate::{
    actions::PanelTab,
    diff::ParsedDiff,
    panels::{
        ContinuousDiffLayoutInput, continuous_diff_items, diff_file_item_index,
        hint_diff_row_heights, sync_diff_list_state,
    },
    workspace::async_updates::AppViewAsyncUpdateExt,
};

use super::{
    AppView, ChangedFileTreeRow, ChangedFileTypeFilter, PullRequestDetailCacheKey,
    changed_file_type_filters, log_entity_update_error,
};

impl AppView {
    pub(crate) fn active_file(&self) -> Option<&DiffFile> {
        self.selected.detail.files().get(self.active_file_index())
    }

    pub(crate) fn active_file_index(&self) -> usize {
        self.selection_state.file_index()
    }

    pub(crate) fn active_hunk_index(&self) -> usize {
        self.selection_state.hunk_index()
    }

    pub(crate) fn diff_files(&self) -> &[DiffFile] {
        self.selected.detail.files()
    }

    pub(crate) fn parsed_diffs(&self) -> &[Option<ParsedDiff>] {
        self.selected.detail.diffs()
    }

    pub(crate) fn reviewed_file_paths(&self) -> &HashSet<String> {
        &self.selected.changed_files.reviewed_file_paths
    }

    pub(crate) fn changed_file_tree_rows(&self, _cx: &App) -> Arc<[ChangedFileTreeRow]> {
        self.account.changed_file_cache.rows(
            self.selected.detail.shared_files(),
            &self.selected.changed_files,
        )
    }

    pub(crate) fn visible_file_indices(&self, _cx: &App) -> Arc<[usize]> {
        self.account.changed_file_cache.visible_indices(
            self.selected.detail.shared_files(),
            &self.selected.changed_files,
        )
    }

    pub(crate) fn reviewed_file_count(&self) -> usize {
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

    pub(crate) fn changed_file_type_filters(&self) -> Vec<ChangedFileTypeFilter> {
        changed_file_type_filters(
            self.selected.detail.files(),
            &self.selected.changed_files.excluded_file_type_filters,
        )
    }

    pub(crate) fn included_file_type_filter_count(&self) -> usize {
        self.changed_file_type_filters()
            .into_iter()
            .filter(|filter| filter.included)
            .count()
    }

    pub(crate) fn has_active_changed_file_filters(&self) -> bool {
        !self
            .selected
            .changed_files
            .excluded_file_type_filters
            .is_empty()
            || self.selected.changed_files.show_files_owned_by_current_user
    }

    pub(crate) fn has_owned_file_filter_data(&self) -> bool {
        !self.selected.changed_files.owned_file_paths.is_empty()
    }

    pub(super) fn file_tree_row_index_for_file(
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
            review_threads: self.review_state.review_threads(),
            review_composer: self.review_state.review_composer_state.inline_composer(),
        });
        if sync_diff_list_state(&self.diff_list_state, &mut self.diff_list_items, next_items) {
            hint_diff_row_heights(&self.diff_list_state, self.preferences.value.code_font_size);
        }
    }

    pub(super) fn clear_diff_list_items(&mut self) {
        sync_diff_list_state(&self.diff_list_state, &mut self.diff_list_items, Vec::new());
    }

    pub(super) fn scroll_diff_list_to_item(&mut self, item_index: usize) {
        self.diff_list_state.scroll_to(ListOffset {
            item_ix: item_index,
            offset_in_item: px(0.0),
        });
    }

    pub(super) fn reset_diff_list_scroll(&mut self) {
        self.scroll_diff_list_to_item(0);
    }

    pub(crate) fn ensure_active_file_visible(&mut self, cx: &mut Context<Self>) {
        let visible_files = self.visible_file_indices(cx);
        if visible_files.is_empty() || visible_files.contains(&self.active_file_index()) {
            return;
        }

        if let Some(file_index) = visible_files.first().copied() {
            self.select_diff_file_index(file_index);
            self.review_state.clear_composer_and_action_state();
            self.sync_diff_list_items(cx);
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
        self.selected
            .changed_files
            .reviewed_file_paths
            .retain(|path| file_paths.contains(path));
        self.selected
            .changed_files
            .owned_file_paths
            .retain(|path| file_paths.contains(path));
        self.selected
            .changed_files
            .expanded_diff_file_paths
            .retain(|path| file_paths.contains(path));
        self.selected
            .changed_files
            .collapsed_diff_file_paths
            .retain(|path| file_paths.contains(path));
    }

    pub(super) fn sync_reviewed_file_paths_from_files(&mut self) {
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
        self.selected
            .changed_files
            .expanded_diff_file_paths
            .remove(path);
        self.selected
            .changed_files
            .collapsed_diff_file_paths
            .remove(path);

        if reviewed {
            self.selected
                .changed_files
                .reviewed_file_paths
                .insert(path.to_string());
            self.selected
                .detail
                .set_file_viewed_state(path, FileViewedState::Viewed);
        } else {
            self.selected.changed_files.reviewed_file_paths.remove(path);
            self.selected
                .detail
                .set_file_viewed_state(path, FileViewedState::Unviewed);
        }
    }

    pub(crate) fn reset_changed_file_filters(&mut self) {
        self.selected
            .changed_files
            .excluded_file_type_filters
            .clear();
        self.selected.changed_files.show_files_owned_by_current_user = false;
    }

    pub(crate) fn select_file(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(path) = self
            .selected
            .detail
            .files()
            .get(index)
            .map(|file| file.path.clone())
        {
            self.select_diff_file_index(index);
            self.active_tab = PanelTab::Diff;
            self.review_state.clear_composer_and_action_state();
            self.sync_diff_list_items(cx);
            if let Some(row_index) = self.file_tree_row_index_for_file(index, cx) {
                self.file_list_scroll
                    .scroll_to_item(row_index, ScrollStrategy::Center);
            }
            if let Some(item_index) = self.diff_item_index_for_file(index) {
                self.scroll_diff_list_to_item(item_index);
            }
            self.status = format!("Selected {path}");
        }

        cx.notify();
    }

    pub(crate) fn toggle_diff_file_section(&mut self, file_index: usize, cx: &mut Context<Self>) {
        let Some(file) = self.selected.detail.files().get(file_index) else {
            self.set_status("No changed file section to toggle".to_string(), cx);
            return;
        };

        let path = file.path.clone();
        let reviewed = self
            .selected
            .changed_files
            .reviewed_file_paths
            .contains(&path);
        let expanded = self
            .selected
            .changed_files
            .expanded_diff_file_paths
            .contains(&path)
            || (!reviewed
                && !self
                    .selected
                    .changed_files
                    .collapsed_diff_file_paths
                    .contains(&path));

        self.selected
            .changed_files
            .expanded_diff_file_paths
            .remove(&path);
        self.selected
            .changed_files
            .collapsed_diff_file_paths
            .remove(&path);

        self.status = if expanded {
            if !reviewed {
                self.selected
                    .changed_files
                    .collapsed_diff_file_paths
                    .insert(path.clone());
            }
            format!("Collapsed {path}")
        } else {
            self.selected
                .changed_files
                .expanded_diff_file_paths
                .insert(path.clone());
            format!("Expanded {path}")
        };

        self.sync_diff_list_items(cx);
        cx.notify();
    }

    pub(crate) fn toggle_changed_file_folder(
        &mut self,
        folder_path: String,
        cx: &mut Context<Self>,
    ) {
        let status = if self
            .selected
            .changed_files
            .collapsed_file_tree_folders
            .remove(&folder_path)
        {
            format!("Expanded {folder_path}")
        } else {
            self.selected
                .changed_files
                .collapsed_file_tree_folders
                .insert(folder_path.clone());
            format!("Collapsed {folder_path}")
        };

        self.ensure_active_file_visible(cx);
        self.sync_diff_list_items(cx);
        self.set_status(status, cx);
    }

    pub(crate) fn toggle_changed_file_reviewed(
        &mut self,
        file_index: usize,
        cx: &mut Context<Self>,
    ) {
        let auth_generation = self.auth_generation;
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
            self.status =
                "Cannot sync file viewed state without a pull request node ID".to_string();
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
        let detail_key = PullRequestDetailCacheKey::for_pull_request(&pull_request);
        let pull_request_node_id = pull_request.node_id.clone();
        let sync_path = path.clone();
        cx.spawn(async move |this, cx| {
            let result = if reviewed {
                github_api
                    .mark_pull_request_file_viewed(&pull_request_node_id, &sync_path)
                    .await
            } else {
                github_api
                    .unmark_pull_request_file_viewed(&pull_request_node_id, &sync_path)
                    .await
            };

            if let Err(error) = result {
                let error = error.to_string();
                this.update_in_session_or_log(
                    cx,
                    auth_generation,
                    "failed to update pull request file viewed state",
                    move |view, cx| {
                        if !view.selected_pull_request_matches(&detail_key) {
                            return;
                        }

                        if view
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
                );
            }
        })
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

    pub(crate) fn toggle_changed_file_type_filter(
        &mut self,
        file_type: String,
        cx: &mut Context<Self>,
    ) {
        let included = if self
            .selected
            .changed_files
            .excluded_file_type_filters
            .remove(&file_type)
        {
            true
        } else {
            self.selected
                .changed_files
                .excluded_file_type_filters
                .insert(file_type.clone());
            false
        };
        let visible_count = self.visible_file_indices(cx).len();

        self.ensure_active_file_visible(cx);
        self.sync_diff_list_items(cx);
        self.set_status(
            if included {
                format!("Included {file_type} files ({visible_count} visible)")
            } else {
                format!("Excluded {file_type} files ({visible_count} visible)")
            },
            cx,
        );
    }

    pub(crate) fn include_all_changed_file_types(&mut self, cx: &mut Context<Self>) {
        self.selected
            .changed_files
            .excluded_file_type_filters
            .clear();
        self.ensure_active_file_visible(cx);
        self.sync_diff_list_items(cx);
        let visible_count = self.visible_file_indices(cx).len();
        self.set_status(
            format!("Included all file types ({visible_count} visible)"),
            cx,
        );
    }

    pub(crate) fn show_all_changed_files(&mut self, cx: &mut Context<Self>) {
        self.selected.changed_files.show_files_owned_by_current_user = false;
        self.ensure_active_file_visible(cx);
        self.sync_diff_list_items(cx);
        let visible_count = self.visible_file_indices(cx).len();
        self.set_status(
            format!("Showing all changed files ({visible_count} visible)"),
            cx,
        );
    }

    pub(crate) fn toggle_files_owned_by_current_user_filter(&mut self, cx: &mut Context<Self>) {
        if !self.has_owned_file_filter_data() {
            self.set_status(
                "No owned-file metadata is available for this pull request".to_string(),
                cx,
            );
            return;
        }

        self.selected.changed_files.show_files_owned_by_current_user =
            !self.selected.changed_files.show_files_owned_by_current_user;
        self.ensure_active_file_visible(cx);
        self.sync_diff_list_items(cx);
        let visible_count = self.visible_file_indices(cx).len();

        self.set_status(
            if self.selected.changed_files.show_files_owned_by_current_user {
                format!("Showing {visible_count} files owned by you")
            } else {
                format!("Showing {visible_count} changed files")
            },
            cx,
        );
    }

    pub(crate) fn refresh_owned_file_filters(&mut self, cx: &mut Context<Self>) {
        let auth_generation = self.auth_generation;
        let detail_key = self.selected_pull_request_detail_key();
        let Some(current_user_login) = self.account.login.clone() else {
            self.selected.changed_files.owned_file_paths.clear();
            self.selected.changed_files.show_files_owned_by_current_user = false;
            self.sync_diff_list_items(cx);
            cx.notify();
            return;
        };
        let Some(repository_path) = self.current_repository_local_path().cloned() else {
            self.selected.changed_files.owned_file_paths.clear();
            self.selected.changed_files.show_files_owned_by_current_user = false;
            self.sync_diff_list_items(cx);
            cx.notify();
            return;
        };
        if self.selected.detail.files().is_empty() {
            self.selected.changed_files.owned_file_paths.clear();
            self.selected.changed_files.show_files_owned_by_current_user = false;
            self.sync_diff_list_items(cx);
            cx.notify();
            return;
        }

        let files = self.selected.detail.files().to_vec();
        let selected_repository = self.current_repository().cloned();
        let selected_pr_number = self.selected_pull_request_number();
        let task = cx.background_spawn(async move {
            harbor_git::codeowners_owned_paths(
                &repository_path,
                files.iter().map(|file| file.path.as_str()),
                &current_user_login,
            )
        });

        cx.spawn(async move |this, cx| {
            let result = task.await;

            if let Err(error) = this.update(cx, move |view, cx| {
                if view.auth_generation != auth_generation
                    || view.selected_pull_request_detail_key() != detail_key
                {
                    return;
                }
                if view.current_repository().cloned() != selected_repository
                    || view.selected_pull_request_number() != selected_pr_number
                {
                    return;
                }

                match result {
                    Ok(paths) => {
                        view.selected.changed_files.owned_file_paths = paths;
                    }
                    Err(_) => {
                        view.selected.changed_files.owned_file_paths.clear();
                    }
                }

                if !view.has_owned_file_filter_data() {
                    view.selected.changed_files.show_files_owned_by_current_user = false;
                }
                view.ensure_active_file_visible(cx);
                view.sync_diff_list_items(cx);
                cx.notify();
            }) {
                log_entity_update_error("failed to update file ownership filters", error);
            }
        })
        .detach();
    }
}
