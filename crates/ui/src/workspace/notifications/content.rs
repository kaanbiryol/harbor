use gpui::{SharedString, SystemNotificationAction};
use harbor_domain::{
    RepoId,
    notifications::{NotificationSubject, NotificationThread},
};
use harbor_sync::{PullRequestChangeEvent, PullRequestChangeKind};

const GROUPED_NOTIFICATION_PULL_REQUEST_LIMIT: usize = 3;
const GROUPED_MENTION_LIMIT: usize = 3;
pub(super) const VIEW_CHECKS_ACTION: &str = "view-checks";
pub(super) const OPEN_ON_GITHUB_ACTION: &str = "open-on-github";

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
    pub(super) fn url(&self) -> String {
        format!(
            "https://github.com/{}/pull/{}",
            self.repo.full_name(),
            self.number
        )
    }

    pub(super) fn actions(&self) -> Vec<SystemNotificationAction> {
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
pub(super) fn mention_notification(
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
pub(super) fn mention_key(thread: &NotificationThread) -> String {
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

#[cfg(test)]
mod tests {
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
