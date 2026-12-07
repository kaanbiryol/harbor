use harbor_domain::{PullRequest, RepoId};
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
    pub filter_query: &'a str,
    pub page_cursor: Option<PullRequestPageCursor>,
    pub previous_pull_requests: &'a [PullRequest],
    pub force_enrichment: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PullRequestInboxPageInfo {
    pub total_count: Option<usize>,
    pub next_cursor: Option<PullRequestPageCursor>,
    /// Set for All open, whose rows lead with the viewer's own sections.
    pub sections: Option<PullRequestInboxSections>,
}

/// Row counts of the sections at the top of All open; every later row is in neither.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PullRequestInboxSections {
    pub review_requested: usize,
    pub authored: usize,
}

impl PullRequestInboxPageInfo {
    pub fn from_page(page: &PullRequestPage) -> Self {
        Self {
            total_count: page.total_count,
            next_cursor: page.next_cursor.clone(),
            sections: None,
        }
    }

    /// A later page of All open lists only the rows outside the viewer's sections, so it keeps
    /// the sections and the total of the first page.
    pub fn continuing(mut self, first_page: &Self) -> Self {
        if let Some(sections) = first_page.sections {
            self.total_count = self
                .total_count
                .map(|count| count + sections.review_requested + sections.authored);
            self.sections = Some(sections);
        }
        self
    }

    pub fn has_next_page(&self) -> bool {
        self.next_cursor.is_some()
    }
}

pub enum PullRequestInboxRefresh {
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
    if request.filter_query.is_empty() && request.mode == PullRequestInboxMode::Open {
        return refresh_open_pull_request_sections(source, request.repository, request.page_cursor)
            .await;
    }

    if !request.filter_query.is_empty() || !request.mode.uses_rest_light_refresh() {
        let page = if request.filter_query.is_empty() {
            source
                .list_repository_pull_request_page(
                    request.repository,
                    request.mode.list_filter(),
                    request.page_cursor,
                    PULL_REQUEST_INBOX_PAGE_SIZE,
                )
                .await?
        } else {
            source
                .search_repository_pull_request_page(
                    request.repository,
                    request.mode.list_filter(),
                    request.filter_query,
                    request.page_cursor,
                    PULL_REQUEST_INBOX_PAGE_SIZE,
                )
                .await?
        };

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

async fn refresh_open_pull_request_sections<S>(
    source: &S,
    repository: &RepoId,
    page_cursor: Option<PullRequestPageCursor>,
) -> std::result::Result<PullRequestInboxRefresh, GitHubError>
where
    S: PullRequestInboxSource + ?Sized,
{
    if page_cursor.is_some() {
        let page = source
            .list_repository_pull_request_page(
                repository,
                PullRequestListFilter::OpenOthers,
                page_cursor,
                PULL_REQUEST_INBOX_PAGE_SIZE,
            )
            .await?;
        return Ok(PullRequestInboxRefresh::Modified {
            page_info: PullRequestInboxPageInfo::from_page(&page),
            pull_requests: page.pull_requests,
            enrichment_error: None,
        });
    }

    let OpenPullRequestSections {
        review_requested,
        authored,
        others,
    } = source
        .list_open_pull_request_sections(repository, PULL_REQUEST_INBOX_PAGE_SIZE)
        .await?;
    let review_requested = review_requested.pull_requests;
    // A review can be requested from a team the author is in, so a row can match both searches.
    let authored: Vec<_> = authored
        .pull_requests
        .into_iter()
        .filter(|pull_request| {
            !review_requested
                .iter()
                .any(|requested| requested.node_id == pull_request.node_id)
        })
        .collect();
    let sections = PullRequestInboxSections {
        review_requested: review_requested.len(),
        authored: authored.len(),
    };
    let page_info =
        PullRequestInboxPageInfo::from_page(&others).continuing(&PullRequestInboxPageInfo {
            sections: Some(sections),
            ..PullRequestInboxPageInfo::default()
        });
    let mut pull_requests = review_requested;
    pull_requests.extend(authored);
    pull_requests.extend(others.pull_requests);

    Ok(PullRequestInboxRefresh::Modified {
        pull_requests,
        page_info,
        enrichment_error: None,
    })
}
