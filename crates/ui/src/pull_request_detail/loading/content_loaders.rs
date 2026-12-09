use crate::gpui_component::ActiveTheme;
use gpui::{AppContext, Context, ScrollStrategy};
use harbor_domain::DiffFile;
use harbor_storage::StorageError;
use harbor_sync::{SyncTarget, refresh_pull_request_files, refresh_pull_request_metadata};

use crate::{
    async_updates::SessionUpdateExt,
    diff::{ParsedDiff, parse_files},
    pull_request_detail::{
        PullRequestDetailCacheKey, PullRequestDetailView, SelectedPullRequestTaskKind,
        loading::SelectedPullRequestLoad,
    },
};

type PullRequestFilesResult = harbor_github::Result<(Vec<DiffFile>, Vec<Option<ParsedDiff>>)>;

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn spawn_pull_request_metadata_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.details_load.should_load() {
            return;
        }

        self.selected.detail.details_load.start();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let detail_key = load.detail_key();
        let SelectedPullRequestLoad { repo, number, .. } = load;
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Metadata,
            detail_key,
            "failed to update pull request detail state",
            async move {
                refresh_pull_request_metadata(github_api.as_ref(), store.as_ref(), &repo, number)
                    .await
            },
            move |view, refresh, cx| {
                view.report_cache_error(refresh.cache_error, cx);
                match refresh.result {
                    Ok(detail) => {
                        view.apply_pull_request_metadata(detail, cx);
                        view.set_status(format!("Loaded PR #{number} details"), cx);
                    }
                    Err(error) => {
                        view.mark_sync_failure(SyncTarget::SelectedPullRequestMetadata, cx);
                        view.selected.detail.details_load.fail(error.to_string());
                        view.set_status(format!("Failed to load PR #{number} details"), cx);
                    }
                }
            },
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn spawn_pull_request_files_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        cx: &mut Context<Self>,
    ) {
        let auth_generation = self.context.auth_generation;
        if !self.selected.detail.files_load.should_load() {
            return;
        }

        self.selected.detail.files_load.start();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let detail_key = load.detail_key();
        self.tasks.set_selected_pull_request_task(
            SelectedPullRequestTaskKind::Files,
            cx.spawn({
                let repo = load.repo;
                let number = load.number;
                let head_sha = load.head_sha;
                let highlight_theme = cx.theme().highlight_theme.clone();

                async move |this, cx| {
                    let refresh = cx
                        .background_spawn({
                            async move {
                                refresh_pull_request_files(
                                    github_api.as_ref(),
                                    store.as_ref(),
                                    &repo,
                                    number,
                                    &head_sha,
                                )
                                .await
                            }
                        })
                        .await;
                    let result = match refresh.result {
                        Ok(files) => Ok(cx
                            .background_spawn(async move {
                                let diffs = parse_files(&files);
                                (files, diffs)
                            })
                            .await),
                        Err(error) => Err(error),
                    };
                    let update_detail_key = detail_key.clone();

                    let Some(files_for_syntax) = this
                        .update_in_session_or_log(
                            cx,
                            auth_generation,
                            "failed to update pull request file state",
                            move |view, cx| {
                                view.apply_pull_request_files_result(
                                    &update_detail_key,
                                    result,
                                    refresh.cache_error,
                                    cx,
                                )
                            },
                        )
                        .flatten()
                    else {
                        return;
                    };

                    Self::highlight_diff_files_progressively(
                        &this,
                        cx,
                        detail_key,
                        None,
                        files_for_syntax,
                        highlight_theme,
                    )
                    .await;
                }
            }),
        );
    }

    fn apply_pull_request_files_result(
        &mut self,
        detail_key: &PullRequestDetailCacheKey,
        result: PullRequestFilesResult,
        cache_error: Option<StorageError>,
        cx: &mut Context<Self>,
    ) -> Option<Vec<DiffFile>> {
        if !self.selected_pull_request_matches(detail_key) {
            return None;
        }
        let number = detail_key.number();

        self.report_cache_error(cache_error, cx);
        let files_for_syntax = result.as_ref().ok().map(|(files, _)| files.clone());
        match result {
            Ok((files, diffs)) => {
                let count = files.len();
                self.selected.detail.replace_diff_files(files, diffs);
                self.reset_diff_selection();
                self.selected.changed_files.expanded_diff_file_paths.clear();
                self.selected
                    .changed_files
                    .collapsed_diff_file_paths
                    .clear();
                self.reset_changed_file_filters();
                self.sync_reviewed_file_paths_from_files();
                self.ensure_active_file_visible(cx);
                self.review_state.clear_composer_and_action_state();
                self.sync_diff_list_items(cx);
                self.refresh_owned_file_filters(cx);
                let row_index = self
                    .file_tree_row_index_for_file(self.active_file_index(), cx)
                    .unwrap_or(0);
                self.file_list_scroll
                    .scroll_to_item(row_index, ScrollStrategy::Top);
                self.reset_diff_list_scroll();
                self.selected.detail.files_load.succeed();
                self.set_status(format!("Loaded {count} changed files for PR #{number}"), cx);
            }
            Err(error) => {
                self.selected.detail.clear_diff_files();
                self.selected
                    .changed_files
                    .collapsed_file_tree_folders
                    .clear();
                self.selected.changed_files.expanded_diff_file_paths.clear();
                self.selected
                    .changed_files
                    .collapsed_diff_file_paths
                    .clear();
                self.selected.changed_files.reviewed_file_paths.clear();
                self.reset_changed_file_filters();
                self.selected.changed_files.owned_file_paths.clear();
                self.reset_diff_selection();
                self.review_state.clear_composer_and_action_state();
                self.sync_diff_list_items(cx);
                self.file_list_scroll.scroll_to_item(0, ScrollStrategy::Top);
                self.reset_diff_list_scroll();
                self.selected.detail.files_load.fail(error.to_string());
                self.set_status(format!("Failed to load changed files for PR #{number}"), cx);
            }
        }

        self.cache_current_pull_request_detail_snapshot(cx);
        cx.notify();
        files_for_syntax
    }
}
