use gpui::{AppContext, Context};
use harbor_sync::{
    PullRequestInboxRefresh, PullRequestInboxRefreshRequest, append_pull_request_page,
    refresh_pull_request_inbox,
};

use super::pull_request_inbox_loaded_more_status;
use crate::workspace::{AppView, async_updates::AppViewAsyncUpdateExt};

impl AppView {
    pub(in crate::workspace) fn load_more_pull_requests(&mut self, cx: &mut Context<Self>) {
        let auth_generation = self.auth_generation;
        if self.pull_request_inbox.load.is_loading()
            || self.pull_request_inbox.more_load.is_loading()
        {
            return;
        }

        let Some(repo) = self.repository_state.configured_repo_cloned() else {
            self.status =
                "Select a repository from the header before loading pull requests".to_string();
            cx.notify();
            return;
        };
        let Some(page_cursor) = self.pull_request_inbox.next_page_cursor() else {
            self.set_status(
                format!(
                    "All {} are loaded",
                    self.pull_request_inbox.mode().status_label()
                ),
                cx,
            );
            return;
        };

        let mode = self.pull_request_inbox.mode();
        let Some(key) = self.current_pull_request_inbox_key() else {
            return;
        };
        let filter_query = key.filter_query.clone();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let previous_pull_requests = self.pull_request_inbox.pull_requests.clone();

        self.pull_request_inbox.more_load.start();
        self.status = format!(
            "Loading more {} from {}",
            mode.status_label(),
            repo.full_name()
        );

        self.tasks
            .set_pull_request_list_task(cx.spawn(async move |this, cx| {
                let refresh = cx
                    .background_spawn({
                        let repo = repo.clone();
                        async move {
                            refresh_pull_request_inbox(
                                github_api.as_ref(),
                                PullRequestInboxRefreshRequest {
                                    store: store.as_ref(),
                                    repository: &repo,
                                    mode,
                                    filter_query: &filter_query,
                                    page_cursor: Some(page_cursor),
                                    previous_pull_requests: &previous_pull_requests,
                                    force_enrichment: false,
                                },
                            )
                            .await
                        }
                    })
                    .await;

                this.update_in_session_or_log(
                    cx,
                    auth_generation,
                    "failed to update additional pull request inbox rows",
                    move |view, cx| {
                        if view.current_pull_request_inbox_key().as_ref() != Some(&key) {
                            return;
                        }

                        match refresh {
                            Ok(PullRequestInboxRefresh::Modified {
                                pull_requests,
                                page_info,
                                enrichment_error,
                            }) => {
                                view.pull_request_inbox.more_load.succeed();
                                let page_info =
                                    page_info.continuing(view.pull_request_inbox.page_info());
                                if enrichment_error.is_none() {
                                    view.account
                                        .inbox_cache
                                        .mark_rows_enriched(&key, &pull_requests);
                                }
                                let appended_count = append_pull_request_page(
                                    &mut view.pull_request_inbox.pull_requests,
                                    pull_requests,
                                );
                                view.pull_request_inbox.set_page_info(page_info.clone());
                                view.update_pull_request_inbox_count(key, &page_info);
                                view.status = pull_request_inbox_loaded_more_status(
                                    &repo,
                                    mode,
                                    appended_count,
                                    view.pull_request_inbox.pull_requests.len(),
                                    &page_info,
                                );
                                if let Some(error) = enrichment_error {
                                    view.status =
                                        format!("{}; rich refresh failed: {error}", view.status);
                                }
                                view.cache_current_pull_request_inbox_snapshot();
                            }
                            Ok(PullRequestInboxRefresh::NotModified) => {
                                view.pull_request_inbox.more_load.succeed();
                                view.status = format!(
                                    "{} from {} unchanged",
                                    mode.status_label(),
                                    repo.full_name()
                                );
                            }
                            Err(error) => {
                                view.pull_request_inbox.more_load.fail(error.to_string());
                                view.status = format!(
                                    "Failed to load more {} from {}",
                                    mode.status_label(),
                                    repo.full_name()
                                );
                            }
                        }

                        cx.notify();
                    },
                );
            }));
    }
}
