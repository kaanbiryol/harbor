use crate::workspace::Overlay;
use std::collections::HashSet;

use crate::gpui_component::input::{InputEvent, InputState};
use gpui::{App, Context, Entity, ScrollStrategy, Window};
use harbor_domain::{
    PullRequest, PullRequestRef, RepoId,
    repository_switcher::{
        RepositorySwitcherChoice, next_switcher_index, normalized_search_query,
        repository_matches_query, repository_switcher_accepted_choice,
        repository_switcher_choices_for_query,
    },
};

use crate::workspace::{AppView, inbox::PullRequestSearchScope};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PullRequestSwitcherResult {
    pub(crate) inbox_index: Option<usize>,
    pub(crate) pull_request: PullRequest,
}

impl AppView {
    pub(in crate::workspace) fn switcher_repositories(&self) -> Vec<RepoId> {
        let mut repositories = self.repository_state.repositories().to_vec();

        if let Some(repository) = self.repository_state.configured_repo_cloned()
            && !repositories.iter().any(|existing| existing == &repository)
        {
            repositories.push(repository);
        }

        for pull_request in &self.pull_request_inbox.pull_requests {
            if !repositories
                .iter()
                .any(|repository| repository == &pull_request.repo)
            {
                repositories.push(pull_request.repo.clone());
            }
        }

        repositories
    }

    pub(in crate::workspace) fn filtered_switcher_repositories(&self, cx: &App) -> Vec<RepoId> {
        let query = normalized_search_query(
            &self
                .repository_state
                .repository_search_input
                .read(cx)
                .value(),
        );

        self.switcher_repositories()
            .into_iter()
            .filter(|repository| repository_matches_query(repository, &query))
            .collect()
    }

    pub(in crate::workspace) fn repository_switcher_choices(
        &self,
        cx: &App,
    ) -> Vec<RepositorySwitcherChoice> {
        let query = self
            .repository_state
            .repository_search_input
            .read(cx)
            .value();

        repository_switcher_choices_for_query(self.filtered_switcher_repositories(cx), &query)
    }

    pub(in crate::workspace) fn pull_request_switcher_results(
        &self,
        cx: &App,
    ) -> Vec<PullRequestSwitcherResult> {
        if self.inbox_ui.search_scope == PullRequestSearchScope::Loaded {
            let query = self.inbox_ui.search_input.read(cx).value();
            return self.loaded_pull_request_switcher_results(query.trim());
        }
        let search_query = self.github_pull_request_search_query(cx);
        if self.inbox_ui.search.query() != search_query || !self.inbox_ui.search.is_loaded() {
            return Vec::new();
        }

        self.inbox_ui
            .search
            .results()
            .iter()
            .cloned()
            .map(|pull_request| PullRequestSwitcherResult {
                inbox_index: self
                    .pull_request_inbox
                    .pull_requests
                    .iter()
                    .position(|loaded| {
                        loaded.repo == pull_request.repo && loaded.number == pull_request.number
                    }),
                pull_request,
            })
            .collect()
    }

    fn loaded_pull_request_switcher_results(&self, query: &str) -> Vec<PullRequestSwitcherResult> {
        let result_for_row = |index, pull_request: &PullRequest| PullRequestSwitcherResult {
            inbox_index: Some(index),
            pull_request: pull_request.clone(),
        };
        if query.is_empty() {
            return self
                .visible_pull_request_indices()
                .into_iter()
                .filter_map(|index| {
                    let pull_request = self.pull_request_inbox.pull_requests.get(index)?;
                    Some(result_for_row(index, pull_request))
                })
                .collect();
        }

        let title_query = normalized_search_query(query);
        let number_query = query.strip_prefix('#').unwrap_or(query);
        let search_by_number =
            !number_query.is_empty() && number_query.bytes().all(|byte| byte.is_ascii_digit());
        let linked_pull_request = PullRequestRef::parse_link(query);
        let mut matched = HashSet::new();
        self.pull_request_inbox
            .loaded_row_indices()
            .filter_map(|index| {
                let pull_request = self.pull_request_inbox.pull_requests.get(index)?;
                if !self.inbox_ui.filters.matches(pull_request) {
                    return None;
                }
                let matches_query = if let Some(linked) = &linked_pull_request {
                    pull_request.number == linked.number
                        && pull_request.repo.matches_ignore_ascii_case(&linked.repo)
                } else {
                    (search_by_number && pull_request.number.to_string().starts_with(number_query))
                        || pull_request.title.to_lowercase().contains(&title_query)
                };
                (matches_query && matched.insert(index))
                    .then(|| result_for_row(index, pull_request))
            })
            .collect()
    }

    pub(in crate::workspace) fn reset_repository_switcher_selection(&mut self, cx: &App) {
        let current_repository = self.current_repository().cloned();
        let choices = self.repository_switcher_choices(cx);
        self.repository_state.repository_switcher_selection = current_repository
            .and_then(|current| {
                choices
                    .iter()
                    .position(|choice| choice.repository() == &current)
            })
            .unwrap_or(0);
    }

    pub(in crate::workspace) fn reset_pull_request_switcher_selection(&mut self, cx: &App) {
        let pull_requests = self.pull_request_switcher_results(cx);
        let selected_pull_request = self.selected_pull_request(cx);
        self.inbox_ui.switcher_selection = pull_requests
            .iter()
            .position(|result| {
                selected_pull_request.is_some_and(|selected| {
                    selected.repo == result.pull_request.repo
                        && selected.number == result.pull_request.number
                })
            })
            .unwrap_or(0);
    }

    pub(in crate::workspace) fn move_repository_switcher_selection(
        &mut self,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        let len = self.repository_switcher_choices(cx).len();
        self.repository_state.repository_switcher_selection = next_switcher_index(
            self.repository_state.repository_switcher_selection,
            len,
            delta,
        );
        cx.notify();
    }

    pub(in crate::workspace) fn move_pull_request_switcher_selection(
        &mut self,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        let len = self.pull_request_switcher_results(cx).len();
        self.inbox_ui.switcher_selection =
            next_switcher_index(self.inbox_ui.switcher_selection, len, delta);
        self.inbox_ui
            .search_scroll
            .scroll_to_item(self.inbox_ui.switcher_selection, ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(in crate::workspace) fn accept_repository_switcher_selection(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.github_auth_gate_visible() {
            self.close_overlay(Overlay::RepositorySwitcher);
            cx.notify();
            return;
        }

        let choices = self.repository_switcher_choices(cx);
        let Some(choice) = repository_switcher_accepted_choice(
            &choices,
            self.repository_state.repository_switcher_selection,
        ) else {
            self.set_status(
                if self.repository_state.is_loading() {
                    "Loading repositories…".to_string()
                } else {
                    "Type owner/repo to open a repository".to_string()
                },
                cx,
            );
            return;
        };

        self.select_repository_choice_from_switcher(choice, cx);
        self.close_transient_ui(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn accept_pull_request_switcher_selection(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let pull_requests = self.pull_request_switcher_results(cx);
        let Some(result) = pull_requests
            .get(
                self.inbox_ui
                    .switcher_selection
                    .min(pull_requests.len().saturating_sub(1)),
            )
            .cloned()
        else {
            self.set_status(
                if self.has_active_pull_request_filters() {
                    "No pull requests match filters".to_string()
                } else {
                    "No pull requests match search".to_string()
                },
                cx,
            );
            return;
        };

        self.select_pull_request_switcher_result(result, cx);
    }

    pub(in crate::workspace) fn select_pull_request_switcher_result(
        &mut self,
        result: PullRequestSwitcherResult,
        cx: &mut Context<Self>,
    ) {
        self.close_overlay(Overlay::PullRequestSearch);
        self.close_overlay(Overlay::InboxFilters);
        if result.inbox_index.is_none()
            && self.repository_state.configured_repo() != Some(&result.pull_request.repo)
        {
            let repository = result.pull_request.repo.clone();
            self.account.notification_state.pending_pull_request = Some(result.pull_request);
            self.load_pull_requests(repository, cx);
            cx.notify();
            return;
        }

        match result.inbox_index {
            Some(index) => self.open_pull_request(index, cx),
            None => self.open_pull_request_value(result.pull_request, cx),
        }
        cx.notify();
    }

    pub(super) fn on_switcher_search_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_repository_input =
            input.entity_id() == self.repository_state.repository_search_input.entity_id();
        let is_pull_request_input = input.entity_id() == self.inbox_ui.search_input.entity_id();

        match event {
            InputEvent::Change => {
                if is_repository_input {
                    self.repository_state.repository_switcher_selection = 0;
                } else if is_pull_request_input && self.is_overlay_open(Overlay::PullRequestSearch)
                {
                    self.inbox_ui.switcher_selection = 0;
                    self.inbox_ui
                        .search_scroll
                        .scroll_to_item(0, ScrollStrategy::Top);
                    self.schedule_pull_request_search(cx);
                }

                cx.notify();
            }
            InputEvent::PressEnter { .. }
                if is_repository_input && self.is_overlay_open(Overlay::RepositorySwitcher) =>
            {
                self.accept_repository_switcher_selection(cx);
            }
            InputEvent::PressEnter { .. }
                if is_pull_request_input && self.is_overlay_open(Overlay::PullRequestSearch) =>
            {
                self.accept_pull_request_switcher_selection(cx);
            }
            _ => {}
        }
    }

    pub(in crate::workspace) fn select_repository_choice_from_switcher(
        &mut self,
        choice: RepositorySwitcherChoice,
        cx: &mut Context<Self>,
    ) {
        match choice {
            RepositorySwitcherChoice::Cached(repository) => {
                self.select_repository_from_switcher(repository, cx);
            }
            RepositorySwitcherChoice::Typed(repository) => {
                self.open_typed_repository_from_switcher(repository, cx);
            }
        }
    }
}
