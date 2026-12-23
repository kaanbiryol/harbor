//! Keeps the list of pull requests the viewer is in the middle of up to date, on disk and with
//! GitHub. The detail view holds what resuming each of them needs.

mod switcher;

use std::time::Duration;

use chrono::Utc;
use gpui::{AppContext as _, Context, Task};
use harbor_domain::{
    PullRequest, PullRequestRef,
    in_progress::{InProgressList, SavedPullRequest},
};
use harbor_storage::AccountCache;
use harbor_sync::SyncTarget;

pub(crate) use switcher::InProgressSwitcher;

use crate::{async_updates::SessionUpdateExt, workspace::AppView};

const SAVE_DELAY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct InProgressState {
    pub(crate) list: InProgressList,
    /// What the database holds. `None` until it was read, and saving before that would replace
    /// it with a list that lacks its entries.
    saved: Option<Vec<SavedPullRequest>>,
    save_task: Option<Task<()>>,
}

impl InProgressState {
    #[cfg(test)]
    pub(crate) fn is_loaded(&self) -> bool {
        self.saved.is_some()
    }
}

impl AppView {
    /// Brings the list in line with the pull request on screen: it was opened, its files were
    /// viewed, or a draft was typed on it.
    pub(in crate::workspace) fn sync_in_progress(&mut self, cx: &mut Context<Self>) {
        let is_open = self.is_pull_request_open();
        let now = Utc::now();
        let detail = self.detail.read(cx);
        let list = &mut self.account.in_progress.list;
        let count = list.entries().len();
        let mut changed = false;

        if let Some(pull_request) = detail.selected_pull_request().filter(|_| is_open) {
            let reference = pull_request.reference();
            changed |= list.open(pull_request, now);
            if list.get(&reference).is_none() && detail.has_unsent_draft(&reference, cx) {
                list.work_on(pull_request, now);
            }
            if let Some(files) = detail.viewed_files() {
                changed |= list.set_viewed_files(&reference, files);
            }
        }
        list.tidy(now, |pull_request| {
            detail.has_unsent_draft(pull_request, cx)
        });

        if changed || list.entries().len() != count {
            cx.notify();
        }
        self.schedule_in_progress_save(cx);
    }

    pub(in crate::workspace) fn work_on_pull_request(
        &mut self,
        reference: &PullRequestRef,
        cx: &mut Context<Self>,
    ) {
        if let Some(pull_request) = self
            .detail
            .read(cx)
            .selected_pull_request()
            .filter(|pull_request| reference.refers_to(pull_request))
        {
            self.account
                .in_progress
                .list
                .work_on(pull_request, Utc::now());
            cx.notify();
        }
        self.sync_in_progress(cx);
    }

    pub(in crate::workspace) fn finish_pull_request_review(
        &mut self,
        reference: &PullRequestRef,
        cx: &mut Context<Self>,
    ) {
        self.account.in_progress.list.submit_review(reference);
        self.sync_in_progress(cx);
    }

    pub(in crate::workspace) fn load_in_progress(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.cache_store() else {
            return;
        };
        if self.account.in_progress.saved.is_some() {
            return;
        }
        self.spawn_in_session(
            "failed to restore the pull requests in progress",
            async move { store.load_in_progress().await },
            |view, result, cx| {
                let saved = result.unwrap_or_else(|error| {
                    view.report_error(
                        format!("Failed to restore the pull requests in progress: {error}"),
                        cx,
                    );
                    Vec::new()
                });
                let resumes = saved
                    .iter()
                    .map(|saved| (saved.entry.pull_request.reference(), saved.resume.clone()));
                view.detail
                    .update(cx, |detail, cx| detail.restore_resumes(resumes, cx));
                view.account
                    .in_progress
                    .list
                    .restore(saved.iter().map(|saved| saved.entry.clone()).collect());
                view.account.in_progress.saved = Some(saved);
                view.sync_in_progress(cx);
                view.run_scheduled_in_progress_sync(cx);
                cx.notify();
            },
            cx,
        )
        .detach();
    }

    fn schedule_in_progress_save(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.account.in_progress;
        if state.saved.is_none() || state.save_task.is_some() {
            return;
        }
        state.save_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SAVE_DELAY).await;
                let unsaved = this
                    .update_or_log(
                        cx,
                        "failed to read the pull requests in progress",
                        |view, cx| {
                            let unsaved = view.take_unsaved_in_progress(cx);
                            if unsaved.is_none() {
                                view.account.in_progress.save_task = None;
                            }
                            unsaved
                        },
                    )
                    .flatten();
                let Some((store, pull_requests)) = unsaved else {
                    return;
                };
                let result = cx
                    .background_spawn(async move { store.save_in_progress(&pull_requests).await })
                    .await;
                if let Err(error) = result {
                    this.update_or_log(cx, "failed to report a failed save", |view, cx| {
                        view.report_error(
                            format!("Failed to save the pull requests in progress: {error}"),
                            cx,
                        );
                    });
                }
            }
        }));
    }

    /// What the database lacks, which the caller has to save.
    pub(in crate::workspace) fn take_unsaved_in_progress(
        &mut self,
        cx: &Context<Self>,
    ) -> Option<(AccountCache, Vec<SavedPullRequest>)> {
        let store = self.cache_store()?;
        let detail = self.detail.read(cx);
        let state = &mut self.account.in_progress;
        let current = state
            .list
            .entries()
            .iter()
            .map(|entry| SavedPullRequest {
                resume: detail.resume_of(&entry.pull_request.reference(), cx),
                entry: entry.clone(),
            })
            .collect::<Vec<_>>();
        if state.saved.as_ref()? == &current {
            return None;
        }
        state.saved = Some(current.clone());
        Some((store, current))
    }

    /// The listed pull requests whose state only a refresh of the list brings in. The open one
    /// refreshes on its own.
    pub(in crate::workspace) fn refreshable_in_progress_node_ids(&self) -> Vec<String> {
        let is_open = self.is_pull_request_open();
        self.account
            .in_progress
            .list
            .rows()
            .into_iter()
            .map(|row| row.pull_request)
            .filter(|pull_request| !(is_open && self.is_selected_pull_request(pull_request)))
            .map(|pull_request| pull_request.node_id.clone())
            .filter(|node_id| !node_id.is_empty())
            .collect()
    }

    pub(in crate::workspace) fn refresh_in_progress(&mut self, cx: &mut Context<Self>) {
        let node_ids = self.refreshable_in_progress_node_ids();
        self.mark_sync_attempt(SyncTarget::InProgress);
        let github_api = self.github_api_for_request();
        self.spawn_in_session(
            "failed to update the pull requests in progress",
            async move { github_api.list_pull_requests_by_node_ids(&node_ids).await },
            |view, result, cx| match result {
                Ok(pull_requests) => {
                    view.mark_sync_success(SyncTarget::InProgress);
                    view.update_in_progress(&pull_requests, cx);
                }
                Err(error) => {
                    view.mark_sync_failure(SyncTarget::InProgress);
                    tracing::warn!(%error, "failed to refresh the pull requests in progress");
                }
            },
            cx,
        )
        .detach();
    }

    fn update_in_progress(&mut self, pull_requests: &[PullRequest], cx: &mut Context<Self>) {
        for pull_request in pull_requests {
            if self.account.in_progress.list.update(pull_request) {
                cx.notify();
            }
        }
        self.sync_in_progress(cx);
    }
}
