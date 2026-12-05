use harbor_domain::RepoId;
use harbor_sync::PullRequestChangeEvent;

use gpui::{Context, SharedString, SystemNotification};

use crate::workspace::{AppView, PullRequestInboxMode};

const GROUPED_NOTIFICATION_PULL_REQUEST_LIMIT: usize = 3;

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
                        .notification_state
                        .notification_dedupe
                        .insert(event.dedupe_key())
            })
            .collect::<Vec<_>>();
        let Some(notification) = HarborNotification::from_pull_request_changes(&events) else {
            return;
        };

        if let Some(pull_request) = notification.pull_request {
            self.notification_state
                .click_targets
                .insert(notification.tag.clone(), pull_request);
        }
        cx.show_system_notification(SystemNotification {
            tag: notification.tag,
            title: notification.summary.into(),
            body: notification.body.into(),
            actions: Vec::new(),
        });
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

    pub(crate) fn open_notification_pull_request(&mut self, tag: &str, cx: &mut Context<Self>) {
        cx.activate(true);
        let Some(target) = self.notification_state.click_targets.remove(tag) else {
            return;
        };
        if let Some(index) = self.pull_requests.iter().position(|pull_request| {
            pull_request.repo == target.repo && pull_request.number == target.number
        }) {
            self.select_pull_request(index, cx);
        }
    }

    pub(crate) fn catch_up_active_inbox_after_focus(&mut self, cx: &mut Context<Self>) {
        if self.pull_request_inbox.is_loading() || self.pull_request_inbox.is_loading_more() {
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
