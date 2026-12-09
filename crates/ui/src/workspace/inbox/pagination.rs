use std::sync::Arc;

use gpui::{AppContext, Context, ScrollStrategy};
use harbor_github::{PullRequestListFilter, PullRequestPageCursor};
use harbor_sync::{
    PULL_REQUEST_INBOX_PAGE_SIZE, PullRequestInboxRefresh, PullRequestInboxRefreshRequest,
    fetch_pull_request_inbox_page, refresh_pull_request_inbox,
};

use crate::{
    async_updates::SessionUpdateExt,
    workspace::{AppView, PullRequestInboxMode},
};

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
        let rest = mode == PullRequestInboxMode::Closed && key.filter_query.is_empty();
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
                let refresh = cx.background_spawn({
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
                }).await;
                let next_cursor = this.update_in_session_or_log(
                    cx,
                    auth_generation,
                    "failed to update pull request inbox page",
                    |view, cx| {
                        if view.current_pull_request_inbox_key().as_ref() != Some(&key) {
                            return None;
                        }

                        match refresh {
                            Ok(PullRequestInboxRefresh::Modified {
                                pull_requests,
                                mut page_info,
                                enrichment_error,
                            }) => {
                                let next_cursor = page_info.next_cursor.clone();
                                if rest && next_cursor.is_none()
                                    && (!pull_requests.is_empty()
                                        || loading_page == view.pull_request_inbox.pagination.last_loaded_page() + 1)
                                {
                                    page_info.total_count = Some(
                                        (loading_page - 1) * PULL_REQUEST_INBOX_PAGE_SIZE + pull_requests.len(),
                                    );
                                }
                                if enrichment_error.is_none() {
                                    view.account.inbox_cache.mark_rows_enriched(&key, &pull_requests);
                                }
                                view.pull_request_inbox.record_page(loading_page, pull_requests, page_info);
                                let page_info = view.pull_request_inbox.page_info().clone();
                                view.update_pull_request_inbox_count(key.clone(), &page_info);

                                if loading_page < page && next_cursor.is_some() {
                                    return next_cursor;
                                }

                                if !view.show_pull_request_inbox_page(page, cx) {
                                    view.pull_request_inbox.page_load.succeed();
                                    view.cache_current_pull_request_inbox_snapshot(cx);
                                    view.set_status(format!("Page {page} has no pull requests"), cx);
                                }
                                if let Some(error) = enrichment_error {
                                    view.set_status(format!("{} | Refreshing pull request details failed: {error}", view.status), cx);
                                }
                            }
                            Ok(PullRequestInboxRefresh::NotModified | PullRequestInboxRefresh::Open(_)) => {
                                view.pull_request_inbox.page_load.succeed();
                                view.set_status(format!("Page {page} is unchanged"), cx);
                            }
                            Err(error) => {
                                view.pull_request_inbox.page_load.fail(error.to_string());
                                view.set_status(format!("Failed to load page {page}"), cx);
                            }
                        }
                        None
                    },
                ).flatten();
                let Some(next_cursor) = next_cursor else {
                    break;
                };
                cursor = next_cursor;
                loading_page += 1;
            }
        });
        self.tasks.set_pull_request_list_task(task);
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
                            for (section, response) in responses {
                                match response {
                                    Ok(page) => {
                                        view.account
                                            .inbox_cache
                                            .mark_rows_enriched(&key, &page.pull_requests);
                                        view.pull_request_inbox
                                            .append_open_section_page(section, page);
                                    }
                                    Err(error) => {
                                        first_error.get_or_insert_with(|| error.to_string());
                                    }
                                }
                            }
                            let visibility = view.pull_request_inbox_layout().sections;
                            view.pull_request_inbox.show_open_sections(visibility);
                            cx.notify();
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
                    if view.current_pull_request_inbox_key().as_ref() != Some(&key) {
                        return;
                    }
                    if let Some(error) = first_error {
                        view.pull_request_inbox.page_load.fail(error);
                        cx.notify();
                    } else if !view.show_pull_request_inbox_page(page, cx) {
                        view.pull_request_inbox.page_load.succeed();
                        cx.notify();
                    }
                    view.refresh_newly_visible_open_sections(cx);
                },
            );
        });
        self.tasks.set_pull_request_list_task(task);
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
