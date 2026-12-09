use harbor_domain::{
    PullRequest, RepoId,
    preferences::{InboxSection, InboxSections},
};
use harbor_github::{
    GitHubError, OpenPullRequestSections, PullRequestInboxSource, PullRequestListFilter,
    PullRequestPage, PullRequestPageCursor,
};
use harbor_storage::SqliteStore;

use crate::SyncTarget;

mod cache;
mod enrichment;
mod http_cache;
mod light_refresh;
mod loading;

pub use cache::cache_pull_request_inbox_refresh;
use light_refresh::refresh_light_pull_request_inbox;
pub use loading::{PullRequestInboxRefreshIntent, append_pull_request_page};

pub const PULL_REQUEST_INBOX_PAGE_SIZE: usize = 25;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PullRequestInboxMode {
    #[default]
    Open,
    NeedsReview,
    Authored,
    FailingChecks,
    ReadyToMerge,
    Drafts,
    Closed,
}

impl PullRequestInboxMode {
    /// In the order the views sidebar lists them.
    pub const ALL: [Self; 7] = [
        Self::Open,
        Self::NeedsReview,
        Self::Authored,
        Self::FailingChecks,
        Self::ReadyToMerge,
        Self::Drafts,
        Self::Closed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "All open",
            Self::NeedsReview => "Review requests",
            Self::Authored => "My pull requests",
            Self::FailingChecks => "Failing checks",
            Self::ReadyToMerge => "Ready to merge",
            Self::Drafts => "Drafts",
            Self::Closed => "Closed",
        }
    }

    pub fn status_label(self) -> &'static str {
        match self {
            Self::Open => "open pull requests",
            Self::NeedsReview => "pull requests requesting your review",
            Self::Authored => "your open pull requests",
            Self::FailingChecks => "pull requests with failing checks",
            Self::ReadyToMerge => "pull requests ready to merge",
            Self::Drafts => "draft pull requests",
            Self::Closed => "closed pull requests",
        }
    }

    pub fn empty_message(self) -> &'static str {
        match self {
            Self::Open => "No open pull requests",
            Self::NeedsReview => "No pull requests require your review",
            Self::Authored => "You have no open pull requests",
            Self::FailingChecks => "No pull requests have failing checks",
            Self::ReadyToMerge => "No pull requests are ready to merge",
            Self::Drafts => "No draft pull requests",
            Self::Closed => "No closed pull requests",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::NeedsReview => "needs-review",
            Self::Authored => "authored",
            Self::FailingChecks => "failing-checks",
            Self::ReadyToMerge => "ready-to-merge",
            Self::Drafts => "drafts",
            Self::Closed => "closed",
        }
    }

    pub fn list_filter(self) -> PullRequestListFilter {
        match self {
            Self::Open => PullRequestListFilter::Open,
            Self::NeedsReview => PullRequestListFilter::NeedsReview,
            Self::Authored => PullRequestListFilter::Authored,
            Self::FailingChecks => PullRequestListFilter::FailingChecks,
            Self::ReadyToMerge => PullRequestListFilter::ReadyToMerge,
            Self::Drafts => PullRequestListFilter::Drafts,
            Self::Closed => PullRequestListFilter::Closed,
        }
    }

    pub fn active_sync_target(self) -> SyncTarget {
        if self.uses_rest_light_refresh() {
            SyncTarget::ActiveInboxLight
        } else {
            SyncTarget::ActiveInbox
        }
    }

    fn uses_rest_light_refresh(self) -> bool {
        self == Self::Closed
    }
}

pub struct PullRequestInboxRefreshRequest<'a> {
    pub store: Option<&'a SqliteStore>,
    pub repository: &'a RepoId,
    pub mode: PullRequestInboxMode,
    pub sections: InboxSections,
    pub filter_query: &'a str,
    pub page_cursor: Option<PullRequestPageCursor>,
    pub previous_pull_requests: &'a [PullRequest],
    pub force_enrichment: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PullRequestInboxPageInfo {
    pub total_count: Option<usize>,
    pub next_cursor: Option<PullRequestPageCursor>,
}

impl PullRequestInboxPageInfo {
    pub fn from_page(page: &PullRequestPage) -> Self {
        Self {
            total_count: page.total_count,
            next_cursor: page.next_cursor.clone(),
        }
    }

    pub fn has_next_page(&self) -> bool {
        self.next_cursor.is_some()
    }
}

pub enum PullRequestInboxRefresh {
    Open(OpenPullRequestSections),
    Modified {
        pull_requests: Vec<PullRequest>,
        page_info: PullRequestInboxPageInfo,
        enrichment_error: Option<String>,
    },
    NotModified,
}

pub async fn refresh_pull_request_inbox<S>(
    source: &S,
    request: PullRequestInboxRefreshRequest<'_>,
) -> std::result::Result<PullRequestInboxRefresh, GitHubError>
where
    S: PullRequestInboxSource + ?Sized,
{
    let use_sections = request.mode == PullRequestInboxMode::Open;
    let single_section = request.sections.single();
    let first_page = request.page_cursor.is_none();
    let list_filter = if use_sections {
        match single_section {
            Some(section) => section.into(),
            None if !first_page => PullRequestListFilter::OpenOthers,
            None => {
                return source
                    .list_open_pull_request_sections(
                        request.repository,
                        request.sections,
                        request.filter_query,
                        PULL_REQUEST_INBOX_PAGE_SIZE,
                    )
                    .await
                    .map(PullRequestInboxRefresh::Open);
            }
        }
    } else {
        request.mode.list_filter()
    };
    if !request.filter_query.is_empty() || !request.mode.uses_rest_light_refresh() {
        let page = fetch_pull_request_inbox_page(
            source,
            request.repository,
            list_filter,
            request.filter_query,
            request.page_cursor,
        )
        .await?;

        if use_sections && first_page {
            let mut sections = OpenPullRequestSections::default();
            match single_section {
                Some(InboxSection::ReviewRequests) => sections.review_requested = page,
                Some(InboxSection::Authored) => sections.authored = page,
                Some(InboxSection::Others) => sections.others = page,
                None => return Err(GitHubError::Mapping("missing open inbox section".into())),
            }
            return Ok(PullRequestInboxRefresh::Open(sections));
        }

        return Ok(PullRequestInboxRefresh::Modified {
            page_info: PullRequestInboxPageInfo::from_page(&page),
            pull_requests: page.pull_requests,
            enrichment_error: None,
        });
    }

    refresh_light_pull_request_inbox(
        source,
        request.store,
        request.repository,
        request.mode,
        request.page_cursor,
        request.previous_pull_requests,
        request.force_enrichment,
    )
    .await
}

pub async fn fetch_pull_request_inbox_page<S: PullRequestInboxSource + ?Sized>(
    source: &S,
    repository: &RepoId,
    filter: PullRequestListFilter,
    filter_query: &str,
    cursor: Option<PullRequestPageCursor>,
) -> Result<PullRequestPage, GitHubError> {
    if filter_query.is_empty() {
        source
            .list_repository_pull_request_page(
                repository,
                filter,
                cursor,
                PULL_REQUEST_INBOX_PAGE_SIZE,
            )
            .await
    } else {
        source
            .search_repository_pull_request_page(
                repository,
                filter,
                filter_query,
                cursor,
                PULL_REQUEST_INBOX_PAGE_SIZE,
            )
            .await
    }
}

#[cfg(test)]
mod tests;
