use chrono::{DateTime, Utc};
use harbor_domain::{
    RepoId,
    notifications::{NotificationReason, NotificationSubject, NotificationThread},
};
use serde::Deserialize;
use serde_json::Value;

use crate::{GitHubError, Result};

#[derive(Debug, Deserialize)]
struct ApiNotification {
    id: String,
    reason: String,
    unread: bool,
    updated_at: DateTime<Utc>,
    repository: ApiNotificationRepository,
    subject: ApiNotificationSubject,
}

#[derive(Debug, Deserialize)]
struct ApiNotificationRepository {
    full_name: String,
}

#[derive(Debug, Deserialize)]
struct ApiNotificationSubject {
    title: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(rename = "type")]
    kind: String,
}

pub fn notification_threads_from_value(value: Value) -> Result<Vec<NotificationThread>> {
    let notifications = serde_json::from_value::<Vec<ApiNotification>>(value)
        .map_err(|error| GitHubError::Mapping(format!("notifications: {error}")))?;
    Ok(notifications
        .into_iter()
        .filter_map(|notification| {
            let repo = RepoId::parse(&notification.repository.full_name)?;
            Some(NotificationThread {
                id: notification.id,
                reason: match notification.reason.as_str() {
                    "mention" => NotificationReason::Mention,
                    "team_mention" => NotificationReason::TeamMention,
                    "review_requested" | "approval_requested" => {
                        NotificationReason::ReviewRequested
                    }
                    "comment" => NotificationReason::Comment,
                    "author" => NotificationReason::Author,
                    "assign" => NotificationReason::Assigned,
                    "ci_activity" => NotificationReason::CiActivity,
                    "state_change" => NotificationReason::StateChange,
                    "subscribed" | "manual" => NotificationReason::Subscribed,
                    _ => NotificationReason::Other,
                },
                repo,
                subject: notification_subject(&notification.subject),
                title: notification.subject.title,
                updated_at: notification.updated_at,
                unread: notification.unread,
            })
        })
        .collect())
}

/// The subject URL is an API URL, such as `https://api.github.com/repos/o/r/pulls/12`.
fn notification_subject(subject: &ApiNotificationSubject) -> NotificationSubject {
    let number = subject
        .url
        .as_deref()
        .and_then(|url| url.rsplit('/').next())
        .and_then(|number| number.parse().ok());
    match (subject.kind.as_str(), number) {
        ("PullRequest", Some(number)) => NotificationSubject::PullRequest(number),
        ("Issue", Some(number)) => NotificationSubject::Issue(number),
        _ => NotificationSubject::Other,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn maps_mentions_and_subjects() {
        let threads = notification_threads_from_value(json!([
            {
                "id": "1",
                "reason": "mention",
                "unread": true,
                "updated_at": "2026-05-01T10:00:00Z",
                "repository": { "full_name": "octo/app" },
                "subject": {
                    "title": "Fix login",
                    "url": "https://api.github.com/repos/octo/app/pulls/12",
                    "type": "PullRequest"
                }
            },
            {
                "id": "2",
                "reason": "team_mention",
                "unread": false,
                "updated_at": "2026-05-01T10:00:00Z",
                "repository": { "full_name": "octo/app" },
                "subject": {
                    "title": "Crash on start",
                    "url": "https://api.github.com/repos/octo/app/issues/7",
                    "type": "Issue"
                }
            },
            {
                "id": "3",
                "reason": "subscribed",
                "unread": true,
                "updated_at": "2026-05-01T10:00:00Z",
                "repository": { "full_name": "octo/app" },
                "subject": { "title": "Ideas", "url": null, "type": "Discussion" }
            }
        ]))
        .expect("notifications map");

        assert_eq!(threads.len(), 3);
        assert!(threads[0].is_mention());
        assert_eq!(threads[0].subject, NotificationSubject::PullRequest(12));
        assert_eq!(threads[0].html_url(), "https://github.com/octo/app/pull/12");
        assert_eq!(threads[1].reason, NotificationReason::TeamMention);
        assert_eq!(
            threads[1].html_url(),
            "https://github.com/octo/app/issues/7"
        );
        assert!(!threads[1].unread);
        assert!(!threads[2].is_mention());
        assert_eq!(threads[2].reason, NotificationReason::Subscribed);
        assert_eq!(threads[2].subject, NotificationSubject::Other);
    }
}
