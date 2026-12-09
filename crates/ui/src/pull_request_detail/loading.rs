mod cache_loader;
mod ci_loaders;
mod commit_loaders;
mod content_loaders;

use gpui::Context;
use harbor_domain::{MergeState, PullRequest, PullRequestRef};
use harbor_sync::SyncTarget;

use crate::{
    actions::PanelTab,
    pull_request_detail::{
        PullRequestDetailCacheKey, PullRequestDetailView, PullRequestPatch,
        SelectedPullRequestTaskKind,
        reviews::{ReviewDataLoadMode, ReviewDataLoadTarget},
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PullRequestDetailFetchPolicy {
    PreferCache,
    Refresh,
}

impl PullRequestDetailFetchPolicy {
    fn load_scope(self) -> PullRequestDetailLoadScope {
        match self {
            Self::PreferCache => PullRequestDetailLoadScope::ActivePanel,
            Self::Refresh => PullRequestDetailLoadScope::Full,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PullRequestDetailLoadScope {
    ActivePanel,
    Full,
}

#[derive(Clone, Debug)]
pub(super) struct SelectedPullRequestLoad {
    pub(super) pull_request: PullRequestRef,
    pub(super) head_sha: String,
}

impl SelectedPullRequestLoad {
    fn from_pull_request(pull_request: &PullRequest) -> Self {
        Self {
            pull_request: pull_request.reference(),
            head_sha: pull_request.head_sha.clone(),
        }
    }

    pub(super) fn detail_key(&self) -> PullRequestDetailCacheKey {
        PullRequestDetailCacheKey::new(self.pull_request.clone(), self.head_sha.clone())
    }
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn restore_cached_pull_request_metadata(
        &mut self,
        mut detail: PullRequest,
        cx: &mut Context<Self>,
    ) {
        // A cached detail can predate the inbox's stack membership.
        detail.stack = self
            .selected_pull_request()
            .and_then(|selected| selected.stack.clone());
        self.replace_selected_pull_request_preserving_row_fields(detail, cx);
    }

    pub(crate) fn replace_selected_pull_request_preserving_row_fields(
        &mut self,
        mut detail: PullRequest,
        cx: &mut Context<Self>,
    ) {
        let Some(selected) = self.selected_pull_request() else {
            return;
        };
        let description_changed = detail.body != selected.body;
        let detail_key = PullRequestDetailCacheKey::for_pull_request(selected);

        if detail.head_sha == selected.head_sha {
            if detail.review_decision.is_none() {
                detail.review_decision = selected.review_decision;
            }
            if detail.merge_state.is_none() || detail.merge_state == Some(MergeState::Unknown) {
                detail.merge_state = selected.merge_state;
            }
            detail.checks_summary = selected.checks_summary;
            detail.merge_capabilities = selected.merge_capabilities;
            detail.unresolved_threads = selected.unresolved_threads;
        }
        if detail.created_at.is_none() {
            detail.created_at = selected.created_at;
        }

        self.update_selected_pull_request(PullRequestPatch::Replace(Box::new(detail.clone())), cx);
        if description_changed {
            self.overview_state.invalidate_description(&detail_key);
        }
    }

    pub(super) fn apply_pull_request_metadata(
        &mut self,
        detail: PullRequest,
        cx: &mut Context<Self>,
    ) {
        let head_changed = self
            .selected_pull_request()
            .is_some_and(|selected| selected.head_sha != detail.head_sha);
        let reload_checks = !self.selected.detail.checks_load.should_load();
        let reload_commits = self.selected.detail.commits_load.is_loading()
            || self.selected.detail.commits_load.is_finished();
        let reload_workflows = !self.selected.detail.workflows_load.should_load();
        let reload_reviews =
            self.selected.reviews.reviews_loading() || self.selected.reviews.reviews_finished();
        let load = SelectedPullRequestLoad::from_pull_request(&detail);
        self.replace_selected_pull_request_preserving_row_fields(detail, cx);

        if head_changed {
            self.reset_selected_pull_request_detail_state(load.pull_request.number, cx);
        }
        self.selected.detail.apply_details_success();
        self.load_selected_pull_request_stack(cx);
        self.mark_sync_success(harbor_sync::SyncTarget::SelectedPullRequestMetadata, cx);

        if head_changed {
            self.load_active_panel_data_if_needed(cx);
            if reload_checks {
                self.spawn_pull_request_checks_loader(load.clone(), cx);
            }
            if reload_commits {
                self.spawn_pull_request_commits_loader(load.clone(), cx);
            }
            if reload_workflows {
                self.spawn_pull_request_workflows_loader(load.clone(), cx);
            }
            if reload_reviews && self.selected.reviews.should_load_reviews() {
                self.spawn_selected_review_data_loader(load, ReviewDataLoadMode::Initial, cx);
            }
        }
    }

    pub(crate) fn load_selected_pull_request(&mut self, cx: &mut Context<Self>) {
        self.load_selected_pull_request_with_policy(PullRequestDetailFetchPolicy::PreferCache, cx);
    }

    pub(crate) fn refresh_selected_pull_request(&mut self, cx: &mut Context<Self>) {
        self.load_selected_pull_request_with_policy(PullRequestDetailFetchPolicy::Refresh, cx);
    }

    pub(crate) fn refresh_selected_pull_request_metadata_only(&mut self, cx: &mut Context<Self>) {
        let Some(load) = self
            .selected_pull_request()
            .map(SelectedPullRequestLoad::from_pull_request)
        else {
            return;
        };

        self.selected.detail.details_load.reset();
        self.spawn_pull_request_metadata_loader(load, cx);
    }

    fn load_selected_pull_request_with_policy(
        &mut self,
        fetch_policy: PullRequestDetailFetchPolicy,
        cx: &mut Context<Self>,
    ) {
        let Some(load) = self
            .selected_pull_request()
            .map(SelectedPullRequestLoad::from_pull_request)
        else {
            return;
        };

        if fetch_policy == PullRequestDetailFetchPolicy::PreferCache
            && self.restore_selected_pull_request_detail_snapshot(cx)
        {
            return;
        }

        self.reset_selected_pull_request_detail_state(load.pull_request.number, cx);
        let defer_review_load_until_cache = should_defer_review_load_until_cache(
            fetch_policy,
            self.cache_store().is_some(),
            self.active_tab,
        );
        if defer_review_load_until_cache {
            self.selected.reviews.start_reviews_load();
        }
        if fetch_policy == PullRequestDetailFetchPolicy::PreferCache {
            self.spawn_cached_selected_pull_request_detail_loader(
                load.clone(),
                defer_review_load_until_cache,
                cx,
            );
        }

        self.spawn_pull_request_metadata_loader(load.clone(), cx);
        self.spawn_pull_request_files_loader(load.clone(), cx);

        match fetch_policy.load_scope() {
            PullRequestDetailLoadScope::ActivePanel => self.load_active_panel_data_if_needed(cx),
            PullRequestDetailLoadScope::Full => {
                self.spawn_pull_request_checks_loader(load.clone(), cx);
                self.spawn_pull_request_commits_loader(load.clone(), cx);
                self.spawn_pull_request_workflows_loader(load.clone(), cx);
                self.spawn_selected_review_data_loader(load, ReviewDataLoadMode::Initial, cx);
            }
        }
    }

    pub(in crate::pull_request_detail) fn load_active_panel_data_if_needed(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.active_tab == PanelTab::Actions {
            self.load_repository_actions_if_needed(cx);
        }

        let Some(load) = self
            .selected_pull_request()
            .map(SelectedPullRequestLoad::from_pull_request)
        else {
            return;
        };

        if self.selected.detail.details_load.should_load() {
            self.spawn_pull_request_metadata_loader(load.clone(), cx);
        }
        if self.selected.detail.files_load.should_load() {
            self.spawn_pull_request_files_loader(load.clone(), cx);
        }

        match self.active_tab {
            PanelTab::Overview | PanelTab::Diff => {
                if self.selected.reviews.should_load_reviews() {
                    self.spawn_selected_review_data_loader(
                        load.clone(),
                        ReviewDataLoadMode::Initial,
                        cx,
                    );
                }
                if self.active_tab == PanelTab::Overview
                    && self.selected.detail.commits_load.should_load()
                {
                    self.spawn_pull_request_commits_loader(load, cx);
                }
            }
            PanelTab::Checks => {
                if self.selected.detail.checks_load.should_load() {
                    self.spawn_pull_request_checks_loader(load, cx);
                }
            }
            PanelTab::Commits => {
                if self.selected.detail.commits_load.should_load() {
                    self.spawn_pull_request_commits_loader(load, cx);
                }
            }
            PanelTab::Actions => {
                if self.selected.detail.workflows_load.should_load() {
                    self.spawn_pull_request_workflows_loader(load, cx);
                }
            }
            PanelTab::Logs => {
                if self.selected.detail.workflows_load.should_load() {
                    self.spawn_pull_request_workflows_loader(load, cx);
                } else {
                    self.load_workflow_log_navigation(cx);
                }
            }
        }
    }

    fn reset_selected_pull_request_detail_state(&mut self, number: u64, cx: &mut Context<Self>) {
        self.clear_selected_pull_request_detail_state(cx);
        self.sync_diff_list_items(cx);
        self.set_status(
            format!("Loading PR #{number} details and changed files"),
            cx,
        );
    }

    fn spawn_selected_review_data_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        mode: ReviewDataLoadMode,
        cx: &mut Context<Self>,
    ) {
        let review_data_generation = self.review_state.next_review_data_generation();
        self.spawn_review_data_loader(
            ReviewDataLoadTarget::new(load.pull_request, load.head_sha, review_data_generation),
            mode,
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn spawn_selected_pull_request_load<T: Send + 'static>(
        &mut self,
        kind: SelectedPullRequestTaskKind,
        detail_key: PullRequestDetailCacheKey,
        update_error_context: &'static str,
        load: impl Future<Output = T> + Send + 'static,
        apply: impl FnOnce(&mut PullRequestDetailView, T, &mut Context<PullRequestDetailView>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = self.spawn_in_session(
            update_error_context,
            load,
            move |view, result, cx| {
                if !view.selected_pull_request_matches(&detail_key) {
                    return;
                }
                apply(view, result, cx);
                view.cache_current_pull_request_detail_snapshot(cx);
            },
            cx,
        );
        self.tasks.set_selected_pull_request_task(kind, task);
    }

    pub(crate) fn is_sync_busy(&self) -> bool {
        self.selected.detail.details_load.is_loading()
            || self.selected.detail.files_load.is_loading()
            || self.selected.detail.checks_load.is_loading()
            || self.selected.detail.workflows_load.is_loading()
            || self.selected.reviews.reviews_loading()
    }

    pub(crate) fn run_scheduled_panel_sync(&mut self, target: SyncTarget, cx: &mut Context<Self>) {
        match target {
            SyncTarget::SelectedPullRequestReviews => {
                self.selected.reviews.mark_reviews_stale();
            }
            SyncTarget::SelectedPullRequestChecks => {
                self.selected.detail.checks_load.reset();
            }
            SyncTarget::SelectedPullRequestWorkflows => {
                self.selected.detail.workflows_load.reset();
            }
            SyncTarget::ActiveInbox
            | SyncTarget::ActiveInboxLight
            | SyncTarget::SelectedPullRequestMetadata
            | SyncTarget::InvolvedPullRequests => {}
        }
        self.load_active_panel_data_if_needed(cx);
    }
}

fn should_defer_review_load_until_cache(
    fetch_policy: PullRequestDetailFetchPolicy,
    has_store: bool,
    active_tab: PanelTab,
) -> bool {
    fetch_policy == PullRequestDetailFetchPolicy::PreferCache
        && has_store
        && matches!(active_tab, PanelTab::Overview | PanelTab::Diff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defers_review_loading_until_cache_for_cache_backed_review_tabs() {
        assert!(should_defer_review_load_until_cache(
            PullRequestDetailFetchPolicy::PreferCache,
            true,
            PanelTab::Diff
        ));
        assert!(should_defer_review_load_until_cache(
            PullRequestDetailFetchPolicy::PreferCache,
            true,
            PanelTab::Overview
        ));
    }

    #[test]
    fn does_not_defer_review_loading_without_cache_or_for_non_review_tabs() {
        assert!(!should_defer_review_load_until_cache(
            PullRequestDetailFetchPolicy::Refresh,
            true,
            PanelTab::Diff
        ));
        assert!(!should_defer_review_load_until_cache(
            PullRequestDetailFetchPolicy::PreferCache,
            false,
            PanelTab::Diff
        ));

        for tab in [
            PanelTab::Commits,
            PanelTab::Checks,
            PanelTab::Actions,
            PanelTab::Logs,
        ] {
            assert!(!should_defer_review_load_until_cache(
                PullRequestDetailFetchPolicy::PreferCache,
                true,
                tab
            ));
        }
    }
}
