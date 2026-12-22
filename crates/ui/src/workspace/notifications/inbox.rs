mod render;

pub(crate) use render::notification_subject_icon;

use std::{future::Future, sync::Arc};

use gpui::{AppContext, Context, EventEmitter, Task};
use harbor_domain::notifications::{
    NotificationSubject, NotificationThread, NotificationThreadAction,
};
use harbor_github::GitHubApi;
use harbor_sync::{NotificationInboxFetch, NotificationInboxValidator, fetch_notification_inbox};

use crate::{
    async_updates::log_entity_update_error, workspace::notifications::NotificationPullRequest,
};

/// The viewer's GitHub notification inbox behind the title bar bell. Reading and triaging
/// notifications only rerenders this entity, not the workspace.
pub(crate) struct NotificationInbox {
    github_api: Arc<dyn GitHubApi>,
    /// Lets an unchanged inbox answer 304, which costs no rate limit.
    validator: NotificationInboxValidator,
    /// Some sign-ins, such as fine-grained tokens, cannot read the notification inbox.
    unavailable: bool,
    /// The most recent threads, newest first.
    threads: Option<Vec<NotificationThread>>,
    /// The panel lists only unread threads unless this is set.
    show_all: bool,
    refresh_task: Option<Task<()>>,
    // Bumped whenever loaded threads are dropped, so requests started before cannot restore them.
    generation: u64,
}

pub(crate) enum NotificationInboxEvent {
    /// GitHub returned new threads; the workspace posts mentions from them.
    ThreadsUpdated(Vec<NotificationThread>),
    OpenPullRequest(NotificationPullRequest),
    Failed(String),
}

impl EventEmitter<NotificationInboxEvent> for NotificationInbox {}

impl NotificationInbox {
    pub(crate) fn new(github_api: Arc<dyn GitHubApi>) -> Self {
        Self {
            github_api,
            validator: NotificationInboxValidator::default(),
            unavailable: false,
            threads: None,
            show_all: false,
            refresh_task: None,
            generation: 0,
        }
    }

    pub(crate) fn is_unavailable(&self) -> bool {
        self.unavailable
    }

    pub(crate) fn validator(&self) -> NotificationInboxValidator {
        self.validator.clone()
    }

    pub(crate) fn threads(&self) -> Option<&[NotificationThread]> {
        self.threads.as_deref()
    }

    pub(crate) fn unread_count(&self) -> usize {
        self.threads
            .iter()
            .flatten()
            .filter(|thread| thread.unread)
            .count()
    }

    /// Cancels the refresh in flight and drops loaded threads, so the bell doesn't keep
    /// showing stale counts.
    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.refresh_task = None;
        self.threads = None;
        self.validator = NotificationInboxValidator::default();
        cx.notify();
    }

    /// Forgets everything about the previous sign-in.
    pub(crate) fn reset(&mut self, cx: &mut Context<Self>) {
        self.clear(cx);
        self.unavailable = false;
        self.show_all = false;
    }

    pub(crate) fn apply_fetch(
        &mut self,
        fetch: harbor_github::Result<(NotificationInboxFetch, NotificationInboxValidator)>,
        cx: &mut Context<Self>,
    ) {
        match fetch {
            Ok((NotificationInboxFetch::Updated(threads), validator)) => {
                self.validator = validator;
                self.threads = Some(threads.clone());
                cx.emit(NotificationInboxEvent::ThreadsUpdated(threads));
                cx.notify();
            }
            Ok((NotificationInboxFetch::NotModified, validator)) => {
                self.validator = validator;
            }
            Ok((NotificationInboxFetch::Unavailable, validator)) => {
                self.validator = validator;
                self.unavailable = true;
                self.threads = None;
                cx.notify();
                tracing::info!("this sign-in cannot read GitHub notifications; mentions are off");
            }
            Err(error) => tracing::warn!(%error, "notification inbox check failed"),
        }
    }

    /// Re-reads the inbox when the panel opens; unchanged inboxes answer 304 for free.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.unavailable || !self.github_api.has_auth() {
            return;
        }
        let validator = self.validator.clone();
        let github_api = self.github_api_for_request();
        let generation = self.generation;
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let fetch = cx
                .background_spawn(
                    async move { fetch_notification_inbox(&*github_api, validator).await },
                )
                .await;
            if let Err(error) = this.update(cx, |inbox, cx| {
                if inbox.generation == generation {
                    inbox.apply_fetch(fetch, cx);
                }
            }) {
                log_entity_update_error("failed to refresh the notification inbox", error);
            }
        }));
    }

    pub(crate) fn set_show_all(&mut self, show_all: bool, cx: &mut Context<Self>) {
        self.show_all = show_all;
        cx.notify();
    }

    /// Updates the list right away and reloads it from GitHub if the change fails.
    pub(crate) fn update_thread(
        &mut self,
        thread_id: String,
        action: NotificationThreadAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(threads) = self.threads.as_mut() {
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
        self.spawn_update(
            async move {
                github_api
                    .update_notification_thread(&thread_id, action)
                    .await?;
                // Unsubscribing leaves the thread unread on GitHub, which would bring it back.
                if action == NotificationThreadAction::Unsubscribe {
                    github_api
                        .update_notification_thread(&thread_id, NotificationThreadAction::MarkRead)
                        .await?;
                }
                Ok(())
            },
            action_label(action),
            cx,
        );
    }

    pub(crate) fn mark_all_read(&mut self, cx: &mut Context<Self>) {
        let Some(last_read_at) = self
            .threads
            .iter()
            .flatten()
            .map(|thread| thread.updated_at)
            .max()
        else {
            return;
        };
        for thread in self.threads.iter_mut().flatten() {
            thread.unread = false;
        }
        cx.notify();

        let github_api = self.github_api_for_request();
        self.spawn_update(
            async move { github_api.mark_all_notifications_read(last_read_at).await },
            "mark notifications as read",
            cx,
        );
    }

    /// Marks the thread as read and opens it: pull requests in Harbor, anything else on GitHub.
    pub(crate) fn open_thread(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        let Some(thread) = self
            .threads
            .iter()
            .flatten()
            .find(|thread| thread.id == thread_id)
            .cloned()
        else {
            return;
        };
        if thread.unread {
            self.update_thread(thread.id.clone(), NotificationThreadAction::MarkRead, cx);
        }
        match thread.subject {
            NotificationSubject::PullRequest(number) => {
                cx.emit(NotificationInboxEvent::OpenPullRequest(
                    NotificationPullRequest {
                        repo: thread.repo,
                        number,
                        failed_checks: false,
                    },
                ));
            }
            NotificationSubject::Issue(_) | NotificationSubject::Other => {
                cx.open_url(&thread.html_url());
            }
        }
    }

    fn github_api_for_request(&self) -> Arc<dyn GitHubApi> {
        crate::async_updates::github_api_for_request(&self.github_api)
    }

    fn spawn_update(
        &self,
        work: impl Future<Output = harbor_github::Result<()>> + Send + 'static,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(work).await;
            if let Err(error) = this.update(cx, |inbox, cx| {
                if inbox.generation == generation {
                    inbox.finish_update(result, label, cx);
                }
            }) {
                log_entity_update_error("failed to update the notification inbox", error);
            }
        })
        .detach();
    }

    fn finish_update(
        &mut self,
        result: harbor_github::Result<()>,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = result {
            cx.emit(NotificationInboxEvent::Failed(format!(
                "Failed to {label}: {error}"
            )));
            self.validator = NotificationInboxValidator::default();
            self.refresh(cx);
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
