use harbor_domain::PullRequest;
use harbor_github::PullRequestPageCursor;
use harbor_sync::PullRequestInboxPageInfo;

use crate::workspace::{PullRequestInboxCacheKey, PullRequestInboxMode, status::LoadStatus};

#[derive(Default)]
pub(crate) struct PullRequestInboxState {
    pub(crate) pull_requests: Vec<PullRequest>,
    visible: bool,
    mode: PullRequestInboxMode,
    page_info: PullRequestInboxPageInfo,
    pub(crate) load: LoadStatus,
    pub(crate) more_load: LoadStatus,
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
        self.more_load.reset();
    }

    pub(crate) fn reset_load(&mut self) {
        self.load.reset();
        self.more_load.reset();
    }

    pub(crate) fn can_cache_snapshot(&self) -> bool {
        !self.load.is_loading()
            && self.load.error().is_none()
            && !self.more_load.is_loading()
            && self.more_load.error().is_none()
    }

    pub(crate) fn page_info(&self) -> &PullRequestInboxPageInfo {
        &self.page_info
    }

    pub(crate) fn set_page_info(&mut self, page_info: PullRequestInboxPageInfo) {
        self.page_info = page_info;
    }

    pub(crate) fn clear_rows(&mut self) {
        self.page_info = PullRequestInboxPageInfo::default();
        self.pull_requests.clear();
    }

    pub(crate) fn total_count(&self) -> Option<usize> {
        self.page_info.total_count
    }

    pub(crate) fn has_next_page(&self) -> bool {
        self.page_info.has_next_page()
    }

    pub(crate) fn next_page_cursor(&self) -> Option<PullRequestPageCursor> {
        self.page_info.next_cursor.clone()
    }
}
