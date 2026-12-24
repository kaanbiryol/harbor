use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use gpui::Context;
use harbor_domain::{
    CheckRun, DiffFile, FileViewedState, PullRequest, PullRequestComment, PullRequestCommit,
    PullRequestRef, PullRequestReview, ReviewThread, WorkflowJob, WorkflowRun,
    reviews::{
        remove_review_comment_from_threads, rollback_pending_review_comment_count,
        unresolved_review_thread_count,
    },
};
use harbor_logs::LogChunk;

use super::{
    ChangedFilesUiState, PendingReviewSession, PullRequestDetailLoadedState, PullRequestDetailView,
    state::SelectedPullRequestState,
};
use crate::{comment_images::release_comment_images, diff::ParsedDiff};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct PullRequestDetailCacheKey {
    pull_request: PullRequestRef,
    head_sha: String,
}

impl PullRequestDetailCacheKey {
    pub(crate) fn new(pull_request: PullRequestRef, head_sha: String) -> Self {
        Self {
            pull_request,
            head_sha,
        }
    }

    pub(crate) fn for_pull_request(pull_request: &PullRequest) -> Self {
        Self::new(pull_request.reference(), pull_request.head_sha.clone())
    }

    pub(crate) fn pull_request(&self) -> &PullRequestRef {
        &self.pull_request
    }

    pub(crate) fn head_sha(&self) -> &str {
        &self.head_sha
    }

    fn matches(&self, pull_request: &PullRequest) -> bool {
        self.pull_request.refers_to(pull_request) && self.head_sha == pull_request.head_sha
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PullRequestDetailSnapshot {
    pub(crate) pull_request: PullRequest,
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

    pub(crate) fn set_file_viewed(
        &mut self,
        key: &PullRequestDetailCacheKey,
        path: &str,
        viewed: bool,
    ) {
        if let Some(snapshot) = self.snapshots.get_mut(key) {
            let snapshot = Arc::make_mut(snapshot);
            snapshot.changed_files_state.set_reviewed(path, viewed);
            if let Some(file) = Arc::make_mut(&mut snapshot.files)
                .iter_mut()
                .find(|file| file.path == path)
            {
                file.viewed_state = FileViewedState::from_viewed(viewed);
            }
        }
    }

    /// Makes the reviews load again when the snapshot is restored.
    pub(crate) fn mark_reviews_stale(&mut self, key: &PullRequestDetailCacheKey) {
        if let Some(snapshot) = self.snapshots.get_mut(key) {
            Arc::make_mut(snapshot).detail_loaded.reviews.reset();
        }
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

    pub(crate) fn clear_pending_review(&mut self, key: &PullRequestDetailCacheKey) {
        if let Some(snapshot) = self.snapshots.get_mut(key) {
            Arc::make_mut(snapshot).pending_review = None;
        }
    }
}

impl PullRequestDetailView {
    pub(crate) fn selected_pull_request_detail_key(&self) -> Option<PullRequestDetailCacheKey> {
        self.selected_pull_request()
            .map(PullRequestDetailCacheKey::for_pull_request)
    }

    /// Whether `pull_request` is the open one, at any head.
    pub(in crate::pull_request_detail) fn is_open_pull_request(
        &self,
        pull_request: &PullRequestRef,
    ) -> bool {
        self.selected_pull_request()
            .is_some_and(|open| open.reference() == *pull_request)
    }

    pub(in crate::pull_request_detail) fn selected_pull_request_matches(
        &self,
        key: &PullRequestDetailCacheKey,
    ) -> bool {
        self.selected_pull_request()
            .is_some_and(|pull_request| key.matches(pull_request))
    }

    /// Whether anything for the open pull request is still loading, so a snapshot now
    /// would cache half-loaded state.
    pub(crate) fn is_loading(&self) -> bool {
        self.selected.detail.is_any_loading() || self.selected.reviews.reviews_loading()
    }

    /// Caches the open pull request so showing it again restores instantly. The detail
    /// cache is the only place a snapshot lives, so half-loaded or failed detail is kept out
    /// here.
    pub(crate) fn cache_current_pull_request_detail_snapshot(&mut self) {
        let Some(key) = self.selected_pull_request_detail_key() else {
            return;
        };
        if self.is_loading()
            || self.selected.detail.has_cache_blocking_error()
            || self.showing_commit_diff()
        {
            return;
        }
        let Some(pull_request) = self.selected_pull_request().cloned() else {
            return;
        };

        let snapshot = self.selected.snapshot(pull_request);
        self.account.detail_cache.insert(key, Arc::new(snapshot));
    }

    /// A commit diff replaces the pull request's files, so it must not be cached as the
    /// pull request's detail.
    pub(crate) fn showing_commit_diff(&self) -> bool {
        self.selected.active_commit_sha.is_some()
    }

    /// Review threads anchor to the pull request's diff, so a commit diff shows none.
    pub(crate) fn diff_review_threads(&self) -> &[ReviewThread] {
        if self.showing_commit_diff() {
            &[]
        } else {
            self.selected.reviews.review_threads()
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
        self.resume_diff_place(cx);
        cx.notify();
        self.load_active_panel_data_if_needed(cx);
        true
    }

    /// Puts back the pull request's own files, which stay cached while a commit's diff
    /// replaces them on screen. Returns whether they were there.
    pub(in crate::pull_request_detail) fn restore_cached_pull_request_files(&mut self) -> bool {
        let Some((files, diffs, viewed_states)) = self
            .selected_pull_request_detail_key()
            .and_then(|key| self.account.detail_cache.get(&key))
            .filter(|snapshot| snapshot.detail_loaded.files.is_loaded())
            .map(|snapshot| {
                (
                    snapshot.files.clone(),
                    snapshot.diffs.clone(),
                    snapshot.detail_loaded.viewed_states.clone(),
                )
            })
        else {
            return false;
        };
        self.selected.detail.restore_diff_files(files, diffs);
        self.selected.detail.files_load.succeed();
        self.selected.detail.viewed_states_load = viewed_states;
        true
    }

    /// Shows the selection an inbox snapshot remembered, with its cached detail when the
    /// detail cache still has it.
    pub(crate) fn restore_inbox_detail(
        &mut self,
        selected: Option<PullRequest>,
        cx: &mut Context<Self>,
    ) {
        self.park_open_pull_request(cx);
        release_comment_images(cx);
        self.reset_selection_scoped_state(cx);
        self.set_pull_request(selected);
        self.resume_open_pull_request(cx);
        let detail = self
            .selected_pull_request_detail_key()
            .and_then(|key| self.account.detail_cache.get(&key).cloned());
        if let Some(detail) = detail {
            self.apply_detail_snapshot(&detail, cx);
        } else {
            self.clear_selected_pull_request_detail_state(cx);
            self.sync_diff_list_items(cx);
        }
        self.reset_detail_scrolls();
        self.resume_diff_place(cx);
        self.load_active_panel_data_if_needed(cx);
        cx.notify();
    }

    fn apply_detail_snapshot(
        &mut self,
        snapshot: &PullRequestDetailSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.restore_cached_pull_request_metadata(snapshot.pull_request.clone(), cx);
        self.workflow_log_panel.close();
        self.selected.restore(snapshot);
        self.sync_diff_list_items(cx);
    }
}

impl SelectedPullRequestState {
    /// `pull_request` is the one snapshot field the view owns.
    fn snapshot(&self, pull_request: PullRequest) -> PullRequestDetailSnapshot {
        PullRequestDetailSnapshot {
            pull_request,
            files: self.detail.shared_files(),
            diffs: self.detail.shared_diffs(),
            check_runs: self.detail.shared_check_runs(),
            commits: self.detail.shared_commits(),
            workflow_runs: self.detail.shared_workflow_runs(),
            workflow_jobs: self.detail.shared_workflow_jobs(),
            pull_request_reviews: self.reviews.shared_pull_request_reviews(),
            pull_request_comments: self.reviews.shared_pull_request_comments(),
            review_threads: self.reviews.shared_review_threads(),
            detail_loaded: self
                .detail
                .loaded_sections(self.reviews.reviews_load_status()),
            pending_review: self.reviews.pending_review_cloned(),
            log_chunk: self.detail.log_chunk.clone(),
            changed_files_state: self.changed_files.clone(),
            expanded_check_groups: self.checks.expanded_groups.clone(),
            active_file: self.file_index(),
            active_hunk: self.hunk_index(),
        }
    }

    fn restore(&mut self, snapshot: &PullRequestDetailSnapshot) {
        self.detail
            .restore_diff_files(snapshot.files.clone(), snapshot.diffs.clone());
        self.detail.restore_check_runs(snapshot.check_runs.clone());
        self.detail.restore_commits(snapshot.commits.clone());
        self.detail
            .restore_workflow_runs(snapshot.workflow_runs.clone());
        self.detail
            .restore_workflow_jobs(snapshot.workflow_jobs.clone());
        self.detail
            .restore_loaded_sections(snapshot.detail_loaded.clone());
        self.reviews.restore_review_snapshot(
            snapshot.pull_request_reviews.clone(),
            snapshot.pull_request_comments.clone(),
            snapshot.review_threads.clone(),
            snapshot.pending_review.clone(),
            snapshot.detail_loaded.reviews.clone(),
        );
        self.detail.log_chunk = snapshot.log_chunk.clone();
        self.changed_files = snapshot.changed_files_state.clone();
        self.checks.expanded_groups = snapshot.expanded_check_groups.clone();
        self.restore_diff_position(
            snapshot.active_file,
            snapshot.active_hunk,
            self.detail.files().len(),
        );
    }
}
