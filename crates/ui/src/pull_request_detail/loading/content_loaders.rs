use crate::gpui_component::ActiveTheme;
use std::collections::HashMap;

use gpui::{AppContext, Context, ScrollStrategy, Task};
use harbor_domain::{DiffFile, FileViewedState, PullRequestRef};
use harbor_storage::{AccountCache, StorageError};
use harbor_sync::{SyncTarget, cache_pull_request_files, refresh_pull_request_metadata};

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
                        cx.notify();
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
        let pull_request = detail_key.pull_request().clone();
        let number = pull_request.number;
        // Viewed states page through GraphQL one request at a time, so on a large pull request
        // they arrive long after the files, which show without waiting for them.
        let viewed_states = self.fetch_file_viewed_states(&pull_request, cx);
        let viewed_states_key = detail_key.clone();
        self.spawn_diff_files_load(
            detail_key,
            None,
            "failed to update pull request file state",
            async move {
                (
                    github_api.list_pull_request_files(&pull_request).await,
                    None,
                )
            },
            move |view, result, cx| {
                let shown = view.apply_pull_request_files_result(number, result, cx);
                if shown {
                    view.spawn_file_viewed_states_load(viewed_states_key, viewed_states, cx);
                } else {
                    view.selected.detail.viewed_states_load.reset();
                }
                shown
            },
            cx,
        );
    }

    fn fetch_file_viewed_states(
        &mut self,
        pull_request: &PullRequestRef,
        cx: &mut Context<Self>,
    ) -> Task<harbor_github::Result<HashMap<String, FileViewedState>>> {
        self.selected.detail.start_viewed_states_load();
        let github_api = self.github_api_for_request();
        let pull_request = pull_request.clone();
        cx.background_spawn(async move {
            github_api
                .list_pull_request_file_viewed_states(&pull_request)
                .await
        })
    }

    /// Loads the viewed states of files that are shown without them, such as when the pull
    /// request was left before they arrived.
    pub(in crate::pull_request_detail) fn load_file_viewed_states_if_needed(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let detail = &self.selected.detail;
        if self.showing_commit_diff()
            || !detail.files_load.is_loaded()
            || !detail.viewed_states_load.should_load()
            || detail.files().is_empty()
        {
            return;
        }
        let Some(detail_key) = self.selected_pull_request_detail_key() else {
            return;
        };
        let viewed_states = self.fetch_file_viewed_states(detail_key.pull_request(), cx);
        self.spawn_file_viewed_states_load(detail_key, viewed_states, cx);
    }

    fn spawn_file_viewed_states_load(
        &mut self,
        detail_key: PullRequestDetailCacheKey,
        viewed_states: Task<harbor_github::Result<HashMap<String, FileViewedState>>>,
        cx: &mut Context<Self>,
    ) {
        let store = self.cache_store();
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::FileViewedStates,
            detail_key.clone(),
            "failed to update pull request file viewed states",
            viewed_states,
            move |view, result, cx| {
                // The pull request's files only come back from the snapshot taken before the
                // commit was shown.
                if view.showing_commit_diff() {
                    view.selected.detail.viewed_states_load.reset();
                    return;
                }
                match result {
                    Ok(viewed_states) => {
                        view.apply_file_viewed_states(&viewed_states, cx);
                        view.selected.detail.viewed_states_load.succeed();
                        if let Some(store) = store {
                            view.cache_pull_request_files(store, detail_key, cx);
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            "showing pull request files without their viewed states"
                        );
                        view.selected
                            .detail
                            .viewed_states_load
                            .fail(error.to_string());
                    }
                }
            },
            cx,
        );
    }

    fn apply_file_viewed_states(
        &mut self,
        viewed_states: &HashMap<String, FileViewedState>,
        cx: &mut Context<Self>,
    ) {
        self.selected.detail.set_file_viewed_states(viewed_states);
        self.sync_reviewed_file_paths_from_files();
        self.sync_diff_list_items(cx);
        cx.notify();
    }

    /// Saves the files once they carry their viewed states. The save finishes even when
    /// another pull request is opened meanwhile.
    fn cache_pull_request_files(
        &mut self,
        store: AccountCache,
        detail_key: PullRequestDetailCacheKey,
        cx: &mut Context<Self>,
    ) {
        let files = self.selected.detail.shared_files();
        self.spawn_in_session(
            "failed to report pull request file cache state",
            async move {
                cache_pull_request_files(
                    &store,
                    detail_key.pull_request(),
                    detail_key.head_sha(),
                    &files,
                )
                .await
            },
            |view, cache_error, cx| view.report_cache_error(cache_error, cx),
            cx,
        )
        .detach();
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
            let update_detail_key = detail_key.clone();
            let shown_files =
                this.update_in_session_or_log(cx, auth_generation, context, move |view, cx| {
                    if !view.selected_pull_request_matches(&update_detail_key) {
                        return None;
                    }
                    view.report_cache_error(cache_error, cx);
                    apply(view, result, cx).then(|| view.selected.detail.shared_files())
                });
            if let Some(files) = shown_files.flatten() {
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
            Ok((mut files, diffs)) => {
                // Viewed states load after the files, so until then the files keep the ones
                // already shown.
                self.selected.detail.copy_viewed_states_to(&mut files);
                self.keep_diff_place();
                let replaced = self.selected.detail.replace_diff_files(files, diffs);
                // Freeing a large pull request's diff takes several milliseconds.
                cx.background_spawn(async move { drop(replaced) }).detach();
                self.selected.changed_files.expanded_diff_file_paths.clear();
                self.selected
                    .changed_files
                    .collapsed_diff_file_paths
                    .clear();
                self.reset_changed_file_filters();
                self.sync_reviewed_file_paths_from_files();
                self.select_first_visible_file(cx);
                self.selected.detail.files_load.succeed();
                self.review_state.clear_line_anchored_composer();
                self.reattach_line_comment(cx);
                self.sync_diff_list_items(cx);
                self.refresh_owned_file_filters(cx);
                let row_index = self
                    .file_tree_row_index_for_file(self.active_file_index(), cx)
                    .unwrap_or(0);
                self.file_list_scroll
                    .scroll_to_item(row_index, ScrollStrategy::Top);
                self.reset_diff_list_scroll();
                self.resume_diff_place(cx);
                cx.notify();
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
