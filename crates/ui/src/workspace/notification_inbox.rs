use gpui::{AppContext, Context};
use harbor_domain::notifications::{NotificationSubject, NotificationThreadAction};
use harbor_sync::SyncTarget;

use crate::workspace::{
    AppView, async_updates::AppViewAsyncUpdateExt, notifications::NotificationPullRequest,
};

impl AppView {
    /// Off sends no notification requests to GitHub at all, to save rate limit.
    pub(crate) fn notification_checks_enabled(&self) -> bool {
        self.preferences
            .value
            .notifications
            .check_interval
            .duration()
            .is_some()
    }

    /// Cancels requests in flight and drops what earlier checks loaded, so the bell and the
    /// Dock badge don't keep showing stale counts.
    pub(crate) fn stop_notification_checks(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.account.notification_state;
        state.involved_check_task = None;
        state.inbox_refresh_task = None;
        state.inbox_threads = None;
        state.involved_pull_requests = None;
        state.review_request_count = None;
        state.notification_inbox_validator = None;
        // Turning checks back on starts from a fresh baseline instead of a burst of old changes.
        state.mentions_baseline_set = false;
        self.sync_runtime
            .clear_target(SyncTarget::InvolvedPullRequests);
        self.sync_dock_badge(cx);
    }

    /// Re-reads the inbox when the panel opens; unchanged inboxes answer 304 for free.
    pub(crate) fn refresh_notification_inbox(&mut self, cx: &mut Context<Self>) {
        let state = &self.account.notification_state;
        if state.notification_inbox_unavailable
            || !self.notification_checks_enabled()
            || !self.github_api.has_auth()
        {
            return;
        }
        let validator = state.notification_inbox_validator.clone();
        let github_api = self.github_api_for_request();
        let auth_generation = self.auth_generation;
        self.account.notification_state.inbox_refresh_task =
            Some(cx.spawn(async move |this, cx| {
                let inbox = cx
                    .background_spawn(async move { github_api.list_notifications(validator).await })
                    .await;
                this.update_in_session_or_log(
                    cx,
                    auth_generation,
                    "failed to refresh the notification inbox",
                    move |view, cx| view.apply_notification_inbox(inbox, cx),
                );
            }));
    }

    pub(crate) fn unread_notification_count(&self) -> usize {
        self.account
            .notification_state
            .inbox_threads
            .iter()
            .flatten()
            .filter(|thread| thread.unread)
            .count()
    }

    pub(crate) fn set_notification_inbox_show_all(
        &mut self,
        show_all: bool,
        cx: &mut Context<Self>,
    ) {
        self.account.notification_state.inbox_show_all = show_all;
        cx.notify();
    }

    /// Updates the list right away and reloads it from GitHub if the change fails.
    pub(crate) fn update_notification_thread(
        &mut self,
        thread_id: String,
        action: NotificationThreadAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(threads) = self.account.notification_state.inbox_threads.as_mut() {
            match action {
                NotificationThreadAction::MarkDone => {
                    threads.retain(|thread| thread.id != thread_id);
                }
                NotificationThreadAction::MarkRead | NotificationThreadAction::Unsubscribe => {
                    if let Some(thread) = threads.iter_mut().find(|thread| thread.id == thread_id) {
                        thread.unread = false;
                    }
                }
            }
        }
        cx.notify();

        let github_api = self.github_api_for_request();
        let auth_generation = self.auth_generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    github_api
                        .update_notification_thread(&thread_id, action)
                        .await?;
                    // Unsubscribing leaves the thread unread on GitHub, which would bring it back.
                    if action == NotificationThreadAction::Unsubscribe {
                        github_api
                            .update_notification_thread(
                                &thread_id,
                                NotificationThreadAction::MarkRead,
                            )
                            .await?;
                    }
                    Ok::<_, harbor_github::GitHubError>(())
                })
                .await;
            this.update_in_session_or_log(
                cx,
                auth_generation,
                "failed to update a notification",
                move |view, cx| view.finish_notification_update(result, action_label(action), cx),
            );
        })
        .detach();
    }

    pub(crate) fn mark_all_notifications_read(&mut self, cx: &mut Context<Self>) {
        for thread in self
            .account
            .notification_state
            .inbox_threads
            .iter_mut()
            .flatten()
        {
            thread.unread = false;
        }
        cx.notify();

        let github_api = self.github_api_for_request();
        let auth_generation = self.auth_generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { github_api.mark_all_notifications_read().await })
                .await;
            this.update_in_session_or_log(
                cx,
                auth_generation,
                "failed to mark notifications as read",
                move |view, cx| {
                    view.finish_notification_update(result, "mark notifications as read", cx)
                },
            );
        })
        .detach();
    }

    fn finish_notification_update(
        &mut self,
        result: harbor_github::Result<()>,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = result {
            self.report_error(format!("Failed to {label}: {error}"), cx);
            self.account.notification_state.notification_inbox_validator = None;
            self.refresh_notification_inbox(cx);
        }
    }

    /// Marks the thread as read and opens it: pull requests in Harbor, anything else on GitHub.
    pub(crate) fn open_notification_thread(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        let Some(thread) = self
            .account
            .notification_state
            .inbox_threads
            .iter()
            .flatten()
            .find(|thread| thread.id == thread_id)
            .cloned()
        else {
            return;
        };
        if thread.unread {
            self.update_notification_thread(
                thread.id.clone(),
                NotificationThreadAction::MarkRead,
                cx,
            );
        }
        match thread.subject {
            NotificationSubject::PullRequest(number) => self.open_pull_request_target(
                NotificationPullRequest {
                    repo: thread.repo,
                    number,
                    failed_checks: false,
                },
                false,
                cx,
            ),
            NotificationSubject::Issue(_) | NotificationSubject::Other => {
                cx.open_url(&thread.html_url());
            }
        }
    }
}

fn action_label(action: NotificationThreadAction) -> &'static str {
    match action {
        NotificationThreadAction::MarkRead => "mark the notification as read",
        NotificationThreadAction::MarkDone => "mark the notification as done",
        NotificationThreadAction::Unsubscribe => "unsubscribe from the thread",
    }
}
