use chrono::Utc;
use harbor_domain::{
    PullRequest, RepoId,
    notifications::{NotificationSubject, NotificationThread},
};
use harbor_github::{ConditionalFetch, GitHubError};
use harbor_sync::{
    PullRequestChangeEvent, PullRequestChangeKind, SyncTarget, detect_involved_pull_request_changes,
};

use std::cell::Cell;

use gpui::{
    App, AppContext, Context, Global, SharedString, SystemNotification, SystemNotificationAction,
};

use crate::actions::PanelTab;
use crate::workspace::{
    AppView, PullRequestInboxMode, async_updates::AppViewAsyncUpdateExt,
    state::InvolvedPullRequests,
};

const GROUPED_NOTIFICATION_PULL_REQUEST_LIMIT: usize = 3;
const GROUPED_MENTION_LIMIT: usize = 3;
const VIEW_CHECKS_ACTION: &str = "view-checks";
const OPEN_ON_GITHUB_ACTION: &str = "open-on-github";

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

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HarborNotification {
    /// Unique per notification, so a later notification never replaces an earlier one.
    pub(crate) tag: SharedString,
    pub(crate) summary: String,
    pub(crate) body: String,
    /// Set when every grouped change belongs to one pull request, so a click can open it.
    pub(crate) pull_request: Option<NotificationPullRequest>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct NotificationPullRequest {
    pub(crate) repo: RepoId,
    pub(crate) number: u64,
    pub(crate) failed_checks: bool,
}

impl NotificationPullRequest {
    fn url(&self) -> String {
        format!(
            "https://github.com/{}/pull/{}",
            self.repo.full_name(),
            self.number
        )
    }

    fn actions(&self) -> Vec<SystemNotificationAction> {
        let view_checks = self.failed_checks.then(|| SystemNotificationAction {
            id: VIEW_CHECKS_ACTION.into(),
            label: "View checks".into(),
        });
        view_checks
            .into_iter()
            .chain([SystemNotificationAction {
                id: OPEN_ON_GITHUB_ACTION.into(),
                label: "Open on GitHub".into(),
            }])
            .collect()
    }
}

impl HarborNotification {
    pub(crate) fn from_pull_request_changes(events: &[PullRequestChangeEvent]) -> Option<Self> {
        let mut groups: Vec<(&PullRequestChangeEvent, Vec<&'static str>)> = Vec::new();
        for event in events {
            match groups
                .iter_mut()
                .find(|(first, _)| first.repo == event.repo && first.number == event.number)
            {
                Some((_, labels)) => labels.push(event.kind.label()),
                None => groups.push((event, vec![event.kind.label()])),
            }
        }

        let tag = SharedString::from(events.first()?.dedupe_key());
        match groups.as_slice() {
            [] => None,
            [(event, labels)] => {
                let (summary, body) = match labels.as_slice() {
                    [_] => (event.summary(), event.body()),
                    labels => (
                        format!("{} updates on #{}", labels.len(), event.number),
                        format!("{}\n{}", event.body(), labels.join(", ")),
                    ),
                };
                Some(Self {
                    tag,
                    summary,
                    body,
                    pull_request: Some(NotificationPullRequest {
                        repo: event.repo.clone(),
                        number: event.number,
                        failed_checks: events
                            .iter()
                            .any(|event| event.kind == PullRequestChangeKind::CheckFailed),
                    }),
                })
            }
            groups => {
                let mut lines = groups
                    .iter()
                    .take(GROUPED_NOTIFICATION_PULL_REQUEST_LIMIT)
                    .map(|(event, labels)| {
                        format!("#{} {}: {}", event.number, labels.join(", "), event.title)
                    })
                    .collect::<Vec<_>>();
                let remaining = groups
                    .len()
                    .saturating_sub(GROUPED_NOTIFICATION_PULL_REQUEST_LIMIT);
                if remaining > 0 {
                    lines.push(format!("and {remaining} more"));
                }
                Some(Self {
                    tag,
                    summary: format!("{} pull requests updated", groups.len()),
                    body: lines.join("\n"),
                    pull_request: None,
                })
            }
        }
    }
}

/// Returns the notification and, for mentions outside pull requests, the page a click opens.
pub(crate) fn mention_notification(
    threads: &[NotificationThread],
) -> Option<(HarborNotification, Option<String>)> {
    let tag = SharedString::from(mention_key(threads.first()?));
    match threads {
        [thread] => {
            let pull_request = match thread.subject {
                NotificationSubject::PullRequest(number) => Some(NotificationPullRequest {
                    repo: thread.repo.clone(),
                    number,
                    failed_checks: false,
                }),
                NotificationSubject::Issue(_) | NotificationSubject::Other => None,
            };
            let url = pull_request.is_none().then(|| thread.html_url());
            Some((
                HarborNotification {
                    tag,
                    summary: format!("You were mentioned in {}", mention_subject(thread)),
                    body: thread.title.clone(),
                    pull_request,
                },
                url,
            ))
        }
        threads => {
            let mut lines = threads
                .iter()
                .take(GROUPED_MENTION_LIMIT)
                .map(|thread| format!("{}: {}", mention_subject(thread), thread.title))
                .collect::<Vec<_>>();
            let remaining = threads.len().saturating_sub(GROUPED_MENTION_LIMIT);
            if remaining > 0 {
                lines.push(format!("and {remaining} more"));
            }
            Some((
                HarborNotification {
                    tag,
                    summary: format!("{} new mentions", threads.len()),
                    body: lines.join("\n"),
                    pull_request: None,
                },
                None,
            ))
        }
    }
}

// A thread keeps its id across comments, so the update time tells a new mention apart.
fn mention_key(thread: &NotificationThread) -> String {
    format!("mention:{}:{}", thread.id, thread.updated_at.timestamp())
}

fn mention_subject(thread: &NotificationThread) -> String {
    match thread.subject {
        NotificationSubject::PullRequest(number) | NotificationSubject::Issue(number) => {
            format!("{}#{number}", thread.repo.name)
        }
        NotificationSubject::Other => thread.repo.full_name(),
    }
}

impl AppView {
    pub(crate) fn handle_pull_request_change_events(
        &mut self,
        events: Vec<PullRequestChangeEvent>,
        cx: &mut Context<Self>,
    ) {
        let preferences = &self.preferences.value.notifications;
        if !self.sync_runtime.is_background() || !preferences.enabled {
            return;
        }

        let events = events
            .into_iter()
            .filter(|event| {
                event.kind.enabled_by(preferences)
                    && self
                        .account
                        .notification_state
                        .notification_dedupe
                        .insert(event.dedupe_key())
            })
            .collect::<Vec<_>>();
        let Some(notification) = HarborNotification::from_pull_request_changes(&events) else {
            return;
        };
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
    pub(crate) fn check_involved_pull_requests(&mut self, cx: &mut Context<Self>) {
        let auth_generation = self.auth_generation;
        let github_api = self.github_api_for_request();
        let checked_at = Utc::now();
        let notifications_enabled = self.preferences.value.notifications.enabled;
        let state = &self.account.notification_state;
        let check_inbox = !state.notification_inbox_unavailable;
        let inbox_validator = state.notification_inbox_validator.clone();
        self.mark_sync_attempt(SyncTarget::InvolvedPullRequests);
        self.account.notification_state.involved_check_task =
            Some(cx.spawn(async move |this, cx| {
                let (involved, review_requests, inbox) = cx
                    .background_spawn(async move {
                        let involved = if notifications_enabled {
                            Some(github_api.list_involved_pull_requests().await)
                        } else {
                            None
                        };
                        let inbox = if check_inbox {
                            Some(github_api.list_notifications(inbox_validator).await)
                        } else {
                            None
                        };
                        (involved, github_api.count_review_requests().await, inbox)
                    })
                    .await;
                this.update_in_session_or_log(
                    cx,
                    auth_generation,
                    "failed to update involved pull requests",
                    move |view, cx| {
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
                            view.apply_notification_inbox(inbox, cx);
                        }
                        if failed {
                            view.mark_sync_failure(SyncTarget::InvolvedPullRequests);
                        } else {
                            view.mark_sync_success(SyncTarget::InvolvedPullRequests);
                        }
                    },
                );
            }));
    }

    pub(crate) fn apply_notification_inbox(
        &mut self,
        inbox: harbor_github::Result<ConditionalFetch<Vec<NotificationThread>>>,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.account.notification_state;
        match inbox {
            Ok(ConditionalFetch::Modified { value, validator }) => {
                let notify = state.mentions_baseline_set;
                state.mentions_baseline_set = true;
                state.notification_inbox_validator = validator;
                state.inbox_threads = Some(value.clone());
                self.handle_notification_threads(value, notify, cx);
                cx.notify();
            }
            Ok(ConditionalFetch::NotModified { validator }) => {
                if validator.is_some() {
                    state.notification_inbox_validator = validator;
                }
            }
            Err(GitHubError::Http {
                status: 403 | 404, ..
            }) => {
                state.notification_inbox_unavailable = true;
                state.inbox_threads = None;
                cx.notify();
                tracing::info!("this sign-in cannot read GitHub notifications; mentions are off");
            }
            Err(error) => tracing::warn!(%error, "notification inbox check failed"),
        }
    }

    /// Also runs on render, so clearing the count on sign-out clears the badge.
    pub(crate) fn sync_dock_badge(&self, cx: &App) {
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
        pull_requests: Vec<PullRequest>,
        checked_at: chrono::DateTime<Utc>,
        cx: &mut Context<Self>,
    ) {
        // The first result only sets the baseline; everything in it predates this session.
        let Some(previous) = self
            .account
            .notification_state
            .involved_pull_requests
            .replace(InvolvedPullRequests {
                pull_requests,
                checked_at,
            })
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
        let events = detect_involved_pull_request_changes(
            &previous.pull_requests,
            current,
            previous.checked_at,
        );
        self.handle_pull_request_change_events(events, cx);
    }

    /// Posting right away makes macOS ask for permission while the user is looking at the
    /// setting, instead of on the first real change much later.
    pub(crate) fn confirm_notifications_enabled(&self, cx: &mut Context<Self>) {
        cx.show_system_notification(SystemNotification {
            tag: "notifications-enabled".into(),
            title: "Notifications are on".into(),
            body: "Harbor will notify you about pull request changes while it's in the background."
                .into(),
            actions: Vec::new(),
        });
    }

    pub(crate) fn open_notification_pull_request(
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
    pub(crate) fn open_pull_request_target(
        &mut self,
        target: NotificationPullRequest,
        view_checks: bool,
        cx: &mut Context<Self>,
    ) {
        let loaded_index = self
            .pull_request_inbox
            .pull_requests
            .iter()
            .position(|pull_request| {
                pull_request.repo == target.repo && pull_request.number == target.number
            });
        let index = match loaded_index {
            Some(index) => index,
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
                if self.repository_state.configured_repo() != Some(&target.repo) {
                    cx.activate(true);
                    if view_checks {
                        self.select_panel_tab(PanelTab::Checks, cx);
                    }
                    self.account.notification_state.pending_pull_request = Some(pull_request);
                    self.load_pull_requests(target.repo, cx);
                    return;
                }
                self.pull_request_inbox.pull_requests.push(pull_request);
                self.pull_request_inbox.pull_requests.len() - 1
            }
        };

        cx.activate(true);
        self.select_pull_request(index, cx);
        if view_checks {
            self.select_panel_tab(PanelTab::Checks, cx);
        }
    }

    /// Keeps a pull request opened from another repository (by a notification or a pasted link)
    /// in the freshly loaded inbox, even when it is not on the first page, and returns its index.
    pub(crate) fn take_pending_pull_request(&mut self, repo: &RepoId) -> Option<usize> {
        let pending = self
            .account
            .notification_state
            .pending_pull_request
            .take_if(|pull_request| &pull_request.repo == repo)?;
        Some(
            match self
                .pull_request_inbox
                .pull_requests
                .iter()
                .position(|pull_request| pull_request.number == pending.number)
            {
                Some(index) => index,
                None => {
                    self.pull_request_inbox.pull_requests.push(pending);
                    self.pull_request_inbox.pull_requests.len() - 1
                }
            },
        )
    }

    pub(crate) fn catch_up_active_inbox_after_focus(&mut self, cx: &mut Context<Self>) {
        if self.pull_request_inbox.load.is_loading()
            || self.pull_request_inbox.page_load.is_loading()
        {
            return;
        }

        if self.active_inbox_focus_catch_up_due()
            && let Some(repository) = self.repository_state.configured_repo_cloned()
        {
            if self.pull_request_inbox.mode() == PullRequestInboxMode::NeedsReview {
                tracing::info!(
                    repository = %repository.full_name(),
                    mode = self.pull_request_inbox.mode().key(),
                    "github graphql source: focus catch-up inbox refresh"
                );
            }
            self.refresh_pull_requests_light(repository, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use harbor_sync::PullRequestChangeKind;

    use super::*;

    #[test]
    fn groups_changes_on_one_pull_request_into_one_notification() {
        let notification = HarborNotification::from_pull_request_changes(&[
            event(7, PullRequestChangeKind::CheckFailed),
            event(7, PullRequestChangeKind::HeadChanged),
        ]);

        assert_eq!(
            notification,
            Some(HarborNotification {
                tag: "acme/app#7:CheckFailed:v1".into(),
                summary: "2 updates on #7".to_string(),
                body: "acme/app: Title 7\nChecks failed, Pull request updated".to_string(),
                pull_request: Some(NotificationPullRequest {
                    repo: RepoId::new("acme", "app"),
                    number: 7,
                    failed_checks: true,
                }),
            })
        );
    }

    #[test]
    fn groups_changes_across_pull_requests_without_click_target() {
        let notification = HarborNotification::from_pull_request_changes(&[
            event(7, PullRequestChangeKind::CheckFailed),
            event(8, PullRequestChangeKind::Approved),
            event(7, PullRequestChangeKind::HeadChanged),
        ]);

        assert_eq!(
            notification,
            Some(HarborNotification {
                tag: "acme/app#7:CheckFailed:v1".into(),
                summary: "2 pull requests updated".to_string(),
                body: "#7 Checks failed, Pull request updated: Title 7\n#8 Pull request approved: Title 8"
                    .to_string(),
                pull_request: None,
            })
        );
        assert_eq!(HarborNotification::from_pull_request_changes(&[]), None);
    }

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

    fn event(number: u64, kind: PullRequestChangeKind) -> PullRequestChangeEvent {
        PullRequestChangeEvent {
            repo: RepoId::new("acme", "app"),
            number,
            title: format!("Title {number}"),
            kind,
            version: "v1".to_string(),
        }
    }
}
