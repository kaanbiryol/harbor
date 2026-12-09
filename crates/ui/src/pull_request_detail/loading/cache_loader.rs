use crate::gpui_component::ActiveTheme;
use gpui::{AppContext, Context};
use harbor_domain::{
    CheckRun, DiffFile, PullRequest, PullRequestComment, PullRequestReview, ReviewThread,
    WorkflowRun,
};
use harbor_sync::SyncTarget;

use crate::{
    async_updates::SessionUpdateExt,
    diff::{ParsedDiff, parse_files},
    pull_request_detail::{
        PullRequestDetailView, SelectedPullRequestTaskKind, loading::SelectedPullRequestLoad,
    },
};

#[derive(Clone, Debug, Default)]
struct CachedSelectedPullRequestDetail {
    metadata: Option<PullRequest>,
    files: Option<(Vec<DiffFile>, Vec<Option<ParsedDiff>>)>,
    check_runs: Option<Vec<CheckRun>>,
    workflow_runs: Option<Vec<WorkflowRun>>,
    review_data: Option<(
        Vec<PullRequestReview>,
        Vec<PullRequestComment>,
        Vec<ReviewThread>,
    )>,
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn spawn_cached_selected_pull_request_detail_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        defer_review_load_until_cache: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.cache_store() else {
            return;
        };

        let detail_key = load.detail_key();
        let highlight_theme = cx.theme().highlight_theme.clone();
        let task = cx.background_spawn({
            let pull_request = load.pull_request.clone();
            let head_sha = load.head_sha.clone();
            async move {
                let cached =
                    harbor_sync::load_cached_pull_request_detail(&store, &pull_request, &head_sha)
                        .await?;
                Ok::<_, harbor_storage::StorageError>(CachedSelectedPullRequestDetail {
                    metadata: cached.metadata,
                    files: cached.files.map(|files| {
                        let diffs = parse_files(&files);
                        (files, diffs)
                    }),
                    check_runs: cached.check_runs,
                    workflow_runs: cached.workflow_runs,
                    review_data: cached.review_data,
                })
            }
        });
        self.tasks.set_selected_pull_request_task(
            SelectedPullRequestTaskKind::Cache,
            cx.spawn(async move |this, cx| {
                let result = task.await;

                let update_detail_key = detail_key.clone();
                let files_for_syntax = this
                    .update_or_log(
                        cx,
                        "failed to update cached pull request detail state",
                        move |view, cx| {
                            if !view.selected_pull_request_matches(&update_detail_key) {
                                return None;
                            }

                            let Ok(cached) = result else {
                                if defer_review_load_until_cache {
                                    view.selected.reviews.reset_reviews_load();
                                    view.load_active_panel_data_if_needed(cx);
                                    cx.notify();
                                }
                                return None;
                            };
                            view.apply_stored_pull_request_detail(
                                cached,
                                defer_review_load_until_cache,
                                load.pull_request.number,
                                cx,
                            )
                        },
                    )
                    .flatten();

                if let Some(files) = files_for_syntax {
                    Self::highlight_diff_files_progressively(
                        &this,
                        cx,
                        detail_key,
                        None,
                        files,
                        highlight_theme,
                    )
                    .await;
                }
            }),
        );
    }

    /// Fills the sections that have nothing loaded yet from the stored copy. Returns the
    /// files it installed, which still need syntax highlighting.
    fn apply_stored_pull_request_detail(
        &mut self,
        cached: CachedSelectedPullRequestDetail,
        defer_review_load_until_cache: bool,
        number: u64,
        cx: &mut Context<Self>,
    ) -> Option<Vec<DiffFile>> {
        let unfilled = self.selected.unfilled_sections();
        let mut applied_any = false;
        let mut applied_review_data = false;
        let mut files_for_syntax = None;

        if let Some(metadata) = cached.metadata.filter(|_| unfilled.metadata) {
            self.restore_cached_pull_request_metadata(metadata, cx);
            self.selected.detail.mark_details_available();
            applied_any = true;
        }

        if let Some((files, diffs)) = cached.files.filter(|_| unfilled.files) {
            files_for_syntax = Some(files.clone());
            self.selected.detail.replace_diff_files(files, diffs);
            self.sync_reviewed_file_paths_from_files();
            self.ensure_active_file_visible(cx);
            self.sync_diff_list_items(cx);
            applied_any = true;
        }

        if let Some(check_runs) = cached.check_runs.filter(|_| unfilled.check_runs) {
            self.apply_check_runs(check_runs, cx);
            applied_any = true;
        }

        if let Some(workflow_runs) = cached.workflow_runs.filter(|_| unfilled.workflow_runs) {
            self.selected.detail.replace_workflow_runs(workflow_runs);
            applied_any = true;
        }

        if let Some((reviews, comments, threads)) = cached.review_data.filter(|_| unfilled.reviews)
        {
            self.replace_reviews_and_loaded_threads(reviews, comments, threads, cx);
            self.sync_diff_list_items(cx);
            self.selected.reviews.apply_reviews_success();
            self.mark_sync_success(SyncTarget::SelectedPullRequestReviews, cx);
            self.refresh_owned_file_filters(cx);
            applied_any = true;
            applied_review_data = true;
        }

        if defer_review_load_until_cache && !applied_review_data {
            self.selected.reviews.reset_reviews_load();
            self.load_active_panel_data_if_needed(cx);
        }

        if applied_any {
            self.set_status(format!("Showing cached PR #{number} details"), cx);
        }

        files_for_syntax
    }
}
