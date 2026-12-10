use std::time::Duration;

use gpui::{Context, ScrollStrategy, Window};
use harbor_domain::PullRequestRef;
use harbor_github::PullRequestPage;

use crate::workspace::{
    AppView, Overlay,
    inbox::{PullRequestSearchScope, inbox_mode_status_label},
};

const PULL_REQUEST_SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);
const PULL_REQUEST_SEARCH_PAGE_SIZE: usize = 25;

impl AppView {
    pub(in crate::workspace) fn set_pull_request_search_scope(
        &mut self,
        scope: PullRequestSearchScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inbox_ui.search_scope == scope {
            return;
        }

        self.inbox_ui.search_scope = scope;
        self.clear_pull_request_search();
        self.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_placeholder(scope.placeholder(), window, cx);
            input.focus(window, cx);
        });
        self.set_status(
            match scope {
                PullRequestSearchScope::Loaded => "Search loaded pull requests",
                PullRequestSearchScope::GitHub => "Search GitHub pull requests",
            },
            cx,
        );
        self.schedule_pull_request_search(cx);
    }

    pub(in crate::workspace) fn github_pull_request_search_query(&self, cx: &gpui::App) -> String {
        let input_query = self.inbox_ui.search_input.read(cx).value();
        let input_query = input_query.trim();
        if input_query.is_empty() {
            return String::new();
        }
        // A pasted link names one pull request, so list filters do not apply to it.
        if PullRequestRef::parse_link(input_query).is_some() {
            return input_query.to_string();
        }

        let filter_query = self.inbox_ui.filters.github_search_query();
        if filter_query.is_empty() {
            input_query.to_string()
        } else {
            format!("{input_query} {filter_query}")
        }
    }

    pub(in crate::workspace) fn schedule_pull_request_search(&mut self, cx: &mut Context<Self>) {
        if !self.github_search_active() {
            return;
        }
        let query = self.github_pull_request_search_query(cx);
        if let Some(pull_request) = PullRequestRef::parse_link(&query) {
            self.look_up_linked_pull_request(pull_request, query, cx);
            return;
        }
        let Some(repository) = self.current_repository().cloned() else {
            self.clear_pull_request_search();
            cx.notify();
            return;
        };

        if query.is_empty() {
            self.clear_pull_request_search();
            cx.notify();
            return;
        }

        let mode = self.pull_request_inbox.mode();
        let request_id = self.inbox_ui.search.start(query.clone());
        let github_api = self.github_api_for_request();
        self.inbox_ui.switcher_selection = 0;
        self.set_status(
            format!("Searching {} on GitHub…", inbox_mode_status_label(mode)),
            cx,
        );

        let executor = cx.background_executor().clone();

        let task = self.spawn_in_session(
            "failed to update pull request search",
            {
                let repository = repository.clone();
                let query = query.clone();
                async move {
                    executor.timer(PULL_REQUEST_SEARCH_DEBOUNCE).await;
                    github_api
                        .search_repository_pull_request_page(
                            &repository,
                            mode.list_filter(),
                            &query,
                            None,
                            PULL_REQUEST_SEARCH_PAGE_SIZE,
                        )
                        .await
                }
            },
            move |view, result, cx| {
                if view.current_repository() != Some(&repository)
                    || view.pull_request_inbox.mode() != mode
                    || !view.inbox_ui.search.matches(request_id, &query)
                {
                    return;
                }

                match result {
                    Ok(page) => {
                        let result_count = page.pull_requests.len();
                        let total_count = page.total_count;
                        view.inbox_ui.search.apply_success(page);
                        view.set_status(
                            match total_count {
                                Some(total_count) => {
                                    format!("Found {total_count} matching pull requests")
                                }
                                None => format!("Found {result_count} matching pull requests"),
                            },
                            cx,
                        );
                    }
                    Err(error) => {
                        view.inbox_ui.search.apply_failure(error.to_string());
                        view.set_status("Pull request search failed".to_string(), cx);
                    }
                }
            },
            cx,
        );
        self.tasks.set_pull_request_search_task(task);
        cx.notify();
    }

    /// Fetches a pasted pull request link directly, so it works for any repository rather than
    /// only the one whose inbox is open.
    fn look_up_linked_pull_request(
        &mut self,
        pull_request: PullRequestRef,
        query: String,
        cx: &mut Context<Self>,
    ) {
        let label = format!("{}#{}", pull_request.repo.full_name(), pull_request.number);
        let request_id = self.inbox_ui.search.start(query.clone());
        let github_api = self.github_api_for_request();
        self.inbox_ui.switcher_selection = 0;
        self.set_status(format!("Looking up {label}…"), cx);

        let task = self.spawn_in_session(
            "failed to update linked pull request lookup",
            async move { github_api.get_pull_request(&pull_request).await },
            move |view, result, cx| {
                if !view.inbox_ui.search.matches(request_id, &query) {
                    return;
                }

                match result {
                    Ok(pull_request) => {
                        view.inbox_ui.search.apply_success(PullRequestPage {
                            pull_requests: vec![pull_request],
                            total_count: Some(1),
                            next_cursor: None,
                        });
                        view.set_status(format!("Found {label}"), cx);
                    }
                    Err(error) => {
                        view.inbox_ui.search.apply_failure(error.to_string());
                        view.set_status("Pull request lookup failed".to_string(), cx);
                    }
                }
            },
            cx,
        );
        self.tasks.set_pull_request_search_task(task);
        cx.notify();
    }

    pub(in crate::workspace) fn retry_pull_request_search(&mut self, cx: &mut Context<Self>) {
        self.schedule_pull_request_search(cx);
    }

    pub(in crate::workspace) fn load_more_pull_request_search_results(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if !self.github_search_active()
            || self.inbox_ui.search.is_loading()
            || self.inbox_ui.search.is_loading_more()
        {
            return;
        }

        let Some(repository) = self.current_repository().cloned() else {
            return;
        };
        let Some(cursor) = self.inbox_ui.search.next_cursor() else {
            return;
        };
        let mode = self.pull_request_inbox.mode();
        let query = self.inbox_ui.search.query().to_string();
        let request_id = self.inbox_ui.search.request_id();
        let github_api = self.github_api_for_request();
        self.inbox_ui.search.start_loading_more();

        let task = self.spawn_in_session(
            "failed to update additional pull request search results",
            {
                let repository = repository.clone();
                let query = query.clone();
                async move {
                    github_api
                        .search_repository_pull_request_page(
                            &repository,
                            mode.list_filter(),
                            &query,
                            Some(cursor),
                            PULL_REQUEST_SEARCH_PAGE_SIZE,
                        )
                        .await
                }
            },
            move |view, result, _| {
                if view.current_repository() != Some(&repository)
                    || view.pull_request_inbox.mode() != mode
                    || !view.inbox_ui.search.matches(request_id, &query)
                {
                    return;
                }

                match result {
                    Ok(page) => view.inbox_ui.search.apply_load_more_success(page),
                    Err(error) => view
                        .inbox_ui
                        .search
                        .apply_load_more_failure(error.to_string()),
                }
            },
            cx,
        );
        self.tasks.set_pull_request_search_task(task);
        cx.notify();
    }

    fn github_search_active(&self) -> bool {
        self.is_overlay_open(Overlay::PullRequestSearch)
            && self.inbox_ui.search_scope == PullRequestSearchScope::GitHub
    }

    pub(in crate::workspace) fn clear_pull_request_search(&mut self) {
        self.tasks.cancel_pull_request_search_task();
        self.inbox_ui.search.clear();
        self.inbox_ui.switcher_selection = 0;
        self.inbox_ui
            .search_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
    }
}
