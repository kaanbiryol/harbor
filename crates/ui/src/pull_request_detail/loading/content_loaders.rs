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
    },
};

type PullRequestFilesResult = harbor_github::Result<(Vec<DiffFile>, Vec<Option<ParsedDiff>>)>;

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn spawn_pull_request_metadata_loader(
        &mut self,
        detail_key: PullRequestDetailCacheKey,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.details_load.should_load() {
            return;
        }

        self.selected.detail.details_load.start();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let pull_request = detail_key.pull_request().clone();
        let number = pull_request.number;
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Metadata,
            detail_key,
            "failed to update pull request detail state",
            async move {
                refresh_pull_request_metadata(github_api.as_ref(), store.as_ref(), &pull_request)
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
                        if view.selected.detail.stack_load.should_load() {
                            view.load_selected_pull_request_stack(cx);
                        }
                        view.set_status(format!("Failed to load PR #{number} details"), cx);
                    }
                }
            },
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn spawn_pull_request_files_loader(
        &mut self,
        detail_key: PullRequestDetailCacheKey,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.files_load.should_load() {
            return;
        }

        self.selected.detail.files_load.start();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let pull_request = detail_key.pull_request().clone();
        let head_sha = detail_key.head_sha().to_string();
        let number = pull_request.number;
        self.spawn_diff_files_load(
            detail_key,
            None,
            "failed to update pull request file state",
            async move {
                let refresh = refresh_pull_request_files(
                    github_api.as_ref(),
                    store.as_ref(),
                    &pull_request,
                    &head_sha,
                )
                .await;
                (refresh.result, refresh.cache_error)
            },
            move |view, result, cx| view.apply_pull_request_files_result(number, result, cx),
            cx,
        );
    }

    /// Fetches and parses diff files off the UI thread and hands them to `apply` if the pull
    /// request is still selected. Files that `apply` reports as shown are then highlighted
    /// progressively.
    pub(super) fn spawn_diff_files_load(
        &mut self,
        detail_key: PullRequestDetailCacheKey,
        commit_sha: Option<String>,
        context: &'static str,
        fetch: impl Future<Output = (harbor_github::Result<Vec<DiffFile>>, Option<StorageError>)>
        + Send
        + 'static,
        apply: impl FnOnce(&mut Self, PullRequestFilesResult, &mut Context<Self>) -> bool + 'static,
        cx: &mut Context<Self>,
    ) {
        let auth_generation = self.context.auth_generation;
        let highlight_theme = cx.theme().highlight_theme.clone();
        let task = cx.spawn(async move |this, cx| {
            let (result, cache_error) = cx.background_spawn(fetch).await;
            let result = match result {
                Ok(files) => Ok(cx
                    .background_spawn(async move {
                        let diffs = parse_files(&files);
                        (files, diffs)
                    })
                    .await),
                Err(error) => Err(error),
            };
            let files_for_syntax = result.as_ref().ok().map(|(files, _)| files.clone());
            let update_detail_key = detail_key.clone();
            let shown =
                this.update_in_session_or_log(cx, auth_generation, context, move |view, cx| {
                    if !view.selected_pull_request_matches(&update_detail_key) {
                        return false;
                    }
                    view.report_cache_error(cache_error, cx);
                    apply(view, result, cx)
                });
            if shown != Some(true) {
                return;
            }
            if let Some(files) = files_for_syntax {
                Self::highlight_diff_files_progressively(
                    &this,
                    cx,
                    detail_key,
                    commit_sha,
                    files,
                    highlight_theme,
                )
                .await;
            }
        });
        self.tasks
            .set_selected_pull_request_task(SelectedPullRequestTaskKind::Files, task);
    }

    fn apply_pull_request_files_result(
        &mut self,
        number: u64,
        result: PullRequestFilesResult,
        cx: &mut Context<Self>,
    ) -> bool {
        let shown = result.is_ok();
        match result {
            Ok((files, diffs)) => {
                let count = files.len();
                self.selected.detail.replace_diff_files(files, diffs);
                self.selected.reset_diff_selection();
                self.selected.changed_files.expanded_diff_file_paths.clear();
                self.selected
                    .changed_files
                    .collapsed_diff_file_paths
                    .clear();
                self.reset_changed_file_filters();
                self.sync_reviewed_file_paths_from_files();
                self.ensure_active_file_visible(cx);
                self.review_state.clear_line_anchored_composer();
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
            // A failed refresh keeps the files already shown.
            Err(error) if !self.selected.detail.files().is_empty() => {
                self.selected.detail.files_load.succeed();
                self.set_status(
                    format!("Failed to refresh changed files for PR #{number}: {error}"),
                    cx,
                );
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
                self.selected.reset_diff_selection();
                self.review_state.clear_line_anchored_composer();
                self.sync_diff_list_items(cx);
                self.file_list_scroll.scroll_to_item(0, ScrollStrategy::Top);
                self.reset_diff_list_scroll();
                self.selected.detail.files_load.fail(error.to_string());
                self.set_status(format!("Failed to load changed files for PR #{number}"), cx);
            }
        }

        self.cache_current_pull_request_detail_snapshot();
        cx.notify();
        shown
    }
}
