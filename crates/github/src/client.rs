mod notifications;
mod pull_requests;
mod queries;
mod repositories;
mod reviews;
mod stacks;
mod workflows;

use futures::{StreamExt, stream};
use harbor_domain::{
    SubmitPullRequestReviewEvent,
    pages::{OpenPullRequestSections, PullRequestListFilter},
};
use serde_json::Value;

use crate::{GitHubRateLimitStatus, GitHubTransport, Result};

const REST_PAGE_SIZE: usize = 100;
const REST_PAGE_SIZE_QUERY: &str = "100";
// Each page takes about a second, so large lists load a few pages at once. The pages in flight
// when the last one arrives are a few empty requests past the end.
const REST_CONCURRENT_PAGES: usize = 4;

#[derive(Clone, Debug)]
pub struct GitHubClient<T> {
    transport: T,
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
        let get_page = |page: usize| async move {
            let page = page.to_string();
            let mut page_query = query.to_vec();
            page_query.extend([("per_page", REST_PAGE_SIZE_QUERY), ("page", page.as_str())]);
            self.transport.rest_get(path, &page_query).await
        };
        // Most lists fit on the first page, so later pages are only requested once it is full.
        let mut items = parse_page(get_page(1).await?)?;
        if items.len() < REST_PAGE_SIZE {
            return Ok(items);
        }

        // Each later page starts as soon as an earlier one finishes, so one slow page does not
        // hold back the pages after it.
        let mut pages = stream::iter(2..=page_limit)
            .map(get_page)
            .buffered(REST_CONCURRENT_PAGES);
        while let Some(response) = pages.next().await {
            let page_items = parse_page(response?)?;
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
