mod notifications;
mod pull_requests;
mod queries;
mod repositories;
mod reviews;
mod stacks;
mod workflows;

use futures::future::join_all;
use harbor_domain::{
    SubmitPullRequestReviewEvent,
    pages::{OpenPullRequestSections, PullRequestListFilter},
};
use serde_json::Value;

use crate::{GitHubRateLimitStatus, GitHubTransport, Result};

const REST_PAGE_SIZE: usize = 100;
const REST_PAGE_SIZE_QUERY: &str = "100";
// Each page takes about a second, so large lists load a few pages at once. A batch can
// overshoot the last page by a few empty requests.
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
        let mut items = Vec::new();
        let mut next_page = 1;
        while next_page <= page_limit {
            // Most lists fit on the first page, so only later pages are fetched in batches.
            let batch_size = if next_page == 1 {
                1
            } else {
                REST_CONCURRENT_PAGES.min(page_limit - next_page + 1)
            };
            let responses = join_all((next_page..next_page + batch_size).map(|page| async move {
                let page = page.to_string();
                let mut page_query = query.to_vec();
                page_query.extend([("per_page", REST_PAGE_SIZE_QUERY), ("page", page.as_str())]);
                self.transport.rest_get(path, &page_query).await
            }))
            .await;
            next_page += batch_size;

            for response in responses {
                let page_items = parse_page(response?)?;
                let page_count = page_items.len();
                items.extend(page_items);
                if page_count < REST_PAGE_SIZE {
                    return Ok(items);
                }
            }
        }

        Ok(items)
    }
}

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod tests;
