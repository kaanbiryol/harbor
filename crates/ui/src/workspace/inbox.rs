use std::time::Duration;

use gpui::{Context, ScrollStrategy};
use harbor_domain::{
    PullRequest, RepoId,
    preferences::{InboxLayout, InboxSections},
};
use harbor_github::{GitHubError, OpenPullRequestSections};
use harbor_storage::StorageError;
use harbor_sync::{
    PullRequestInboxPageInfo, PullRequestInboxRefresh, PullRequestInboxRefreshIntent,
    PullRequestInboxRefreshRequest, cache_pull_request_inbox_refresh, detect_pull_request_changes,
    refresh_pull_request_inbox,
};

use crate::workspace::{AppView, PullRequestInboxCacheKey, PullRequestInboxMode};

struct InboxRefreshContext {
    key: PullRequestInboxCacheKey,
    sections: InboxSections,
    tracks_sync: bool,
    previous_pull_requests: Vec<PullRequest>,
}

mod filters;
pub(crate) use filters::PullRequestInboxListRow;
mod pagination;
mod prefetch_counts;
mod prefetch_visible_rows;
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
            self.spawn_inbox_refresh(key, sections, false, cx);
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
            self.inbox_ui.search_open = false;
            self.clear_pull_request_search();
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
                && self.pull_request_inbox.pagination.current_page() == 1
            {
                self.spawn_pull_request_inbox_refresh(key, false, cx);
            } else if mode == PullRequestInboxMode::Open
                && self.pull_request_inbox.pagination.has_open_sections()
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
            self.set_selected_pull_request(None, cx);
            self.inbox_ui
                .list_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
        }
        self.ensure_sync_loop(cx);
        if refresh_intent != PullRequestInboxRefreshIntent::LightRefresh {
            self.record_selected_repository(repo.clone(), cx);
        }
        self.pull_request_inbox.start_loading();

        if refresh_intent.resets_detail_state() {
            self.update_detail(cx, |detail, cx| detail.reset_for_inbox_reload(cx));
        }

        self.set_status(pull_request_inbox_loading_status(&repo, mode), cx);

        self.spawn_pull_request_inbox_refresh(key, refresh_intent.force_enrichment(), cx);
    }

    pub(in crate::workspace) fn spawn_pull_request_inbox_refresh(
        &mut self,
        key: PullRequestInboxCacheKey,
        force_enrichment: bool,
        cx: &mut Context<Self>,
    ) {
        let sections = self.pull_request_inbox_layout().sections;
        self.spawn_inbox_refresh(key, sections, force_enrichment, cx);
    }

    fn spawn_inbox_refresh(
        &mut self,
        key: PullRequestInboxCacheKey,
        sections: InboxSections,
        force_enrichment: bool,
        cx: &mut Context<Self>,
    ) {
        let repo = key.repository().clone();
        let mode = key.mode();
        let tracks_sync = mode != PullRequestInboxMode::Open
            || sections == self.pull_request_inbox_layout().sections;
        self.pull_request_inbox.start_loading();
        if tracks_sync {
            self.mark_sync_attempt(mode.active_sync_target());
        }
        let github_api = self.github_api_for_request();
        let store = tracks_sync.then(|| self.cache_store()).flatten();
        let previous_pull_requests = self.pull_request_inbox.pull_requests.clone();
        let filter_query = key.filter_query.clone();

        let task = self.spawn_in_session(
            "failed to update pull request inbox state",
            {
                let previous_pull_requests = previous_pull_requests.clone();
                async move {
                    let refresh = refresh_pull_request_inbox(
                        github_api.as_ref(),
                        PullRequestInboxRefreshRequest {
                            store: store.as_ref(),
                            repository: &repo,
                            mode,
                            sections,
                            filter_query: &filter_query,
                            page_cursor: None,
                            previous_pull_requests: &previous_pull_requests,
                            force_enrichment,
                        },
                    )
                    .await;
                    let cache_result =
                        cache_pull_request_inbox_refresh(store.as_ref(), &repo, mode, &refresh)
                            .await;
                    (refresh, cache_result)
                }
            },
            move |view, (refresh, cache_result), cx| {
                view.apply_inbox_refresh_result(
                    InboxRefreshContext {
                        key,
                        sections,
                        tracks_sync,
                        previous_pull_requests,
                    },
                    refresh,
                    cache_result,
                    cx,
                );
            },
            cx,
        );
        self.tasks.set_pull_request_list_task(task);
    }

    fn apply_inbox_refresh_result(
        &mut self,
        context: InboxRefreshContext,
        refresh: Result<PullRequestInboxRefresh, GitHubError>,
        cache_result: Result<(), StorageError>,
        cx: &mut Context<Self>,
    ) {
        let InboxRefreshContext {
            key,
            sections,
            tracks_sync,
            previous_pull_requests,
        } = context;
        let repo = key.repository().clone();
        let mode = key.mode();
        if self.current_pull_request_inbox_key().as_ref() != Some(&key) {
            return;
        }

        self.pull_request_inbox.load.succeed();
        if let Err(error) = cache_result {
            self.repository_state.set_error(error.to_string());
        }
        if tracks_sync {
            if refresh.is_ok() {
                self.mark_sync_success(mode.active_sync_target());
            } else {
                self.mark_sync_failure(mode.active_sync_target());
            }
        }

        match refresh {
            Ok(PullRequestInboxRefresh::Open(pages)) => {
                self.apply_open_inbox_refresh(&key, sections, pages, cx);
                let events = detect_pull_request_changes(
                    &previous_pull_requests,
                    &self.pull_request_inbox.pull_requests,
                );
                self.handle_pull_request_change_events(events, cx);
            }
            Ok(PullRequestInboxRefresh::NotModified) => {
                self.account.inbox_cache.clear_row_enrichment_attempts();
                self.set_status(
                    format!(
                        "{} from {} unchanged",
                        inbox_mode_status_label(mode),
                        repo.full_name()
                    ),
                    cx,
                );
            }
            Ok(PullRequestInboxRefresh::Modified {
                pull_requests,
                page_info,
                enrichment_error,
            }) => {
                let count = pull_requests.len();
                let status = pull_request_inbox_loaded_status(&repo, mode, count, &page_info);
                let change_events =
                    detect_pull_request_changes(&previous_pull_requests, &pull_requests);
                self.apply_loaded_pull_request_inbox(
                    repo.clone(),
                    mode,
                    pull_requests,
                    page_info,
                    true,
                    cx,
                );
                if enrichment_error.is_none() {
                    self.account
                        .inbox_cache
                        .mark_rows_enriched(&key, &self.pull_request_inbox.pull_requests);
                }
                self.set_status(
                    enrichment_error
                        .map(|error| format!("{status}; rich refresh failed: {error}"))
                        .unwrap_or(status),
                    cx,
                );
                self.handle_pull_request_change_events(change_events, cx);
            }
            Err(error) => {
                let mut status = pull_request_inbox_failed_status(&repo, mode);
                if mode != PullRequestInboxMode::Open || !self.has_selected_pull_request() {
                    self.update_detail(cx, |detail, _| detail.clear_detail_loaded_state());
                }

                self.pull_request_inbox.load.fail(error.to_string());
                if !self.pull_request_inbox.pull_requests.is_empty() {
                    status = format!("{status}; showing existing data");
                } else {
                    self.clear_selected_pull_request(cx);
                    self.inbox_ui
                        .list_scroll
                        .scroll_to_item(0, ScrollStrategy::Top);
                }
                self.set_status(status, cx);
            }
        }

        if mode == PullRequestInboxMode::Open {
            self.refresh_newly_visible_open_sections(cx);
        }
    }

    fn apply_open_inbox_refresh(
        &mut self,
        key: &PullRequestInboxCacheKey,
        sections: InboxSections,
        pages: OpenPullRequestSections,
        cx: &mut Context<Self>,
    ) {
        self.pull_request_inbox
            .install_open_sections(pages, sections);
        self.pull_request_inbox
            .show_open_sections(self.pull_request_inbox_layout().sections);
        let pending = self.take_pending_pull_request(key.repository());
        let had_pending = pending.is_some();
        let selection = selection_after_refresh(SelectionCandidates {
            pending,
            refreshed_row: self.refreshed_selected_pull_request(),
            previous: self.selected_pull_request(cx),
            keep_previous: true,
            first_row: self
                .visible_pull_request_indices()
                .first()
                .and_then(|first| self.pull_request_inbox.pull_requests.get(*first)),
        });
        self.set_selected_pull_request(selection.pull_request, cx);
        self.account
            .inbox_cache
            .mark_rows_enriched(key, &self.pull_request_inbox.pull_requests);
        if (had_pending || selection.changed) && self.has_selected_pull_request() {
            self.clear_selected_pull_request_detail_state(cx);
            self.load_selected_pull_request(cx);
        } else {
            self.cache_current_pull_request_inbox_snapshot(cx);
        }
        let info = self.pull_request_inbox.page_info();
        self.set_status(
            pull_request_inbox_loaded_status(
                key.repository(),
                key.mode(),
                self.pull_request_inbox.page_row_indices().count(),
                info,
            ),
            cx,
        );
        self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);
    }

    fn apply_loaded_pull_request_inbox(
        &mut self,
        repo: RepoId,
        mode: PullRequestInboxMode,
        pull_requests: Vec<PullRequest>,
        page_info: PullRequestInboxPageInfo,
        load_selected_detail: bool,
        cx: &mut Context<Self>,
    ) {
        let previous_pull_request = self.selected_pull_request(cx).cloned();
        let keep_previous_selection =
            self.pull_request_inbox.pagination.current_page() == 1 || self.is_pull_request_open();
        let previous_key = self.current_pull_request_inbox_key();
        let mut key = PullRequestInboxCacheKey::new(repo.clone(), mode);
        key.filter_query = self.inbox_ui.filters.github_search_query();
        let same_inbox = previous_key
            .as_ref()
            .is_some_and(|previous_key| previous_key == &key);

        self.pull_request_inbox.set_mode(mode);
        self.account.inbox_cache.clear_row_enrichment_attempts();
        self.pull_request_inbox.pull_requests = pull_requests;
        let pending = self.take_pending_pull_request(&repo);
        self.set_configured_repository(repo, cx);
        self.pull_request_inbox.set_page_info(page_info.clone());
        self.update_pull_request_inbox_count(key, &page_info);

        let selection = selection_after_refresh(SelectionCandidates {
            pending,
            refreshed_row: self.refreshed_selected_pull_request(),
            previous: previous_pull_request.as_ref(),
            keep_previous: same_inbox
                && keep_previous_selection
                && !self.has_active_pull_request_filters(),
            first_row: self.pull_request_inbox.pull_requests.first(),
        });
        let detail_stale = !same_inbox || selection.changed;
        self.set_selected_pull_request(selection.pull_request, cx);

        if detail_stale {
            self.clear_selected_pull_request_detail_state(cx);
        }

        self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);

        if load_selected_detail && detail_stale {
            self.load_selected_pull_request(cx);
        } else {
            self.cache_current_pull_request_inbox_snapshot(cx);
        }
    }

    /// The selected pull request with the data of its freshly loaded row, if it has one.
    fn refreshed_selected_pull_request(&self) -> Option<&PullRequest> {
        let index = self.selected_pull_request_index()?;
        self.pull_request_inbox.pull_requests.get(index)
    }

    pub(in crate::workspace::inbox) fn update_pull_request_inbox_count(
        &mut self,
        key: PullRequestInboxCacheKey,
        page_info: &PullRequestInboxPageInfo,
    ) {
        if let Some(total_count) = page_info.total_count {
            self.account.inbox_cache.insert_count(key, total_count);
        } else if !page_info.has_next_page() {
            self.account
                .inbox_cache
                .insert_count(key, self.pull_request_inbox.pull_requests.len());
        }
    }
}

/// The pull requests competing for the selection after an inbox refresh, in precedence order.
struct SelectionCandidates<'a> {
    /// Opened from another repository while its inbox was loading.
    pending: Option<PullRequest>,
    /// The freshly loaded row of the previous selection.
    refreshed_row: Option<&'a PullRequest>,
    previous: Option<&'a PullRequest>,
    /// A pull request opened from search, a link or a notification is not one of the inbox
    /// rows; keeping it leaves it open while it is being read.
    keep_previous: bool,
    first_row: Option<&'a PullRequest>,
}

struct SelectionAfterRefresh {
    pull_request: Option<PullRequest>,
    /// Whether the selection moved to another pull request or to another head commit.
    changed: bool,
}

fn selection_after_refresh(candidates: SelectionCandidates<'_>) -> SelectionAfterRefresh {
    let SelectionCandidates {
        pending,
        refreshed_row,
        previous,
        keep_previous,
        first_row,
    } = candidates;
    let pull_request = pending.or_else(|| {
        refreshed_row
            .or(previous.filter(|_| keep_previous))
            .or(first_row)
            .cloned()
    });
    let changed = !previous.is_some_and(|previous| {
        pull_request.as_ref().is_some_and(|selected| {
            selected.number == previous.number && selected.head_sha == previous.head_sha
        })
    });
    SelectionAfterRefresh {
        pull_request,
        changed,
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
    use harbor_domain::test_fixtures::pull_request_numbered;
    use harbor_github::PullRequestPageCursor;

    use super::*;

    fn candidates<'a>(
        previous: Option<&'a PullRequest>,
        first_row: Option<&'a PullRequest>,
    ) -> SelectionCandidates<'a> {
        SelectionCandidates {
            pending: None,
            refreshed_row: None,
            previous,
            keep_previous: true,
            first_row,
        }
    }

    #[test]
    fn selection_after_refresh_prefers_pending_then_refreshed_row() {
        let previous = pull_request_numbered(1);
        let mut refreshed = pull_request_numbered(1);
        refreshed.title = "Refreshed".to_string();
        let first = pull_request_numbered(2);
        let pending = pull_request_numbered(3);

        let selection = selection_after_refresh(SelectionCandidates {
            refreshed_row: Some(&refreshed),
            ..candidates(Some(&previous), Some(&first))
        });
        assert_eq!(selection.pull_request.as_ref(), Some(&refreshed));
        assert!(!selection.changed);

        let selection = selection_after_refresh(SelectionCandidates {
            pending: Some(pending.clone()),
            refreshed_row: Some(&refreshed),
            ..candidates(Some(&previous), Some(&first))
        });
        assert_eq!(selection.pull_request, Some(pending));
        assert!(selection.changed);
    }

    #[test]
    fn selection_after_refresh_reports_a_new_head_commit() {
        let previous = pull_request_numbered(1);
        let mut refreshed = pull_request_numbered(1);
        refreshed.head_sha = "new-head".to_string();

        let selection = selection_after_refresh(SelectionCandidates {
            refreshed_row: Some(&refreshed),
            ..candidates(Some(&previous), None)
        });

        assert_eq!(selection.pull_request, Some(refreshed));
        assert!(selection.changed);
    }

    #[test]
    fn selection_after_refresh_keeps_a_rowless_selection_only_when_asked() {
        let previous = pull_request_numbered(1);
        let first = pull_request_numbered(2);

        let kept = selection_after_refresh(candidates(Some(&previous), Some(&first)));
        assert_eq!(kept.pull_request.as_ref(), Some(&previous));
        assert!(!kept.changed);

        let replaced = selection_after_refresh(SelectionCandidates {
            keep_previous: false,
            ..candidates(Some(&previous), Some(&first))
        });
        assert_eq!(replaced.pull_request, Some(first));
        assert!(replaced.changed);
    }

    #[test]
    fn selection_after_refresh_falls_back_to_the_first_row() {
        let first = pull_request_numbered(2);

        let selection = selection_after_refresh(candidates(None, Some(&first)));
        assert_eq!(selection.pull_request, Some(first));
        assert!(selection.changed);

        let empty = selection_after_refresh(candidates(None, None));
        assert_eq!(empty.pull_request, None);
        assert!(empty.changed);
    }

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
