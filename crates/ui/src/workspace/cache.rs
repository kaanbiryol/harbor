use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use gpui::{Context, ScrollStrategy};
use harbor_domain::{PullRequest, RepoId};

use super::inbox::{
    PullRequestInboxPagination, PullRequestRowEnrichmentKey, inbox_mode_status_label,
};
use crate::{
    pull_request_detail::PullRequestDetailSnapshot,
    workspace::{AppView, PullRequestInboxMode},
};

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
    pub(in crate::workspace) fn current_pull_request_inbox_key(
        &self,
    ) -> Option<PullRequestInboxCacheKey> {
        self.repository_state
            .configured_repo_cloned()
            .map(|repository| {
                let mut key =
                    PullRequestInboxCacheKey::new(repository, self.pull_request_inbox.mode());
                key.filter_query = self.inbox_ui.filters.github_search_query();
                key
            })
    }

    pub(in crate::workspace) fn cache_current_pull_request_inbox_snapshot(
        &mut self,
        cx: &mut Context<Self>,
    ) {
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
            selected: self.selected_pull_request(cx).cloned(),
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

    pub(in crate::workspace) fn restore_pull_request_inbox_snapshot(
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
        let selected = selected.or_else(|| self.pull_request_inbox.pull_requests.first().cloned());
        self.mark_selected_pull_request(selected.as_ref(), cx);
        self.update_detail(cx, |view, cx| {
            view.restore_inbox_detail(selected, detail, cx)
        });

        self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);
        self.set_status(
            format!(
                "Showing cached {} from {}",
                inbox_mode_status_label(key.mode),
                key.repository.full_name()
            ),
            cx,
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_cache_evicts_the_oldest_snapshot() {
        let mut inbox_cache = PullRequestInboxCache::default();

        for index in 1..=9 {
            inbox_cache.insert_snapshot(
                PullRequestInboxCacheKey::new(
                    RepoId::new("acme", format!("app-{index}")),
                    PullRequestInboxMode::Open,
                ),
                PullRequestInboxSnapshot {
                    pull_requests: Vec::new(),
                    pagination: PullRequestInboxPagination::default(),
                    detail: None,
                    selected: None,
                },
            );
        }

        assert!(
            inbox_cache
                .snapshot(&PullRequestInboxCacheKey::new(
                    RepoId::new("acme", "app-1"),
                    PullRequestInboxMode::Open,
                ))
                .is_none()
        );
        assert!(
            inbox_cache
                .snapshot(&PullRequestInboxCacheKey::new(
                    RepoId::new("acme", "app-9"),
                    PullRequestInboxMode::Open,
                ))
                .is_some()
        );
    }
}
