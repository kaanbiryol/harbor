mod pull_requests;
mod repositories;
mod requests;
mod reviews;
mod stacks;
mod workflows;

use harbor_domain::{PullRequest, RepoId, SubmitPullRequestReviewEvent, WorkflowRun};
use serde_json::Value;

use crate::{GitHubRateLimitStatus, GitHubTransport, Result};

const REST_PAGE_SIZE: usize = 100;
const REST_PAGE_SIZE_QUERY: &str = "100";

#[derive(Clone, Debug)]
pub struct GitHubClient<T> {
    transport: T,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PullRequestListFilter {
    Open,
    Closed,
    NeedsReview,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PullRequestPageCursor {
    GraphQl(String),
    RestPage(usize),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullRequestPage {
    pub pull_requests: Vec<PullRequest>,
    pub total_count: Option<usize>,
    pub next_cursor: Option<PullRequestPageCursor>,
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

impl<T> GitHubClient<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }
}

impl<T> GitHubClient<T>
where
    T: GitHubTransport,
{
    pub fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        self.transport.latest_rate_limit()
    }

    pub fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        self.transport.latest_rate_limits()
    }

    /// Loads REST pages in order until one comes back short or `page_limit` pages have loaded.
    async fn rest_get_pages<Item>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        page_limit: usize,
        parse_page: impl Fn(Value) -> Result<Vec<Item>>,
    ) -> Result<Vec<Item>> {
        let mut items = Vec::new();
        for page in 1..=page_limit {
            let page_string = page.to_string();
            let mut page_query = query.to_vec();
            page_query.extend([("per_page", REST_PAGE_SIZE_QUERY), ("page", &page_string)]);
            let response = self.transport.rest_get(path, &page_query).await?;
            let page_items = parse_page(response)?;
            let page_count = page_items.len();
            items.extend(page_items);
            if page_count < REST_PAGE_SIZE {
                break;
            }
        }

        Ok(items)
    }
}

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod tests;
