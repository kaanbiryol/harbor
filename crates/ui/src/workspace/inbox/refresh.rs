use std::sync::Arc;

use chrono::{DateTime, Utc};
use gpui::{Context, ScrollStrategy};
use harbor_domain::{PullRequest, preferences::InboxSections};
use harbor_github::{GitHubError, OpenPullRequestSections};
use harbor_sync::{
    PullRequestInboxPageInfo, PullRequestInboxRefresh, PullRequestInboxRefreshRequest,
    detect_pull_request_changes, refresh_pull_request_inbox,
};

use super::{
    inbox_mode_status_label, pull_request_inbox_failed_status, pull_request_inbox_loaded_status,
};
use crate::workspace::{AppView, PullRequestInboxCacheKey, PullRequestInboxMode, SelectionChange};

struct InboxRefreshContext {
    key: PullRequestInboxCacheKey,
    sections: InboxSections,
    tracks_sync: bool,
    previous_pull_requests: Arc<[PullRequest]>,
    /// When the rows being replaced were loaded, which decides what counts as new.
    previous_checked_at: Option<DateTime<Utc>>,
}

impl AppView {
    pub(in crate::workspace) fn spawn_pull_request_inbox_refresh(
        &mut self,
        key: PullRequestInboxCacheKey,
        cx: &mut Context<Self>,
    ) {
        let sections = self.pull_request_inbox_layout().sections;
        self.spawn_inbox_refresh(key, sections, cx);
    }

    pub(super) fn spawn_inbox_refresh(
        &mut self,
        key: PullRequestInboxCacheKey,
        sections: InboxSections,
        cx: &mut Context<Self>,
    ) {
        let repo = key.repository().clone();
        let mode = key.mode();
        let tracks_sync = mode != PullRequestInboxMode::Open
            || sections == self.pull_request_inbox_layout().sections;
        self.cancel_pull_request_list_task();
        let previous_checked_at = self
            .sync_runtime
            .last_successful_fetch_at(mode.active_sync_target());
        self.pull_request_inbox.start_loading();
        if tracks_sync {
            self.mark_sync_attempt(mode.active_sync_target());
        }
        let github_api = self.github_api_for_request();
        let store = tracks_sync.then(|| self.cache_store()).flatten();
        let previous_pull_requests: Arc<[PullRequest]> =
            self.pull_request_inbox.pull_requests.as_slice().into();
        let filter_query = key.filter_query.clone();

        let task = self.spawn_in_session(
            "failed to update pull request inbox state",
            {
                let previous_pull_requests = previous_pull_requests.clone();
                async move {
                    refresh_pull_request_inbox(
                        github_api.as_ref(),
                        PullRequestInboxRefreshRequest {
                            store: store.as_ref(),
                            repository: &repo,
                            mode,
                            sections,
                            filter_query: &filter_query,
                            page_cursor: None,
                            previous_pull_requests: &previous_pull_requests,
                        },
                    )
                    .await
                }
            },
            move |view, refresh, cx| {
                view.apply_inbox_refresh_result(
                    InboxRefreshContext {
                        key,
                        sections,
                        tracks_sync,
                        previous_pull_requests,
                        previous_checked_at,
                    },
                    refresh,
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
        cx: &mut Context<Self>,
    ) {
        let InboxRefreshContext {
            key,
            sections,
            tracks_sync,
            previous_pull_requests,
            previous_checked_at,
        } = context;
        let repo = key.repository().clone();
        let mode = key.mode();
        if self.current_pull_request_inbox_key().as_ref() != Some(&key) {
            if tracks_sync {
                self.sync_runtime.mark_cancelled(mode.active_sync_target());
            }
            return;
        }

        self.pull_request_inbox.load.succeed();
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
                    previous_checked_at,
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
                let change_events = detect_pull_request_changes(
                    &previous_pull_requests,
                    &pull_requests,
                    previous_checked_at,
                );
                self.apply_loaded_pull_request_inbox(&key, pull_requests, page_info, cx);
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
                self.pull_request_inbox.load.fail(error.to_string());
                if !self.pull_request_inbox.pull_requests.is_empty() {
                    status = format!("{status}; showing existing data");
                } else {
                    // A pull request opened from search, a link or a notification stays open,
                    // as on a successful refresh.
                    if !self.is_pull_request_open() {
                        self.change_selection(SelectionChange::Clear, cx);
                    }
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
        let reload_detail = (had_pending || selection.changed) && selection.pull_request.is_some();
        self.account
            .inbox_cache
            .mark_rows_enriched(key, &self.pull_request_inbox.pull_requests);
        self.finish_inbox_refresh(selection.pull_request, reload_detail, cx);
        if had_pending {
            self.pull_request_inbox.set_visible(false);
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
    }

    /// Installs the first page of an inbox. `key` is the current inbox, which
    /// `apply_inbox_refresh_result` checked.
    fn apply_loaded_pull_request_inbox(
        &mut self,
        key: &PullRequestInboxCacheKey,
        pull_requests: Vec<PullRequest>,
        page_info: PullRequestInboxPageInfo,
        cx: &mut Context<Self>,
    ) {
        // An open pull request stays open whether or not the refreshed rows include it.
        let keep_previous = self.is_pull_request_open()
            || (self.pull_request_inbox.pagination.current_page() == 1
                && !self.has_active_pull_request_filters());

        self.account.inbox_cache.clear_row_enrichment_attempts();
        self.pull_request_inbox
            .install_first_page(pull_requests, page_info.clone());
        let pending = self.take_pending_pull_request(key.repository());
        let had_pending = pending.is_some();
        self.update_pull_request_inbox_count(key.clone(), &page_info);

        let selection = selection_after_refresh(SelectionCandidates {
            pending,
            refreshed_row: self.refreshed_selected_pull_request(),
            previous: self.selected_pull_request(cx),
            keep_previous,
            first_row: self.pull_request_inbox.pull_requests.first(),
        });
        self.finish_inbox_refresh(selection.pull_request, selection.changed, cx);
        if had_pending {
            self.pull_request_inbox.set_visible(false);
        }
    }

    /// Moves the selection to what a refresh left. `reload_detail` loads the selection
    /// fresh; otherwise the refreshed inbox is cached with the detail it already has.
    fn finish_inbox_refresh(
        &mut self,
        pull_request: Option<PullRequest>,
        reload_detail: bool,
        cx: &mut Context<Self>,
    ) {
        self.change_selection(SelectionChange::Keep(pull_request), cx);
        if reload_detail {
            self.clear_selected_pull_request_detail_state(cx);
            self.load_selected_pull_request(cx);
        } else {
            self.cache_current_pull_request_inbox_snapshot(cx);
        }
        self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);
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

#[cfg(test)]
mod tests {
    use harbor_domain::test_fixtures::pull_request_numbered;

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
}
