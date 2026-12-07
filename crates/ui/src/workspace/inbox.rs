use gpui::{AppContext, Context, ScrollStrategy};
use harbor_domain::{PullRequest, RepoId};
use harbor_sync::{
    PullRequestInboxPageInfo, PullRequestInboxRefresh, PullRequestInboxRefreshIntent,
    PullRequestInboxRefreshRequest, cache_pull_request_inbox_refresh, detect_pull_request_changes,
    refresh_pull_request_inbox,
};

use crate::workspace::{
    AppView, PullRequestInboxCacheKey, PullRequestInboxMode, async_updates::AppViewAsyncUpdateExt,
};

mod filters;
pub(crate) use filters::PullRequestInboxListRow;
mod load_more;
mod prefetch_counts;
mod prefetch_visible_rows;
mod search;

impl AppView {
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

    pub(crate) fn refresh_pull_requests_light(&mut self, repo: RepoId, cx: &mut Context<Self>) {
        self.load_repository_pull_requests(
            repo,
            self.pull_request_inbox.mode(),
            PullRequestInboxRefreshIntent::LightRefresh,
            cx,
        );
    }

    pub(crate) fn reload_pull_request_inbox(&mut self, cx: &mut Context<Self>) {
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
            self.show_github_sign_in_required();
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

        self.cache_current_pull_request_inbox_snapshot();
        self.repository_actions_state
            .reset_for_repository(repo.clone());
        if !same_repository {
            self.tasks.cancel_repository_actions_tasks();
            self.panel_list_state
                .action_workflows
                .scroll_to(gpui::ListOffset {
                    item_ix: 0,
                    offset_in_item: gpui::px(0.0),
                });
            self.panel_list_state
                .action_runs
                .scroll_to(gpui::ListOffset {
                    item_ix: 0,
                    offset_in_item: gpui::px(0.0),
                });
        }

        if !same_inbox {
            self.reset_pull_request_filters();
        }

        if refresh_intent.prefetches_counts() {
            self.prefetch_pull_request_inbox_counts(repo.clone(), cx);
        }

        if refresh_intent.uses_cache() && self.restore_pull_request_inbox_snapshot(key.clone(), cx)
        {
            self.record_selected_repository(repo.clone(), cx);
            if refresh_intent.refreshes_restored_snapshot() {
                self.spawn_pull_request_inbox_refresh(repo, mode, key, false, cx);
            }
            return;
        }

        self.repository_state.select_repository(repo.clone());
        self.pull_request_inbox.set_mode(mode);
        if !same_inbox {
            self.pull_request_inbox.clear_rows();
            self.selection_state.reset_pull_request_index();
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
            self.clear_detail_errors();

            self.clear_action_errors();
            self.tasks.cancel_selected_pull_request_tasks();
            self.clear_review_data_state();
            self.clear_review_submission_errors();
            self.selected.changed_files.reset();
            self.clear_detail_loaded_state();

            self.sync_diff_list_items(cx);
        }

        self.status = pull_request_inbox_loading_status(&repo, mode);

        self.spawn_pull_request_inbox_refresh(
            repo,
            mode,
            key,
            refresh_intent.force_enrichment(),
            cx,
        );
    }

    pub(crate) fn spawn_pull_request_inbox_refresh(
        &mut self,
        repo: RepoId,
        mode: PullRequestInboxMode,
        key: PullRequestInboxCacheKey,
        force_enrichment: bool,
        cx: &mut Context<Self>,
    ) {
        let auth_generation = self.auth_generation;
        self.pull_request_inbox.start_loading();
        self.mark_sync_attempt(mode.active_sync_target());
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let previous_pull_requests = self.pull_request_inbox.pull_requests.clone();
        let filter_query = key.filter_query.clone();

        self.tasks
            .set_pull_request_list_task(cx.spawn(async move |this, cx| {
                let (refresh, cache_result) = cx
                    .background_spawn({
                        let repo = repo.clone();
                        let previous_pull_requests = previous_pull_requests.clone();
                        async move {
                            let refresh = refresh_pull_request_inbox(
                                github_api.as_ref(),
                                PullRequestInboxRefreshRequest {
                                    store: store.as_ref(),
                                    repository: &repo,
                                    mode,
                                    filter_query: &filter_query,
                                    page_cursor: None,
                                    previous_pull_requests: &previous_pull_requests,
                                    force_enrichment,
                                },
                            )
                            .await;
                            let cache_result = cache_pull_request_inbox_refresh(
                                store.as_ref(),
                                &repo,
                                mode,
                                &refresh,
                            )
                            .await;
                            (refresh, cache_result)
                        }
                    })
                    .await;

                this.update_in_session_or_log(
                    cx,
                    auth_generation,
                    "failed to update pull request inbox state",
                    move |view, cx| {
                        if view.current_pull_request_inbox_key().as_ref() != Some(&key) {
                            return;
                        }

                        view.pull_request_inbox.load.succeed();
                        if let Err(error) = cache_result {
                            view.repository_state.set_error(error.to_string());
                        }

                        match refresh {
                            Ok(PullRequestInboxRefresh::NotModified) => {
                                view.mark_sync_success(mode.active_sync_target());
                                view.account.inbox_cache.clear_row_enrichment_attempts();
                                view.status = format!(
                                    "{} from {} unchanged",
                                    mode.status_label(),
                                    repo.full_name()
                                );
                            }
                            Ok(PullRequestInboxRefresh::Modified {
                                pull_requests,
                                page_info,
                                enrichment_error,
                            }) => {
                                view.mark_sync_success(mode.active_sync_target());
                                view.pull_request_inbox.set_page_info(page_info.clone());
                                let count = pull_requests.len();
                                let status = pull_request_inbox_loaded_status(
                                    &repo, mode, count, &page_info,
                                );
                                let change_events = detect_pull_request_changes(
                                    &previous_pull_requests,
                                    &pull_requests,
                                );
                                view.apply_loaded_pull_request_inbox(
                                    repo.clone(),
                                    mode,
                                    pull_requests,
                                    page_info,
                                    true,
                                    cx,
                                );
                                if enrichment_error.is_none() {
                                    view.account.inbox_cache.mark_rows_enriched(
                                        &key,
                                        &view.pull_request_inbox.pull_requests,
                                    );
                                }
                                view.status = enrichment_error
                                    .map(|error| format!("{status}; rich refresh failed: {error}"))
                                    .unwrap_or(status);
                                view.handle_pull_request_change_events(change_events, cx);
                            }
                            Err(error) => {
                                view.mark_sync_failure(mode.active_sync_target());
                                let mut status = pull_request_inbox_failed_status(&repo, mode);
                                view.clear_detail_loaded_state();

                                view.pull_request_inbox.load.fail(error.to_string());
                                if !view.pull_request_inbox.pull_requests.is_empty() {
                                    status = format!("{status}; showing existing data");
                                } else {
                                    view.clear_selected_pull_request_detail_state();
                                    view.selection_state.reset_pull_request_index();
                                    view.inbox_ui
                                        .list_scroll
                                        .scroll_to_item(0, ScrollStrategy::Top);
                                }
                                view.status = status;
                            }
                        }

                        cx.notify();
                    },
                );
            }));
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
        let previous_pull_request = self.selected_pull_request().cloned();
        let previous_selected = previous_pull_request
            .as_ref()
            .map(|pull_request| (pull_request.number, pull_request.head_sha.clone()));
        let previous_key = self.current_pull_request_inbox_key();
        let mut key = PullRequestInboxCacheKey::new(repo.clone(), mode);
        key.filter_query = self.inbox_ui.filters.github_search_query();
        let same_inbox = previous_key
            .as_ref()
            .is_some_and(|previous_key| previous_key == &key);

        self.pull_request_inbox.set_mode(mode);
        self.account.inbox_cache.clear_row_enrichment_attempts();
        self.pull_request_inbox.pull_requests = pull_requests;
        let pending_index = self.take_pending_pull_request(&repo);
        self.repository_state.select_repository(repo);
        self.pull_request_inbox.set_page_info(page_info.clone());
        self.update_pull_request_inbox_count(key, &page_info);

        let selected_pr = pending_index
            .or_else(|| {
                previous_selected.as_ref().and_then(|(number, _)| {
                    self.pull_request_inbox
                        .pull_requests
                        .iter()
                        .position(|pull_request| pull_request.number == *number)
                })
            })
            .or_else(|| {
                // A pull request opened from search, a link or a notification is not one of
                // the inbox rows, so a refresh would otherwise swap it for the first row while
                // it is being read.
                let selected = previous_pull_request
                    .filter(|_| same_inbox && !self.has_active_pull_request_filters())?;
                self.pull_request_inbox.pull_requests.push(selected);
                Some(self.pull_request_inbox.pull_requests.len() - 1)
            })
            .unwrap_or(0);
        self.selection_state
            .restore_pull_request_index(selected_pr, self.pull_request_inbox.pull_requests.len());

        let selected_head_unchanged =
            previous_selected
                .as_ref()
                .is_some_and(|(number, previous_head_sha)| {
                    self.selected_pull_request().is_some_and(|pull_request| {
                        pull_request.number == *number
                            && pull_request.head_sha == *previous_head_sha
                    })
                });

        if !same_inbox || !selected_head_unchanged {
            self.clear_selected_pull_request_detail_state();
        }

        self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);

        if load_selected_detail && (!same_inbox || !selected_head_unchanged) {
            self.load_selected_pull_request(cx);
        } else {
            self.cache_current_pull_request_inbox_snapshot();
        }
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

pub(super) fn pull_request_inbox_loading_status(
    repository: &RepoId,
    mode: PullRequestInboxMode,
) -> String {
    format!(
        "Loading {} from {}",
        mode.status_label(),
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
            mode.status_label(),
            repository.full_name()
        ),
        _ if page_info.has_next_page() => format!(
            "Loaded first {count} {} from {}",
            mode.status_label(),
            repository.full_name()
        ),
        _ => format!(
            "Loaded {count} {} from {}",
            mode.status_label(),
            repository.full_name()
        ),
    }
}

pub(super) fn pull_request_inbox_loaded_more_status(
    repository: &RepoId,
    mode: PullRequestInboxMode,
    appended_count: usize,
    loaded_count: usize,
    page_info: &PullRequestInboxPageInfo,
) -> String {
    match page_info.total_count {
        Some(total_count) => format!(
            "Loaded {appended_count} more {}; showing {loaded_count} of {total_count} from {}",
            mode.status_label(),
            repository.full_name()
        ),
        None => format!(
            "Loaded {appended_count} more {}; showing {loaded_count} from {}",
            mode.status_label(),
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
        mode.status_label(),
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
            sections: None,
        };
        let paged_without_total = PullRequestInboxPageInfo {
            total_count: None,
            next_cursor: Some(PullRequestPageCursor::RestPage(2)),
            sections: None,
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
            pull_request_inbox_loaded_more_status(&repository, mode, 2, 12, &partial_page),
            "Loaded 2 more open pull requests; showing 12 of 12 from acme/app"
        );
        assert_eq!(
            pull_request_inbox_failed_status(&repository, mode),
            "Failed to load open pull requests from acme/app"
        );
    }
}
