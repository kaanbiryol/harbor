mod content;
mod inbox;
mod state;

pub(crate) use content::{HarborNotification, NotificationPullRequest};
use content::{OPEN_ON_GITHUB_ACTION, VIEW_CHECKS_ACTION, mention_key, mention_notification};
pub(crate) use inbox::{NotificationInbox, NotificationInboxEvent, notification_subject_icon};
pub(crate) use state::{InvolvedPullRequests, NotificationState};

use chrono::{DateTime, Utc};
use harbor_domain::{MergeState, PullRequest, notifications::NotificationThread};
use harbor_sync::fetch_notification_inbox;
use harbor_sync::{
    PullRequestChangeEvent, PullRequestChangeKind, SyncTarget, detect_pull_request_changes,
};

use std::cell::Cell;

use gpui::{App, Context, Entity, Global, SystemNotification};

use crate::actions::PanelTab;
use crate::workspace::AppView;

/// Shows the number of pull requests awaiting the viewer's review on the app icon. GPUI has no
/// badge API, so the app installs the platform implementation as a global.
pub struct DockBadge {
    set_badge: Box<dyn Fn(Option<usize>)>,
    shown: Cell<Option<usize>>,
}

impl DockBadge {
    pub fn new(set_badge: impl Fn(Option<usize>) + 'static) -> Self {
        Self {
            set_badge: Box::new(set_badge),
            shown: Cell::new(None),
        }
    }

    fn show(&self, count: Option<usize>) {
        if self.shown.replace(count) != count {
            (self.set_badge)(count);
        }
    }
}

impl Global for DockBadge {}

impl AppView {
    /// Notifies about changes the open inbox shows since `previous_checked_at`, except for
    /// those the cross-repository check reports.
    pub(in crate::workspace) fn handle_inbox_change_events(
        &mut self,
        mut events: Vec<PullRequestChangeEvent>,
        previous_checked_at: Option<DateTime<Utc>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(since) = previous_checked_at {
            let state = &self.account.notification_state;
            events.retain(|event| {
                !state.reports_changes_since(&event.repo.pull_request(event.number), since)
            });
        }
        // Each inbox and filter keeps its own rows, so several can show the same change.
        self.notify_of_pull_request_changes(events, |_| true, cx);
    }

    /// `is_shared` tells which changes another list can report too, and so count only once.
    fn notify_of_pull_request_changes(
        &mut self,
        events: Vec<PullRequestChangeEvent>,
        is_shared: impl Fn(&PullRequestChangeEvent) -> bool,
        cx: &mut Context<Self>,
    ) {
        let preferences = &self.preferences.value.notifications;
        if !self.sync_runtime.is_background() || !preferences.enabled {
            return;
        }

        let dedupe = &mut self.account.notification_state.notification_dedupe;
        let events = events
            .into_iter()
            .filter(|event| {
                event.kind.enabled_by(preferences)
                    && (!is_shared(event) || dedupe.insert(event.dedupe_key()))
            })
            .collect::<Vec<_>>();
        let Some(mut notification) = HarborNotification::from_pull_request_changes(&events) else {
            return;
        };
        // The same change can happen again, such as checks that fail after a re-run.
        notification.tag = format!("{}@{}", notification.tag, Utc::now().timestamp_micros()).into();
        self.show_notification(notification, None, cx);
    }

    /// Marks mentions as seen even when no notification is shown, so they don't appear later.
    fn handle_notification_threads(
        &mut self,
        threads: Vec<NotificationThread>,
        notify: bool,
        cx: &mut Context<Self>,
    ) {
        let mentions = threads
            .into_iter()
            .filter(|thread| {
                thread.is_mention()
                    && self
                        .account
                        .notification_state
                        .notification_dedupe
                        .insert(mention_key(thread))
            })
            .collect::<Vec<_>>();
        let preferences = &self.preferences.value.notifications;
        if !notify
            || !self.sync_runtime.is_background()
            || !preferences.enabled
            || !preferences.mentions
        {
            return;
        }
        if let Some((notification, url)) = mention_notification(&mentions) {
            self.show_notification(notification, url, cx);
        }
    }

    fn show_notification(
        &mut self,
        notification: HarborNotification,
        url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(url) = url {
            self.account
                .notification_state
                .url_targets
                .insert(notification.tag.clone(), url);
        }
        let actions = notification
            .pull_request
            .as_ref()
            .map(NotificationPullRequest::actions)
            .unwrap_or_default();
        if let Some(pull_request) = notification.pull_request {
            self.account
                .notification_state
                .click_targets
                .insert(notification.tag.clone(), pull_request);
        }
        cx.show_system_notification(SystemNotification {
            tag: notification.tag,
            title: notification.summary.into(),
            body: notification.body.into(),
            actions,
        });
    }

    /// Watches pull requests in every repository, not only the open inbox, so notifications
    /// and the Dock badge cover everything the user is involved in.
    pub(in crate::workspace) fn check_involved_pull_requests(&mut self, cx: &mut Context<Self>) {
        let github_api = self.github_api_for_request();
        let checked_at = Utc::now();
        let notifications_enabled = self.preferences.value.notifications.enabled;
        let notification_inbox = self.notification_inbox.read(cx);
        let check_inbox = !notification_inbox.is_unavailable();
        let inbox_validator = notification_inbox.validator();
        self.mark_sync_attempt(SyncTarget::InvolvedPullRequests);
        let task = self.spawn_in_session(
            "failed to update involved pull requests",
            async move {
                let involved = if notifications_enabled {
                    Some(github_api.list_involved_pull_requests().await)
                } else {
                    None
                };
                let inbox = if check_inbox {
                    Some(fetch_notification_inbox(&*github_api, inbox_validator).await)
                } else {
                    None
                };
                (involved, github_api.count_review_requests().await, inbox)
            },
            move |view, (involved, review_requests, inbox), cx| {
                let mut failed = false;
                match review_requests {
                    Ok(count) => {
                        view.account.notification_state.review_request_count = Some(count);
                        view.sync_dock_badge(cx);
                    }
                    Err(error) => {
                        failed = true;
                        tracing::warn!(%error, "review request count failed");
                    }
                }
                match involved {
                    Some(Ok(pull_requests)) => {
                        view.apply_involved_pull_requests(pull_requests, checked_at, cx);
                    }
                    Some(Err(error)) => {
                        failed = true;
                        tracing::warn!(%error, "involved pull request check failed");
                    }
                    None => {}
                }
                if let Some(inbox) = inbox {
                    view.notification_inbox
                        .update(cx, |notification_inbox, cx| {
                            notification_inbox.apply_fetch(inbox, cx)
                        });
                }
                if failed {
                    view.mark_sync_failure(SyncTarget::InvolvedPullRequests);
                } else {
                    view.mark_sync_success(SyncTarget::InvolvedPullRequests);
                }
            },
            cx,
        );
        self.account.notification_state.involved_check_task = Some(task);
    }

    pub(in crate::workspace) fn on_notification_inbox_event(
        &mut self,
        _: Entity<NotificationInbox>,
        event: &NotificationInboxEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            NotificationInboxEvent::ThreadsUpdated(threads) => {
                let state = &mut self.account.notification_state;
                let notify = state.mentions_baseline_set;
                state.mentions_baseline_set = true;
                self.handle_notification_threads(threads.clone(), notify, cx);
            }
            NotificationInboxEvent::OpenPullRequest(target) => {
                self.open_pull_request_target(target.clone(), false, cx);
            }
            NotificationInboxEvent::Failed(message) => self.report_error(message.clone(), cx),
        }
    }

    /// Off sends no notification requests to GitHub at all, to save rate limit.
    pub(in crate::workspace) fn notification_checks_enabled(&self) -> bool {
        self.preferences
            .value
            .notifications
            .check_interval
            .duration()
            .is_some()
    }

    /// Cancels requests in flight and drops what earlier checks loaded, so the bell and the
    /// Dock badge don't keep showing stale counts.
    pub(in crate::workspace) fn stop_notification_checks(&mut self, cx: &mut Context<Self>) {
        self.account.notification_state.stop_checks();
        self.notification_inbox
            .update(cx, |notification_inbox, cx| notification_inbox.clear(cx));
        self.sync_runtime
            .clear_target(SyncTarget::InvolvedPullRequests);
        self.sync_dock_badge(cx);
    }

    /// Also runs on render, so clearing the count on sign-out clears the badge.
    pub(in crate::workspace) fn sync_dock_badge(&self, cx: &App) {
        if let Some(badge) = cx.try_global::<DockBadge>() {
            badge.show(
                self.account
                    .notification_state
                    .review_request_count
                    .filter(|count| *count > 0),
            );
        }
    }

    fn apply_involved_pull_requests(
        &mut self,
        mut pull_requests: Vec<PullRequest>,
        checked_at: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) {
        // Otherwise a state that GitHub recomputes counts as a change once it is back.
        if let Some(previous) = &self.account.notification_state.involved_pull_requests {
            for pull_request in &mut pull_requests {
                if let Some(known) = previous
                    .pull_requests
                    .iter()
                    .find(|known| known.is_same_pull_request(pull_request))
                {
                    pull_request.merge_state =
                        MergeState::latest_known(pull_request.merge_state, known.merge_state);
                }
            }
        }
        let involved = InvolvedPullRequests::new(
            pull_requests,
            checked_at,
            self.account
                .notification_state
                .involved_pull_requests
                .as_ref(),
        );
        // The first result only sets the baseline; everything in it predates this session.
        let Some(previous) = self
            .account
            .notification_state
            .involved_pull_requests
            .replace(involved)
        else {
            return;
        };
        let current = self
            .account
            .notification_state
            .involved_pull_requests
            .as_ref()
            .map(|involved| involved.pull_requests.as_slice())
            .unwrap_or_default();
        let events = detect_pull_request_changes(
            &previous.pull_requests,
            current,
            Some(previous.checked_at),
        );
        // The inbox leaves every other change here, and each one happened since the last check.
        self.notify_of_pull_request_changes(
            events,
            |event| event.kind == PullRequestChangeKind::NewPullRequest,
            cx,
        );
    }

    /// Posting right away makes macOS ask for permission while the user is looking at the
    /// setting, instead of on the first real change much later.
    pub(in crate::workspace) fn confirm_notifications_enabled(&self, cx: &mut Context<Self>) {
        cx.show_system_notification(SystemNotification {
            tag: "notifications-enabled".into(),
            title: "Notifications are on".into(),
            body: "Harbor will notify you about pull request changes while it's in the background."
                .into(),
            actions: Vec::new(),
        });
    }

    pub(in crate::workspace) fn open_notification_pull_request(
        &mut self,
        tag: &str,
        action_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if let Some(url) = self.account.notification_state.url_targets.remove(tag) {
            cx.open_url(&url);
            return;
        }
        let Some(target) = self.account.notification_state.click_targets.remove(tag) else {
            cx.activate(true);
            return;
        };
        let view_checks = action_id == Some(VIEW_CHECKS_ACTION);
        if action_id == Some(OPEN_ON_GITHUB_ACTION) {
            cx.open_url(&target.url());
            return;
        }
        self.open_pull_request_target(target, view_checks, cx);
    }

    /// Opens the pull request in Harbor when its details are known, otherwise on GitHub.
    pub(in crate::workspace) fn open_pull_request_target(
        &mut self,
        target: NotificationPullRequest,
        view_checks: bool,
        cx: &mut Context<Self>,
    ) {
        let pull_request = match self
            .pull_request_inbox
            .row(&target.repo, target.number)
            .cloned()
        {
            Some(pull_request) => pull_request,
            None => {
                let Some(pull_request) = self
                    .account
                    .notification_state
                    .involved_pull_request(&target.repo, target.number)
                    .cloned()
                else {
                    let url = target.url();
                    cx.open_url(&if view_checks {
                        format!("{url}/checks")
                    } else {
                        url
                    });
                    return;
                };
                pull_request
            }
        };

        cx.activate(true);
        self.switch_to_repository_of(&pull_request, cx);
        self.open_pull_request_value(pull_request, cx);
        if view_checks {
            self.select_panel_tab(PanelTab::Checks, cx);
        }
    }

    pub(in crate::workspace) fn catch_up_active_inbox_after_focus(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.pull_request_inbox.load.is_loading()
            || self.pull_request_inbox.page_load.is_loading()
        {
            return;
        }

        if self.active_inbox_focus_catch_up_due()
            && let Some(repository) = self.repository_state.configured_repo_cloned()
        {
            self.refresh_pull_requests_light(repository, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn turning_notifications_on_posts_a_confirmation(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::gpui_component::init(cx);
            cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor");
        });
        let (view, cx) = cx.add_window_view(AppView::new_without_startup_tasks);
        view.update(cx, |view, cx| {
            view.update_preferences(|preferences| preferences.notifications.enabled = false, cx);
            view.update_preferences(
                |preferences| preferences.notifications.checks_passed = false,
                cx,
            );
        });
        assert!(cx.shown_system_notifications().is_empty());

        view.update(cx, |view, cx| {
            view.update_preferences(|preferences| preferences.notifications.enabled = true, cx);
        });
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title, "Notifications are on");
    }
}
