use crate::gpui_component::ActiveTheme;
use gpui::{AppContext, Context};
use harbor_domain::{
    CheckRun, DiffFile, PullRequest, PullRequestComment, PullRequestReview, ReviewThread,
    WorkflowRun,
};
use std::sync::Arc;

use crate::{
    async_updates::SessionUpdateExt,
    diff::{ParsedDiff, parse_files},
    pull_request_detail::{
        PullRequestDetailCacheKey, PullRequestDetailView, SelectedPullRequestTaskKind,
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
        detail_key: PullRequestDetailCacheKey,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.cache_store() else {
            return;
        };

        let highlight_theme = cx.theme().highlight_theme.clone();
        let task = cx.background_spawn({
            let pull_request = detail_key.pull_request().clone();
            let head_sha = detail_key.head_sha().to_string();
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

                            let cached = match result {
                                Ok(cached) => cached,
                                Err(error) => {
                                    // The network load already running replaces the cache.
                                    tracing::warn!(
                                        %error,
                                        "failed to load cached pull request detail"
                                    );
                                    return None;
                                }
                            };
                            let number = update_detail_key.pull_request().number;
                            view.apply_stored_pull_request_detail(cached, number, cx)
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

    /// Fills the sections that have nothing loaded yet from the stored copy, which stands in
    /// until the network load replaces it: the store keeps no age, so it is never treated as
    /// current. Returns the files it installed, which still need syntax highlighting.
    fn apply_stored_pull_request_detail(
        &mut self,
        cached: CachedSelectedPullRequestDetail,
        number: u64,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Vec<DiffFile>>> {
        let unfilled = self.selected.unfilled_sections();
        let mut applied_any = false;
        let mut files_for_syntax = None;
        let mut applied_reviews = false;

        if let Some(metadata) = cached.metadata.filter(|_| unfilled.metadata) {
            self.restore_cached_pull_request_metadata(metadata, cx);
            self.selected.detail.mark_details_available();
            applied_any = true;
        }

        if let Some((files, diffs)) = cached.files.filter(|_| unfilled.files) {
            self.selected.detail.replace_diff_files(files, diffs);
            self.sync_reviewed_file_paths_from_files();
            files_for_syntax = Some(self.selected.detail.shared_files());
            applied_any = true;
        }

        // The stored runs may be older than the pull request's summary, so they do not
        // replace it.
        if let Some(check_runs) = cached.check_runs.filter(|_| unfilled.check_runs) {
            self.selected.detail.replace_check_runs(check_runs);
            applied_any = true;
        }

        if let Some(workflow_runs) = cached.workflow_runs.filter(|_| unfilled.workflow_runs) {
            self.selected.detail.replace_workflow_runs(workflow_runs);
            applied_any = true;
        }

        if let Some((reviews, comments, threads)) = cached.review_data.filter(|_| unfilled.reviews)
        {
            self.replace_reviews_and_loaded_threads(reviews, comments, threads, cx);
            applied_reviews = true;
            applied_any = true;
        }

        // Files and review threads both add diff rows, and a large pull request has hundreds
        // of thousands of them, so the list is synced once for both.
        if files_for_syntax.is_some() {
            self.sync_diff_list_with_visible_active_file(cx);
        } else if applied_reviews {
            self.sync_diff_list_items(cx);
        }
        if applied_reviews {
            self.refresh_owned_file_filters(cx);
        }

        if applied_any {
            self.set_status(format!("Showing cached PR #{number} details"), cx);
        }

        files_for_syntax
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::TestAppContext;
    use harbor_domain::{CheckStatus, ReviewThreadState};

    use super::*;
    use crate::{
        actions::PanelTab,
        test_fixtures::{check_run, patched_diff_file, pull_request, review_thread},
        test_support::{DetailReports, FakeGitHubApi, open_detail_view},
    };

    #[gpui::test]
    async fn stored_detail_only_fills_sections_that_have_nothing_loaded(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        let (view, cx) = open_detail_view(cx, api.clone());
        let reports = DetailReports::record(&view, cx);
        let loaded_check = check_run(CheckStatus::Completed, None);
        let stored_check = CheckRun {
            name: "stored".to_string(),
            ..loaded_check.clone()
        };
        let files = vec![patched_diff_file()];

        view.update(cx, |detail, cx| {
            detail.set_pull_request(Some(pull_request()));
            detail
                .selected
                .detail
                .replace_check_runs(vec![loaded_check.clone()]);

            let files_for_syntax = detail.apply_stored_pull_request_detail(
                CachedSelectedPullRequestDetail {
                    files: Some((files.clone(), parse_files(&files))),
                    check_runs: Some(vec![stored_check]),
                    ..Default::default()
                },
                7,
                cx,
            );

            assert_eq!(files_for_syntax.as_deref(), Some(&files));
            assert_eq!(detail.selected.detail.files(), files.as_slice());
            assert_eq!(detail.selected.detail.check_runs(), [loaded_check]);
        });
        cx.run_until_parked();

        assert_eq!(reports.status(), "Showing cached PR #7 details");
        assert!(api.calls().is_empty());
    }

    #[gpui::test]
    async fn stored_metadata_older_than_the_row_only_adds_what_rows_leave_out(
        cx: &mut TestAppContext,
    ) {
        let api = Arc::new(FakeGitHubApi::default());
        let (view, cx) = open_detail_view(cx, api);
        let mut stored = pull_request();
        stored.body = Some("Description".to_string());
        let mut row = pull_request();
        row.title = "Refreshed title".to_string();
        row.body = None;
        row.updated_at = Some(stored.updated_at.unwrap_or_default() + chrono::TimeDelta::hours(1));

        view.update(cx, |detail, cx| {
            detail.set_pull_request(Some(row));
            detail.apply_stored_pull_request_detail(
                CachedSelectedPullRequestDetail {
                    metadata: Some(stored),
                    ..Default::default()
                },
                7,
                cx,
            );

            let shown = detail
                .selected_pull_request()
                .expect("the pull request stays open");
            assert_eq!(shown.title, "Refreshed title");
            assert_eq!(shown.body.as_deref(), Some("Description"));
        });
    }

    #[gpui::test]
    async fn stored_checks_leave_the_pull_request_summary_alone(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        let (view, cx) = open_detail_view(cx, api);
        let mut current = pull_request();
        current.checks_summary.passed = 1;
        current.checks_summary.total = 1;
        let summary = current.checks_summary;

        view.update(cx, |detail, cx| {
            detail.set_pull_request(Some(current));
            detail.apply_stored_pull_request_detail(
                CachedSelectedPullRequestDetail {
                    check_runs: Some(vec![check_run(CheckStatus::InProgress, None)]),
                    ..Default::default()
                },
                7,
                cx,
            );

            assert_eq!(
                detail
                    .selected_pull_request()
                    .map(|pull_request| pull_request.checks_summary),
                Some(summary)
            );
        });
    }

    #[gpui::test]
    async fn stored_reviews_show_while_the_network_load_runs(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        let (view, cx) = open_detail_view(cx, api.clone());

        view.update(cx, |detail, cx| {
            detail.set_pull_request(Some(pull_request()));
            detail.active_tab = PanelTab::Diff;
            detail.selected.reviews.start_reviews_load();

            detail.apply_stored_pull_request_detail(
                CachedSelectedPullRequestDetail {
                    review_data: Some((
                        Vec::new(),
                        Vec::new(),
                        vec![review_thread(ReviewThreadState::Unresolved)],
                    )),
                    ..Default::default()
                },
                7,
                cx,
            );

            assert_eq!(detail.selected.reviews.review_threads().len(), 1);
            assert!(detail.selected.reviews.reviews_loading());
        });
    }
}
