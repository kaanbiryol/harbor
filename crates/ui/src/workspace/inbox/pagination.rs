use std::sync::Arc;

use gpui::{AppContext, Context, ScrollStrategy};
use harbor_domain::preferences::InboxSection;
use harbor_github::{GitHubError, PullRequestListFilter, PullRequestPage, PullRequestPageCursor};
use harbor_sync::{
    PullRequestInboxRefresh, PullRequestInboxRefreshRequest, fetch_pull_request_inbox_page,
    refresh_pull_request_inbox,
};

use crate::{
    async_updates::SessionUpdateExt,
    workspace::{AppView, PullRequestInboxCacheKey, PullRequestInboxMode},
};

/// Closed pull requests without a filter are listed over REST, which pages by number.
fn loads_rest_pages(key: &PullRequestInboxCacheKey) -> bool {
    key.mode() == PullRequestInboxMode::Closed && key.filter_query.is_empty()
}

impl AppView {
    pub(in crate::workspace) fn pull_request_inbox_known_total(&self) -> Option<usize> {
        self.pull_request_inbox.total_count().or_else(|| {
            let key = self.current_pull_request_inbox_key()?;
            self.account.inbox_cache.stored_count(&key)
        })
    }

    pub(in crate::workspace) fn pull_request_inbox_total_pages(&self) -> usize {
        self.pull_request_inbox
            .pagination
            .total_pages(self.pull_request_inbox_known_total())
    }

    pub(in crate::workspace) fn load_pull_request_inbox_page(
        &mut self,
        page: usize,
        cx: &mut Context<Self>,
    ) {
        if self.pull_request_inbox.load.is_loading()
            || self.pull_request_inbox.page_load.is_loading()
            || page == self.pull_request_inbox.pagination.current_page()
            || page == 0
            || page > self.pull_request_inbox_total_pages()
        {
            return;
        }
        if self.pull_request_inbox.pagination.has_open_sections() {
            self.load_open_inbox_page(page, cx);
            return;
        }
        if self.show_pull_request_inbox_page(page, cx) {
            return;
        }

        let Some(key) = self.current_pull_request_inbox_key() else {
            return;
        };
        let mode = key.mode();
        let sections = self.pull_request_inbox_layout().sections;
        let rest = loads_rest_pages(&key);
        let (mut loading_page, mut cursor) = if rest {
            (page, PullRequestPageCursor::RestPage(page))
        } else {
            let Some(cursor) = self.pull_request_inbox.next_page_cursor() else {
                return;
            };
            (
                self.pull_request_inbox.pagination.last_loaded_page() + 1,
                cursor,
            )
        };
        let auth_generation = self.auth_generation;
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let previous_pull_requests = Arc::new(if rest {
            self.pull_request_inbox.pull_requests.clone()
        } else {
            Vec::new()
        });

        self.pull_request_inbox.page_load.start();
        self.set_status(format!("Loading page {page}"), cx);

        let task = cx.spawn(async move |this, cx| {
            loop {
                let refresh = cx
                    .background_spawn({
                        let github_api = github_api.clone();
                        let store = store.clone();
                        let repository = key.repository().clone();
                        let filter_query = key.filter_query.clone();
                        let cursor = cursor.clone();
                        let previous_pull_requests = previous_pull_requests.clone();
                        async move {
                            refresh_pull_request_inbox(
                                github_api.as_ref(),
                                PullRequestInboxRefreshRequest {
                                    store: store.as_ref(),
                                    repository: &repository,
                                    mode,
                                    sections,
                                    filter_query: &filter_query,
                                    page_cursor: Some(cursor),
                                    previous_pull_requests: &previous_pull_requests,
                                    force_enrichment: false,
                                },
                            )
                            .await
                        }
                    })
                    .await;
                let next_cursor = this
                    .update_in_session_or_log(
                        cx,
                        auth_generation,
                        "failed to update pull request inbox page",
                        |view, cx| {
                            if view.current_pull_request_inbox_key().as_ref() != Some(&key) {
                                return None;
                            }
                            view.apply_inbox_page_refresh(&key, loading_page, page, refresh, cx)
                        },
                    )
                    .flatten();
                let Some(next_cursor) = next_cursor else {
                    break;
                };
                cursor = next_cursor;
                loading_page += 1;
            }
        });
        self.tasks.set_pull_request_list_task(task);
    }

    /// Installs one fetched page. Returns the cursor to continue from while pages before
    /// `page` are still missing.
    fn apply_inbox_page_refresh(
        &mut self,
        key: &PullRequestInboxCacheKey,
        loading_page: usize,
        page: usize,
        refresh: Result<PullRequestInboxRefresh, GitHubError>,
        cx: &mut Context<Self>,
    ) -> Option<PullRequestPageCursor> {
        match refresh {
            Ok(PullRequestInboxRefresh::Modified {
                pull_requests,
                mut page_info,
                enrichment_error,
            }) => {
                let next_cursor = page_info.next_cursor.clone();
                if loads_rest_pages(key)
                    && next_cursor.is_none()
                    && let Some(total_count) = self
                        .pull_request_inbox
                        .pagination
                        .rest_total_count(loading_page, pull_requests.len())
                {
                    page_info.total_count = Some(total_count);
                }
                if enrichment_error.is_none() {
                    self.account
                        .inbox_cache
                        .mark_rows_enriched(key, &pull_requests);
                }
                self.pull_request_inbox
                    .record_page(loading_page, pull_requests, page_info);
                let page_info = self.pull_request_inbox.page_info().clone();
                self.update_pull_request_inbox_count(key.clone(), &page_info);

                if loading_page < page && next_cursor.is_some() {
                    return next_cursor;
                }

                if !self.show_pull_request_inbox_page(page, cx) {
                    self.pull_request_inbox.page_load.succeed();
                    self.cache_current_pull_request_inbox_snapshot(cx);
                    self.set_status(format!("Page {page} has no pull requests"), cx);
                }
                if let Some(error) = enrichment_error {
                    let status = format!(
                        "{} | Refreshing pull request details failed: {error}",
                        self.status
                    );
                    self.set_status(status, cx);
                }
            }
            Ok(PullRequestInboxRefresh::NotModified | PullRequestInboxRefresh::Open(_)) => {
                self.pull_request_inbox.page_load.succeed();
                self.set_status(format!("Page {page} is unchanged"), cx);
            }
            Err(error) => {
                self.pull_request_inbox.page_load.fail(error.to_string());
                self.set_status(format!("Failed to load page {page}"), cx);
            }
        }
        None
    }

    fn load_open_inbox_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let visibility = self.pull_request_inbox_layout().sections;
        if self
            .pull_request_inbox
            .pagination
            .open_page_requests(page, visibility)
            .is_empty()
            && self.show_pull_request_inbox_page(page, cx)
        {
            return;
        }
        let Some(key) = self.current_pull_request_inbox_key() else {
            return;
        };
        let auth_generation = self.auth_generation;
        let github_api = self.github_api_for_request();
        self.pull_request_inbox.page_load.start();
        self.set_status(format!("Loading page {page}"), cx);

        let task = cx.spawn(async move |this, cx| {
            let mut first_error = None;
            for loading_page in 2..=page {
                let Some(requests) = this
                    .update_in_session_or_log(
                        cx,
                        auth_generation,
                        "failed to read inbox cursors",
                        |view, _| {
                            (view.current_pull_request_inbox_key().as_ref() == Some(&key)).then(
                                || {
                                    view.pull_request_inbox.pagination.open_page_requests(
                                        loading_page,
                                        view.pull_request_inbox_layout().sections,
                                    )
                                },
                            )
                        },
                    )
                    .flatten()
                else {
                    return;
                };
                if requests.is_empty() {
                    continue;
                }
                let responses = cx
                    .background_spawn({
                        let github_api = github_api.clone();
                        let repo = key.repository().clone();
                        let filter_query = key.filter_query.clone();
                        async move {
                            futures::future::join_all(requests.into_iter().map(
                                |(section, cursor)| {
                                    let github_api = &github_api;
                                    let repo = &repo;
                                    let filter_query = &filter_query;
                                    async move {
                                        let result = fetch_pull_request_inbox_page(
                                            github_api.as_ref(),
                                            repo,
                                            PullRequestListFilter::from(section),
                                            filter_query,
                                            Some(cursor),
                                        )
                                        .await;
                                        (section, result)
                                    }
                                },
                            ))
                            .await
                        }
                    })
                    .await;
                let accepted = this
                    .update_in_session_or_log(
                        cx,
                        auth_generation,
                        "failed to install inbox page",
                        |view, cx| {
                            if view.current_pull_request_inbox_key().as_ref() != Some(&key) {
                                return false;
                            }
                            first_error = view.install_open_section_pages(&key, responses, cx);
                            true
                        },
                    )
                    .unwrap_or_default();
                if !accepted {
                    return;
                }
                if first_error.is_some() {
                    break;
                }
            }

            this.update_in_session_or_log(
                cx,
                auth_generation,
                "failed to finish loading inbox page",
                |view, cx| {
                    if view.current_pull_request_inbox_key().as_ref() == Some(&key) {
                        view.finish_open_inbox_page_load(page, first_error, cx);
                    }
                },
            );
        });
        self.tasks.set_pull_request_list_task(task);
    }

    /// Appends the fetched section pages and returns the first failure among them.
    fn install_open_section_pages(
        &mut self,
        key: &PullRequestInboxCacheKey,
        responses: Vec<(InboxSection, Result<PullRequestPage, GitHubError>)>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let mut first_error = None;
        for (section, response) in responses {
            match response {
                Ok(page) => {
                    self.account
                        .inbox_cache
                        .mark_rows_enriched(key, &page.pull_requests);
                    self.pull_request_inbox
                        .append_open_section_page(section, page);
                }
                Err(error) => {
                    first_error.get_or_insert_with(|| error.to_string());
                }
            }
        }
        let visibility = self.pull_request_inbox_layout().sections;
        self.pull_request_inbox.show_open_sections(visibility);
        cx.notify();
        first_error
    }

    fn finish_open_inbox_page_load(
        &mut self,
        page: usize,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(error) = error {
            self.pull_request_inbox.page_load.fail(error);
            cx.notify();
        } else if !self.show_pull_request_inbox_page(page, cx) {
            self.pull_request_inbox.page_load.succeed();
            cx.notify();
        }
        self.refresh_newly_visible_open_sections(cx);
    }

    fn show_pull_request_inbox_page(&mut self, page: usize, cx: &mut Context<Self>) -> bool {
        if !self.pull_request_inbox.pagination.select_page(page) {
            return false;
        }

        self.pull_request_inbox.page_load.succeed();
        let visible = self.visible_pull_request_indices();
        if let Some(first) = visible.first()
            && self
                .selected_pull_request_index()
                .is_none_or(|selected| !visible.contains(&selected))
        {
            self.cache_selected_pull_request_detail(cx);
            self.clear_selected_pull_request_detail_state(cx);
            self.select_pull_request_row(*first, cx);
            self.update_detail(cx, |detail, _| detail.show_overview_tab());
        }
        self.inbox_ui
            .list_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.cache_current_pull_request_inbox_snapshot(cx);
        self.set_status(format!("Showing page {page}"), cx);
        true
    }
}
