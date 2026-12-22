//! Paged results and list filters shared by the GitHub client, sync and the UI.

use chrono::{DateTime, Utc};

use crate::{PullRequest, RepoId, WorkflowRun, preferences::InboxSection};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PullRequestListFilter {
    Open,
    /// Open pull requests that neither request the viewer's review nor are authored by them.
    OpenOthers,
    Closed,
    NeedsReview,
    Authored,
    Drafts,
    /// The viewer's open pull requests with failing checks.
    AuthoredFailingChecks,
    /// The viewer's open pull requests that are approved with passing checks.
    AuthoredReadyToMerge,
}

impl PullRequestListFilter {
    /// REST `pulls` only filters by state, so the other filters must go through search.
    pub fn requires_search(self) -> bool {
        !matches!(self, Self::Open | Self::Closed)
    }
}

impl From<InboxSection> for PullRequestListFilter {
    fn from(section: InboxSection) -> Self {
        match section {
            InboxSection::ReviewRequests => Self::NeedsReview,
            InboxSection::Authored => Self::Authored,
            InboxSection::Others => Self::OpenOthers,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PullRequestPageCursor {
    GraphQl(String),
    RestPage(usize),
}

impl PullRequestPageCursor {
    /// GraphQL cursors page through GitHub search, which stops at 1,000 results.
    pub fn is_search(&self) -> bool {
        matches!(self, Self::GraphQl(_))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PullRequestPage {
    pub pull_requests: Vec<PullRequest>,
    pub total_count: Option<usize>,
    pub next_cursor: Option<PullRequestPageCursor>,
}

/// The All open list: the viewer's review requests and pull requests, then everything else.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OpenPullRequestSections {
    pub review_requested: PullRequestPage,
    pub authored: PullRequestPage,
    pub others: PullRequestPage,
}

/// The viewer's review requests and own open pull requests, across repositories.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ViewerPullRequests {
    pub review_requested: Vec<ViewerPullRequest>,
    pub authored: Vec<ViewerPullRequest>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewerPullRequest {
    pub pull_request: PullRequest,
    /// When the review was last requested or, for the viewer's own pull request, when it last
    /// got a commit or someone else's review.
    pub waiting_since: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowRunPage {
    pub workflow_runs: Vec<WorkflowRun>,
    pub total_count: usize,
    pub next_page: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepositoryList {
    pub repositories: Vec<RepoId>,
    pub possibly_limited: bool,
}
