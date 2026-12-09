mod api;
mod client;
mod dto;
mod session;
mod transport;

use client::GitHubClient;
pub use harbor_domain::pages::{
    OpenPullRequestSections, PullRequestListFilter, PullRequestPage, PullRequestPageCursor,
    RepositoryList, WorkflowRunPage,
};
pub use session::GitHubSession;
use transport::{GhCliTransport, GitHubTransport, GitHubTransportSource, OctocrabTransport};
pub use transport::{GitHubDeviceFlow, start_oauth_device_flow};

/// Checks that the GitHub CLI is installed and signed in.
pub async fn gh_cli_preflight() -> Result<()> {
    GhCliTransport::default().preflight().await
}

pub type Result<T> = std::result::Result<T, GitHubError>;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GitHubRateLimitStatus {
    pub retry_after_seconds: Option<u64>,
    pub reset_epoch_seconds: Option<u64>,
    pub resource: Option<String>,
    pub remaining: Option<u64>,
    pub limit: Option<u64>,
    pub used: Option<u64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GitHubRateLimit {
    pub message: String,
    pub status: GitHubRateLimitStatus,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HttpCacheValidator {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl HttpCacheValidator {
    pub fn is_empty(&self) -> bool {
        self.etag.is_none() && self.last_modified.is_none()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConditionalFetch<T> {
    Modified {
        value: T,
        validator: Option<HttpCacheValidator>,
    },
    NotModified {
        validator: Option<HttpCacheValidator>,
    },
}

impl<T> ConditionalFetch<T> {
    pub fn try_map<U>(self, map: impl FnOnce(T) -> Result<U>) -> Result<ConditionalFetch<U>> {
        match self {
            Self::Modified { value, validator } => Ok(ConditionalFetch::Modified {
                value: map(value)?,
                validator,
            }),
            Self::NotModified { validator } => Ok(ConditionalFetch::NotModified { validator }),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GitHubApiFamily {
    Rest,
    GraphQl,
}

impl GitHubApiFamily {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::GraphQl => "graphql",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GitHubRequestAttribution {
    operation_name: String,
    family: GitHubApiFamily,
    resource: Option<String>,
    graphql_cost: Option<u64>,
    remaining: Option<u64>,
    limit: Option<u64>,
    used: Option<u64>,
    spent: Option<u64>,
    duration_ms: u64,
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum GitHubError {
    #[error("github authentication changed while the request was running")]
    SessionChanged,
    #[error("github authentication is required")]
    Unauthenticated,
    #[error("github cli is not installed or not available on PATH")]
    MissingCli,
    #[error("github cli is not authenticated")]
    UnauthenticatedCli,
    #[error("could not reach GitHub")]
    ConnectionUnavailable,
    #[error("github rate limit exceeded: {}", .0.message)]
    RateLimited(Box<GitHubRateLimit>),
    #[error("github secondary rate limit exceeded: {}", .0.message)]
    SecondaryRateLimited(Box<GitHubRateLimit>),
    #[error("github transport failed: {0}")]
    Transport(String),
    #[error("{message}")]
    Http { status: u16, message: String },
    #[error("github request budget exceeded: {0}")]
    RequestBudget(String),
    #[error("github response could not be mapped into the domain model: {0}")]
    Mapping(String),
}
pub use api::{
    GitHubApi, GitHubAuthApi, GitHubNotificationApi, GitHubPullRequestApi,
    GitHubPullRequestMutationApi, GitHubRepositoryApi, GitHubReviewApi, GitHubReviewMutationApi,
    GitHubWorkflowApi, GitHubWorkflowMutationApi, PullRequestCiSource, PullRequestContentSource,
    PullRequestInboxSource,
};
