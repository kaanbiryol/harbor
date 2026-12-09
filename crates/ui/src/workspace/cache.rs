use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use gpui::{Context, ScrollStrategy};
use harbor_domain::{
    CheckRun, DiffFile, PullRequest, PullRequestComment, PullRequestCommit, PullRequestReview,
    RepoId, ReviewThread, WorkflowJob, WorkflowRun,
};
use harbor_logs::LogChunk;

use super::{
    changed_files::ChangedFilesUiState,
    inbox::{PullRequestInboxPagination, PullRequestRowEnrichmentKey},
    state::PullRequestDetailLoadedState,
};
use crate::{
    actions::PanelTab,
    diff::ParsedDiff,
    workspace::{
        AppView, PendingReviewSession, PullRequestDetailEvent, PullRequestDetailView,
        PullRequestInboxMode,
        reviews::{
            remove_review_comment_from_threads, rollback_pending_review_comment_count,
            unresolved_review_thread_count,
        },
    },
};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct PullRequestInboxCacheKey {
    pub(crate) filter_query: String,
    repository: RepoId,
    mode: PullRequestInboxMode,
}

impl PullRequestInboxCacheKey {
    pub(crate) fn new(repository: RepoId, mode: PullRequestInboxMode) -> Self {
        Self {
            repository,
            mode,
            filter_query: String::new(),
        }
    }

    pub(crate) fn repository(&self) -> &RepoId {
        &self.repository
    }

    pub(crate) fn mode(&self) -> PullRequestInboxMode {
        self.mode
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct PullRequestDetailCacheKey {
    repository: RepoId,
    number: u64,
    head_sha: String,
}

impl PullRequestDetailCacheKey {
    pub(crate) fn new(repository: RepoId, number: u64, head_sha: String) -> Self {
        Self {
            repository,
            number,
            head_sha,
        }
    }

    pub(crate) fn for_pull_request(pull_request: &PullRequest) -> Self {
        Self::new(
            pull_request.repo.clone(),
            pull_request.number,
            pull_request.head_sha.clone(),
        )
    }

    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    fn matches(&self, pull_request: &PullRequest) -> bool {
        self.number == pull_request.number
            && self.repository == pull_request.repo
            && self.head_sha == pull_request.head_sha
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PullRequestDetailSnapshot {
    pub(super) pull_request: PullRequest,
    files: Arc<Vec<DiffFile>>,
    diffs: Arc<Vec<Option<ParsedDiff>>>,
    check_runs: Arc<Vec<CheckRun>>,
    commits: Arc<Vec<PullRequestCommit>>,
    workflow_runs: Arc<Vec<WorkflowRun>>,
    workflow_jobs: Arc<Vec<WorkflowJob>>,
    pull_request_reviews: Arc<Vec<PullRequestReview>>,
    pull_request_comments: Arc<Vec<PullRequestComment>>,
    pub(super) review_threads: Arc<Vec<ReviewThread>>,
    detail_loaded: PullRequestDetailLoadedState,
    pub(super) pending_review: Option<PendingReviewSession>,
    log_chunk: Option<Arc<LogChunk>>,
    changed_files_state: ChangedFilesUiState,
    expanded_check_groups: HashSet<String>,
    active_file: usize,
    active_hunk: usize,
    active_tab: PanelTab,
}

const MAX_PULL_REQUEST_DETAIL_SNAPSHOTS: usize = 8;

/// Most recently used detail snapshots, kept across pull request selections so
/// switching back restores instantly.
#[derive(Default)]
pub(crate) struct PullRequestDetailCache {
    snapshots: HashMap<PullRequestDetailCacheKey, Arc<PullRequestDetailSnapshot>>,
    order: VecDeque<PullRequestDetailCacheKey>,
}

impl PullRequestDetailCache {
    pub(crate) fn insert(
        &mut self,
        key: PullRequestDetailCacheKey,
        snapshot: Arc<PullRequestDetailSnapshot>,
    ) {
        self.order.retain(|existing| existing != &key);
        self.order.push_back(key.clone());
        self.snapshots.insert(key, snapshot);

        while self.order.len() > MAX_PULL_REQUEST_DETAIL_SNAPSHOTS {
            if let Some(expired) = self.order.pop_front() {
                self.snapshots.remove(&expired);
            }
        }
    }

    pub(crate) fn get(
        &self,
        key: &PullRequestDetailCacheKey,
    ) -> Option<&Arc<PullRequestDetailSnapshot>> {
        self.snapshots.get(key)
    }

    pub(crate) fn remove_optimistic_comment(
        &mut self,
        key: &PullRequestDetailCacheKey,
        comment_id: &str,
    ) {
        if let Some(snapshot) = self.snapshots.get_mut(key) {
            let snapshot = Arc::make_mut(snapshot);
            remove_review_comment_from_threads(
                Arc::make_mut(&mut snapshot.review_threads),
                comment_id,
            );
            snapshot.pull_request.unresolved_threads =
                unresolved_review_thread_count(&snapshot.review_threads);
        }
    }

    pub(crate) fn rollback_pending_review_comment_count(
        &mut self,
        key: &PullRequestDetailCacheKey,
        previous_pending_review: Option<&PendingReviewSession>,
    ) {
        if let Some(snapshot) = self.snapshots.get_mut(key) {
            let snapshot = Arc::make_mut(snapshot);
            rollback_pending_review_comment_count(
                &mut snapshot.pending_review,
                previous_pending_review,
            );
        }
    }

    pub(crate) fn set_pending_review(
        &mut self,
        key: &PullRequestDetailCacheKey,
        pending_review: PendingReviewSession,
    ) {
        if let Some(snapshot) = self.snapshots.get_mut(key) {
            Arc::make_mut(snapshot).pending_review = Some(pending_review);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PullRequestInboxSnapshot {
    pub(crate) pull_requests: Vec<PullRequest>,
    pub(crate) pagination: PullRequestInboxPagination,
    detail: Option<Arc<PullRequestDetailSnapshot>>,
    selected: Option<PullRequest>,
}

const MAX_PULL_REQUEST_INBOX_SNAPSHOTS: usize = 8;

/// Most recently used inbox snapshots and counts, kept across repository and mode switches.
#[derive(Default)]
pub(crate) struct PullRequestInboxCache {
    cache: HashMap<PullRequestInboxCacheKey, PullRequestInboxSnapshot>,
    cache_order: VecDeque<PullRequestInboxCacheKey>,
    counts: HashMap<PullRequestInboxCacheKey, usize>,
    row_enrichment_attempts: HashSet<PullRequestRowEnrichmentKey>,
}

impl PullRequestInboxCache {
    pub(crate) fn mark_row_enrichment_attempted(
        &mut self,
        key: PullRequestRowEnrichmentKey,
    ) -> bool {
        self.row_enrichment_attempts.insert(key)
    }

    pub(crate) fn clear_row_enrichment_attempts(&mut self) {
        self.row_enrichment_attempts.clear();
    }

    pub(crate) fn mark_rows_enriched(
        &mut self,
        inbox: &PullRequestInboxCacheKey,
        pull_requests: &[PullRequest],
    ) {
        self.row_enrichment_attempts
            .extend(pull_requests.iter().filter_map(|pull_request| {
                PullRequestRowEnrichmentKey::new(inbox.clone(), pull_request)
            }));
    }

    pub(crate) fn insert_snapshot(
        &mut self,
        key: PullRequestInboxCacheKey,
        snapshot: PullRequestInboxSnapshot,
    ) {
        if let Some(count) = snapshot.count() {
            self.counts.insert(key.clone(), count);
        }
        self.cache_order.retain(|existing| existing != &key);
        self.cache_order.push_back(key.clone());
        self.cache.insert(key, snapshot);

        while self.cache_order.len() > MAX_PULL_REQUEST_INBOX_SNAPSHOTS {
            if let Some(expired) = self.cache_order.pop_front() {
                self.cache.remove(&expired);
            }
        }
    }

    pub(crate) fn insert_count(&mut self, key: PullRequestInboxCacheKey, count: usize) {
        self.counts.insert(key, count);
    }

    pub(crate) fn stored_count(&self, key: &PullRequestInboxCacheKey) -> Option<usize> {
        self.counts.get(key).copied()
    }

    pub(crate) fn snapshot(
        &self,
        key: &PullRequestInboxCacheKey,
    ) -> Option<&PullRequestInboxSnapshot> {
        self.cache.get(key)
    }

    pub(crate) fn snapshot_count(&self, key: &PullRequestInboxCacheKey) -> Option<usize> {
        self.counts.get(key).copied().or_else(|| {
            self.cache
                .get(key)
                .and_then(PullRequestInboxSnapshot::count)
        })
    }
}

impl PullRequestInboxSnapshot {
    pub(crate) fn count(&self) -> Option<usize> {
        let page_info = self.pagination.page_info();
        page_info
            .total_count
            .or_else(|| (!page_info.has_next_page()).then_some(self.pull_requests.len()))
    }
}

impl AppView {
    pub(crate) fn current_pull_request_inbox_key(&self) -> Option<PullRequestInboxCacheKey> {
        self.repository_state
            .configured_repo_cloned()
            .map(|repository| {
                let mut key =
                    PullRequestInboxCacheKey::new(repository, self.pull_request_inbox.mode());
                key.filter_query = self.inbox_ui.filters.github_search_query();
                key
            })
    }

    pub(crate) fn cache_current_pull_request_inbox_snapshot(&mut self, cx: &mut Context<Self>) {
        let detail = self
            .detail
            .read(cx)
            .current_pull_request_detail_snapshot()
            .map(Arc::new);
        self.cache_current_pull_request_inbox_snapshot_with_detail(detail, cx);
    }

    pub(super) fn cache_current_pull_request_inbox_snapshot_with_detail(
        &mut self,
        detail: Option<Arc<PullRequestDetailSnapshot>>,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_pull_request_inbox_key() else {
            return;
        };
        if !self.pull_request_inbox.can_cache_snapshot() || self.detail.read(cx).is_loading() {
            return;
        }

        let snapshot = PullRequestInboxSnapshot {
            pull_requests: self.pull_request_inbox.pull_requests.clone(),
            pagination: self.pull_request_inbox.pagination.clone(),
            detail,
            selected: self.selected_pull_request().cloned(),
        };
        self.account.inbox_cache.insert_snapshot(key, snapshot);
    }

    /// Mirrors a detail snapshot the detail view just cached into the inbox snapshot, unless
    /// the selection moved on while it was loading.
    pub(super) fn on_detail_snapshot_cached(
        &mut self,
        snapshot: Arc<PullRequestDetailSnapshot>,
        cx: &mut Context<Self>,
    ) {
        if self.is_selected_pull_request(&snapshot.pull_request) {
            self.cache_current_pull_request_inbox_snapshot_with_detail(Some(snapshot), cx);
        }
    }

    pub(crate) fn restore_pull_request_inbox_snapshot(
        &mut self,
        key: PullRequestInboxCacheKey,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(snapshot) = self.account.inbox_cache.snapshot(&key).cloned() else {
            return false;
        };

        let PullRequestInboxSnapshot {
            pull_requests,
            pagination,
            detail,
            selected,
        } = snapshot;

        self.repository_state
            .select_repository(key.repository.clone());
        self.pull_request_inbox.set_mode(key.mode);
        self.pull_request_inbox.pagination = pagination;
        self.tasks.cancel_pull_request_list_task();
        self.pull_request_inbox.reset_load();
        self.pull_request_inbox.pending_open_refresh = None;
        self.sync_runtime.clear_selected_pull_request();

        self.pull_request_inbox.pull_requests = pull_requests;
        let visibility = self.pull_request_inbox_layout().sections;
        self.pull_request_inbox.show_open_sections(visibility);
        self.selected_pull_request =
            selected.or_else(|| self.pull_request_inbox.pull_requests.first().cloned());
        let selected = self.selected_pull_request.clone();
        self.update_detail(cx, |view, cx| {
            view.restore_inbox_detail(selected, detail, cx)
        });

        self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);
        self.set_status(
            format!(
                "Showing cached {} from {}",
                key.mode.status_label(),
                key.repository.full_name()
            ),
            cx,
        );
        true
    }
}

impl PullRequestDetailView {
    pub(crate) fn selected_pull_request_detail_key(&self) -> Option<PullRequestDetailCacheKey> {
        self.selected_pull_request()
            .map(PullRequestDetailCacheKey::for_pull_request)
    }

    pub(crate) fn selected_pull_request_matches(&self, key: &PullRequestDetailCacheKey) -> bool {
        self.selected_pull_request()
            .is_some_and(|pull_request| key.matches(pull_request))
    }

    /// Whether anything for the open pull request is still loading, so a snapshot now
    /// would cache half-loaded state.
    pub(crate) fn is_loading(&self) -> bool {
        self.selected.detail.is_any_loading() || self.review_state.reviews_loading()
    }

    /// Caches the open pull request and tells the workspace, which keeps the snapshot with
    /// its inbox snapshot too.
    pub(crate) fn cache_current_pull_request_detail_snapshot(&mut self, cx: &mut Context<Self>) {
        if let Some(snapshot) = self.store_current_pull_request_detail_snapshot() {
            cx.emit(PullRequestDetailEvent::DetailCached(snapshot));
        }
    }

    pub(crate) fn store_current_pull_request_detail_snapshot(
        &mut self,
    ) -> Option<Arc<PullRequestDetailSnapshot>> {
        let key = self.selected_pull_request_detail_key()?;
        if self.is_loading() || self.selected.detail.has_cache_blocking_error() {
            return None;
        }

        let snapshot = Arc::new(self.current_pull_request_detail_snapshot()?);
        self.account.detail_cache.insert(key, snapshot.clone());
        Some(snapshot)
    }

    pub(crate) fn current_pull_request_detail_snapshot(&self) -> Option<PullRequestDetailSnapshot> {
        if self.showing_commit_diff() {
            return None;
        }
        let pull_request = self.selected_pull_request().cloned()?;

        Some(self.pull_request_detail_snapshot(pull_request))
    }

    /// A commit diff replaces the pull request's files, so it must not be cached as the
    /// pull request's detail.
    fn showing_commit_diff(&self) -> bool {
        self.selected.active_commit_sha.is_some()
    }

    fn pull_request_detail_snapshot(&self, pull_request: PullRequest) -> PullRequestDetailSnapshot {
        PullRequestDetailSnapshot {
            pull_request,
            files: self.selected.detail.shared_files(),
            diffs: self.selected.detail.shared_diffs(),
            check_runs: self.selected.detail.shared_check_runs(),
            commits: self.selected.detail.shared_commits(),
            workflow_runs: self.selected.detail.shared_workflow_runs(),
            workflow_jobs: self.selected.detail.shared_workflow_jobs(),
            pull_request_reviews: self.review_state.shared_pull_request_reviews(),
            pull_request_comments: self.review_state.shared_pull_request_comments(),
            review_threads: self.review_state.shared_review_threads(),
            detail_loaded: self
                .selected
                .detail
                .loaded_sections(self.review_state.reviews_finished()),
            pending_review: self.review_state.pending_review_cloned(),
            log_chunk: self.selected.detail.log_chunk.clone(),
            changed_files_state: self.selected.changed_files.clone(),
            expanded_check_groups: self.selected.checks.expanded_groups.clone(),
            active_file: self.active_file_index(),
            active_hunk: self.active_hunk_index(),
            active_tab: self.active_tab,
        }
    }

    pub(crate) fn restore_selected_pull_request_detail_snapshot(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(key) = self.selected_pull_request_detail_key() else {
            return false;
        };
        let Some(snapshot) = self.account.detail_cache.get(&key).cloned() else {
            return false;
        };

        self.reset_selection_scoped_state(cx);
        self.apply_detail_snapshot(&snapshot, cx);

        self.reset_detail_scrolls();
        self.set_status(format!("Showing cached PR #{} details", key.number), cx);
        self.load_active_panel_data_if_needed(cx);
        true
    }

    /// Shows what an inbox snapshot remembered for `selected`, or nothing when it kept no
    /// detail.
    fn restore_inbox_detail(
        &mut self,
        selected: Option<PullRequest>,
        detail: Option<Arc<PullRequestDetailSnapshot>>,
        cx: &mut Context<Self>,
    ) {
        self.reset_selection_scoped_state(cx);
        self.selection_state.set_pull_request(selected);
        if let Some(detail) = detail {
            self.apply_detail_snapshot(&detail, cx);
        } else {
            self.clear_selected_pull_request_detail_state(cx);
            self.active_tab = PanelTab::Overview;
            self.sync_diff_list_items(cx);
        }
        self.reset_detail_scrolls();
        self.load_active_panel_data_if_needed(cx);
        cx.notify();
    }

    fn apply_detail_snapshot(
        &mut self,
        snapshot: &PullRequestDetailSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.restore_cached_pull_request_metadata(snapshot.pull_request.clone(), cx);
        self.selected
            .detail
            .restore_diff_files(snapshot.files.clone(), snapshot.diffs.clone());
        self.selected
            .detail
            .restore_check_runs(snapshot.check_runs.clone());
        self.selected
            .detail
            .restore_commits(snapshot.commits.clone());
        self.selected
            .detail
            .restore_workflow_runs(snapshot.workflow_runs.clone());
        self.selected
            .detail
            .restore_workflow_jobs(snapshot.workflow_jobs.clone());
        self.selected
            .detail
            .restore_loaded_sections(snapshot.detail_loaded);
        self.review_state.restore_review_snapshot(
            snapshot.pull_request_reviews.clone(),
            snapshot.pull_request_comments.clone(),
            snapshot.review_threads.clone(),
            snapshot.pending_review.clone(),
            snapshot.detail_loaded.reviews,
        );
        self.workflow_log_panel.close();
        self.selected.detail.log_chunk = snapshot.log_chunk.clone();
        self.selected.changed_files = snapshot.changed_files_state.clone();
        self.selected.checks.expanded_groups = snapshot.expanded_check_groups.clone();
        self.selection_state.restore_diff_position(
            snapshot.active_file,
            snapshot.active_hunk,
            self.selected.detail.files().len(),
        );
        self.active_tab = snapshot.active_tab;
        self.sync_diff_list_items(cx);
    }
}
