use std::collections::BTreeMap;

use harbor_domain::PullRequest;
use harbor_github::PullRequestPageCursor;
use harbor_sync::{
    PULL_REQUEST_INBOX_PAGE_SIZE, PullRequestInboxPageInfo, append_pull_request_page,
};

use crate::workspace::{PullRequestInboxCacheKey, PullRequestInboxMode, status::LoadStatus};

#[derive(Default)]
pub(crate) struct PullRequestInboxState {
    pub(crate) pull_requests: Vec<PullRequest>,
    visible: bool,
    mode: PullRequestInboxMode,
    pub(crate) pagination: PullRequestInboxPagination,
    pub(crate) load: LoadStatus,
    pub(crate) page_load: LoadStatus,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PullRequestInboxPagination {
    info: PullRequestInboxPageInfo,
    // Pages index into the shared inbox rows. REST pages can be loaded out of order.
    pages: BTreeMap<usize, Vec<usize>>,
    page_index: usize,
}

impl PullRequestInboxPagination {
    pub(crate) fn page_info(&self) -> &PullRequestInboxPageInfo {
        &self.info
    }

    pub(crate) fn current_page(&self) -> usize {
        self.page_index + 1
    }

    pub(crate) fn last_loaded_page(&self) -> usize {
        self.pages.last_key_value().map_or(1, |(page, _)| *page)
    }

    pub(crate) fn select_page(&mut self, page: usize) -> bool {
        if self.pages.get(&page).is_none_or(Vec::is_empty) {
            return false;
        }
        self.page_index = page - 1;
        true
    }

    pub(crate) fn page_containing(&self, index: usize) -> Option<usize> {
        let current = self.current_page();
        if self
            .pages
            .get(&current)
            .is_some_and(|rows| rows.contains(&index))
        {
            return Some(current);
        }
        self.pages
            .iter()
            .find_map(|(page, rows)| rows.contains(&index).then_some(*page))
    }

    pub(crate) fn pinned_count(&self) -> usize {
        self.info
            .sections
            .map_or(0, |sections| sections.review_requested + sections.authored)
    }

    pub(crate) fn total_pages(&self, known_count: Option<usize>) -> usize {
        let last_loaded = self.last_loaded_page();
        if !self.info.has_next_page() {
            return last_loaded;
        }
        let total_pages = known_count
            .unwrap_or_default()
            .saturating_sub(self.pinned_count())
            .div_ceil(PULL_REQUEST_INBOX_PAGE_SIZE)
            .max(last_loaded + 1);
        if matches!(
            self.info.next_cursor,
            Some(PullRequestPageCursor::GraphQl(_))
        ) {
            // GitHub search exposes at most 1,000 matches through its cursors.
            return total_pages.min(1_000_usize.div_ceil(PULL_REQUEST_INBOX_PAGE_SIZE));
        }
        total_pages
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct PullRequestRowEnrichmentKey {
    inbox: PullRequestInboxCacheKey,
    node_id: String,
    head_sha: String,
}

impl PullRequestRowEnrichmentKey {
    pub(crate) fn new(inbox: PullRequestInboxCacheKey, pull_request: &PullRequest) -> Option<Self> {
        if pull_request.node_id.is_empty() {
            return None;
        }

        Some(Self {
            inbox,
            node_id: pull_request.node_id.clone(),
            head_sha: pull_request.head_sha.clone(),
        })
    }

    pub(crate) fn node_id(&self) -> &str {
        &self.node_id
    }
}

impl PullRequestInboxState {
    pub(crate) fn visible_by_default() -> Self {
        Self {
            visible: true,
            ..Self::default()
        }
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.visible
    }

    pub(crate) fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub(crate) fn toggle_visible(&mut self) {
        self.visible = !self.visible;
    }

    pub(crate) fn mode(&self) -> PullRequestInboxMode {
        self.mode
    }

    pub(crate) fn set_mode(&mut self, mode: PullRequestInboxMode) {
        self.mode = mode;
    }

    pub(crate) fn start_loading(&mut self) {
        self.load.start();
        self.page_load.reset();
    }

    pub(crate) fn reset_load(&mut self) {
        self.load.reset();
        self.page_load.reset();
    }

    pub(crate) fn can_cache_snapshot(&self) -> bool {
        !self.load.is_loading()
            && self.load.error().is_none()
            && !self.page_load.is_loading()
            && self.page_load.error().is_none()
    }

    pub(crate) fn page_info(&self) -> &PullRequestInboxPageInfo {
        self.pagination.page_info()
    }

    pub(crate) fn set_page_info(&mut self, page_info: PullRequestInboxPageInfo) {
        self.pagination = PullRequestInboxPagination {
            info: page_info,
            pages: BTreeMap::from([(1, (0..self.pull_requests.len()).collect())]),
            page_index: 0,
        };
    }

    pub(crate) fn record_page(
        &mut self,
        page: usize,
        pull_requests: Vec<PullRequest>,
        page_info: PullRequestInboxPageInfo,
    ) {
        let last_loaded = self.pagination.last_loaded_page();
        let row_indices = append_pull_request_page(&mut self.pull_requests, pull_requests);
        if !row_indices.is_empty() || page_info.has_next_page() {
            self.pagination.pages.insert(page, row_indices);
        }
        if page > last_loaded
            && (page == last_loaded + 1 || self.pagination.pages.contains_key(&page))
        {
            self.pagination.info = page_info.continuing(self.page_info());
        }
    }

    pub(crate) fn page_row_indices(&self) -> impl Iterator<Item = usize> + '_ {
        let fallback_count = if self.pagination.pages.is_empty() {
            self.pull_requests.len()
        } else {
            0
        };
        self.pagination
            .pages
            .get(&self.pagination.current_page())
            .into_iter()
            .flatten()
            .copied()
            .chain(0..fallback_count)
    }

    pub(crate) fn clear_rows(&mut self) {
        self.pagination = PullRequestInboxPagination::default();
        self.pull_requests.clear();
    }

    pub(crate) fn total_count(&self) -> Option<usize> {
        self.page_info().total_count
    }

    pub(crate) fn has_next_page(&self) -> bool {
        self.page_info().has_next_page()
    }

    pub(crate) fn next_page_cursor(&self) -> Option<PullRequestPageCursor> {
        self.page_info().next_cursor.clone()
    }
}
