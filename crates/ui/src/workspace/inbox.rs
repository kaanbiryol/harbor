use std::time::Duration;

use gpui::{Context, ScrollStrategy};
use harbor_domain::{
    RepoId,
    preferences::{InboxLayout, InboxSections},
};
use harbor_sync::PullRequestInboxPageInfo;

use crate::workspace::{
    AppView, Overlay, PullRequestInboxCacheKey, PullRequestInboxMode, SelectionChange,
};

mod filters;
pub(crate) use filters::PullRequestInboxListRow;
mod pagination;
mod prefetch_counts;
mod prefetch_visible_rows;
mod refresh;
mod search;
mod search_state;
mod state;
mod ui_state;
pub(crate) use search_state::PullRequestSearchState;
pub(crate) use state::{
    PullRequestInboxPagination, PullRequestInboxState, PullRequestRowEnrichmentKey,
};
pub(crate) use ui_state::{
    InboxUiState, PullRequestSearchScope, inbox_mode_empty_message, inbox_mode_label,
    inbox_mode_status_label,
};

/// Why the inbox is loading, which decides what the load may reuse and reset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PullRequestInboxRefreshIntent {
    PreferCache,
    SwitchMode,
    LightRefresh,
    ManualRefresh,
}

impl PullRequestInboxRefreshIntent {
    fn uses_cache(self) -> bool {
        matches!(self, Self::PreferCache | Self::SwitchMode)
    }

    /// Tab switches show the cached snapshot as-is; only an explicit reload refetches it.
    fn refreshes_restored_snapshot(self) -> bool {
        self != Self::SwitchMode
    }

    fn resets_detail_state(self) -> bool {
        matches!(self, Self::PreferCache | Self::SwitchMode)
    }

    fn prefetches_counts(self) -> bool {
        matches!(self, Self::PreferCache | Self::ManualRefresh)
    }

    /// A scheduled refresh is not the user opening the repository.
    fn records_selected_repository(self) -> bool {
        self != Self::LightRefresh
    }
}

impl AppView {
    pub(in crate::workspace) fn pull_request_inbox_layout(&self) -> InboxLayout {
        self.repository_state
            .configured_repo()
            .map_or_else(InboxLayout::default, |repo| {
                self.preferences.value.inbox_layout(repo)
            })
    }

    pub(in crate::workspace) fn pull_request_inbox_has_hidden_sections(&self) -> bool {
        self.pull_request_inbox_layout().sections != InboxSections::default()
    }

    pub(in crate::workspace) fn update_pull_request_inbox_layout(
        &mut self,
        update: impl FnOnce(&mut InboxLayout),
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.repository_state.configured_repo_cloned() else {
            return;
        };
        let previous = self.preferences.value.inbox_layout(&repository);
        let mut layout = previous;
        update(&mut layout);
        if layout == previous {
            return;
        }
        self.update_preferences(
            |preferences| preferences.set_inbox_layout(&repository, layout),
            cx,
        );
        if self.pull_request_inbox.mode() == PullRequestInboxMode::Open
            && layout.sections != previous.sections
        {
            self.pull_request_inbox.show_open_sections(layout.sections);
            let newly_shown = layout.sections.without(previous.sections);
            if newly_shown != InboxSections::NONE {
                let pending = self
                    .pull_request_inbox
                    .pending_open_refresh
                    .get_or_insert(InboxSections::NONE);
                for section in harbor_domain::preferences::InboxSection::ALL {
                    if newly_shown.shows(section) {
                        pending.set(section, true);
                    }
                }
                self.refresh_newly_visible_open_sections(cx);
            }
        }
        self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);
    }

    pub(in crate::workspace::inbox) fn refresh_newly_visible_open_sections(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.pull_request_inbox.load.is_loading()
            || self.pull_request_inbox.page_load.is_loading()
        {
            return;
        }
        let Some(pending) = self.pull_request_inbox.pending_open_refresh.take() else {
            return;
        };
        let visibility = self.pull_request_inbox_layout().sections;
        let freshness = self
            .preferences
            .value
            .focused_refresh
            .duration()
            .unwrap_or(Duration::from_secs(300));
        let sections = self
            .pull_request_inbox
            .open_sections_to_refresh(pending.intersect(visibility), freshness);
        if sections != InboxSections::NONE
            && let Some(key) = self.current_pull_request_inbox_key()
        {
            self.spawn_inbox_refresh(key, sections, cx);
        }
    }

    pub(super) fn load_pull_requests(&mut self, repo: RepoId, cx: &mut Context<Self>) {
        self.load_repository_pull_requests(
            repo,
            self.pull_request_inbox.mode(),
            PullRequestInboxRefreshIntent::PreferCache,
            cx,
        );
    }

    pub(super) fn load_repository_pull_requests_from_cache(
        &mut self,
        repo: RepoId,
        mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) {
        self.load_repository_pull_requests(
            repo,
            mode,
            PullRequestInboxRefreshIntent::PreferCache,
            cx,
        );
    }

    pub(super) fn switch_pull_request_inbox_mode(
        &mut self,
        repo: RepoId,
        mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) {
        self.load_repository_pull_requests(
            repo,
            mode,
            PullRequestInboxRefreshIntent::SwitchMode,
            cx,
        );
    }

    pub(super) fn refresh_pull_requests(&mut self, repo: RepoId, cx: &mut Context<Self>) {
        self.load_repository_pull_requests(
            repo,
            self.pull_request_inbox.mode(),
            PullRequestInboxRefreshIntent::ManualRefresh,
            cx,
        );
    }

    pub(in crate::workspace) fn refresh_pull_requests_light(
        &mut self,
        repo: RepoId,
        cx: &mut Context<Self>,
    ) {
        self.load_repository_pull_requests(
            repo,
            self.pull_request_inbox.mode(),
            PullRequestInboxRefreshIntent::LightRefresh,
            cx,
        );
    }

    pub(in crate::workspace) fn reload_pull_request_inbox(&mut self, cx: &mut Context<Self>) {
        if let Some(repo) = self.repository_state.configured_repo_cloned() {
            self.mark_active_inbox_stale();
            self.refresh_pull_requests(repo, cx);
        } else {
            self.status =
                "Select a repository from the header before loading pull requests".to_string();
            cx.notify();
        }
    }

    fn load_repository_pull_requests(
        &mut self,
        repo: RepoId,
        mode: PullRequestInboxMode,
        refresh_intent: PullRequestInboxRefreshIntent,
        cx: &mut Context<Self>,
    ) {
        if !self.github_api.has_auth() {
            self.show_github_sign_in_required(cx);
            cx.notify();
            return;
        }

        let mut key = PullRequestInboxCacheKey::new(repo.clone(), mode);
        if self.current_repository() == Some(&repo) && self.pull_request_inbox.mode() == mode {
            key.filter_query = self.inbox_ui.filters.github_search_query();
        }
        let same_inbox = self
            .current_pull_request_inbox_key()
            .as_ref()
            .is_some_and(|current_key| current_key == &key);
        let same_repository = self.repository_state.configured_repo() == Some(&repo);

        if !same_inbox {
            self.close_overlay(Overlay::PullRequestSearch);
        }

        self.cache_current_pull_request_inbox_snapshot(cx);
        self.update_detail(cx, |detail, _| {
            detail.reset_repository_actions(repo.clone(), same_repository);
        });

        if !same_inbox {
            self.reset_pull_request_filters();
        }

        if refresh_intent.prefetches_counts() {
            self.prefetch_pull_request_inbox_counts(repo.clone(), cx);
        }

        if refresh_intent.uses_cache() && self.restore_pull_request_inbox_snapshot(key.clone(), cx)
        {
            self.record_selected_repository(repo.clone(), cx);
            if refresh_intent.refreshes_restored_snapshot()
                && self.pull_request_inbox.pagination().current_page() == 1
            {
                self.spawn_pull_request_inbox_refresh(key, cx);
            } else if mode == PullRequestInboxMode::Open
                && self.pull_request_inbox.pagination().has_open_sections()
            {
                self.pull_request_inbox.pending_open_refresh =
                    Some(self.pull_request_inbox_layout().sections);
                self.refresh_newly_visible_open_sections(cx);
            }
            return;
        }

        self.set_configured_repository(repo.clone(), cx);
        self.pull_request_inbox.set_mode(mode);
        if !same_inbox {
            self.pull_request_inbox.clear_rows();
            self.change_selection(SelectionChange::Keep(None), cx);
            self.inbox_ui
                .list_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
        }
        self.ensure_sync_loop(cx);
        if refresh_intent.records_selected_repository() {
            self.record_selected_repository(repo.clone(), cx);
        }
        self.pull_request_inbox.start_loading();

        // The same inbox keeps its selection, so its loaded detail stays with it.
        if refresh_intent.resets_detail_state() && !same_inbox {
            self.update_detail(cx, |detail, cx| detail.reset_for_inbox_reload(cx));
        }

        self.set_status(pull_request_inbox_loading_status(&repo, mode), cx);

        self.spawn_pull_request_inbox_refresh(key, cx);
    }
}

pub(super) fn pull_request_inbox_loading_status(
    repository: &RepoId,
    mode: PullRequestInboxMode,
) -> String {
    format!(
        "Loading {} from {}",
        inbox_mode_status_label(mode),
        repository.full_name()
    )
}

pub(super) fn pull_request_inbox_loaded_status(
    repository: &RepoId,
    mode: PullRequestInboxMode,
    count: usize,
    page_info: &PullRequestInboxPageInfo,
) -> String {
    match page_info.total_count {
        Some(total_count) if count < total_count => format!(
            "Loaded {count} of {total_count} {} from {}",
            inbox_mode_status_label(mode),
            repository.full_name()
        ),
        _ if page_info.has_next_page() => format!(
            "Loaded first {count} {} from {}",
            inbox_mode_status_label(mode),
            repository.full_name()
        ),
        _ => format!(
            "Loaded {count} {} from {}",
            inbox_mode_status_label(mode),
            repository.full_name()
        ),
    }
}

pub(super) fn pull_request_inbox_failed_status(
    repository: &RepoId,
    mode: PullRequestInboxMode,
) -> String {
    format!(
        "Failed to load {} from {}",
        inbox_mode_status_label(mode),
        repository.full_name()
    )
}

#[cfg(test)]
mod tests {
    use harbor_github::PullRequestPageCursor;

    use super::*;

    #[test]
    fn formats_pull_request_inbox_refresh_statuses() {
        let repository = RepoId::new("acme", "app");
        let mode = PullRequestInboxMode::Open;
        let partial_page = PullRequestInboxPageInfo {
            total_count: Some(12),
            next_cursor: Some(PullRequestPageCursor::RestPage(2)),
        };
        let paged_without_total = PullRequestInboxPageInfo {
            total_count: None,
            next_cursor: Some(PullRequestPageCursor::RestPage(2)),
        };
        let complete_page = PullRequestInboxPageInfo::default();

        assert_eq!(
            pull_request_inbox_loading_status(&repository, mode),
            "Loading open pull requests from acme/app"
        );
        assert_eq!(
            pull_request_inbox_loaded_status(&repository, mode, 10, &partial_page),
            "Loaded 10 of 12 open pull requests from acme/app"
        );
        assert_eq!(
            pull_request_inbox_loaded_status(&repository, mode, 10, &paged_without_total),
            "Loaded first 10 open pull requests from acme/app"
        );
        assert_eq!(
            pull_request_inbox_loaded_status(&repository, mode, 10, &complete_page),
            "Loaded 10 open pull requests from acme/app"
        );
        assert_eq!(
            pull_request_inbox_failed_status(&repository, mode),
            "Failed to load open pull requests from acme/app"
        );
    }
}
