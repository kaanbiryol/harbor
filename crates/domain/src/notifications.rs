use chrono::{DateTime, Utc};

use crate::RepoId;

/// A thread from the viewer's GitHub notification inbox.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NotificationThread {
    pub id: String,
    pub reason: NotificationReason,
    pub repo: RepoId,
    pub subject: NotificationSubject,
    pub title: String,
    pub updated_at: DateTime<Utc>,
    pub unread: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationReason {
    Mention,
    TeamMention,
    ReviewRequested,
    Comment,
    Author,
    Assigned,
    CiActivity,
    StateChange,
    Subscribed,
    Other,
}

impl NotificationReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mention => "Mentioned",
            Self::TeamMention => "Team mentioned",
            Self::ReviewRequested => "Review requested",
            Self::Comment => "Commented",
            Self::Author => "Your activity",
            Self::Assigned => "Assigned",
            Self::CiActivity => "CI activity",
            Self::StateChange => "State changed",
            Self::Subscribed => "Subscribed",
            Self::Other => "Activity",
        }
    }
}

/// Changes to one thread in the viewer's GitHub notification inbox.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationThreadAction {
    MarkRead,
    /// Removes the thread from the inbox, like Done on github.com.
    MarkDone,
    Unsubscribe,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationSubject {
    PullRequest(u64),
    Issue(u64),
    Other,
}

impl NotificationThread {
    pub fn is_mention(&self) -> bool {
        matches!(
            self.reason,
            NotificationReason::Mention | NotificationReason::TeamMention
        )
    }

    pub fn html_url(&self) -> String {
        let repository = format!("https://github.com/{}", self.repo.full_name());
        match self.subject {
            NotificationSubject::PullRequest(number) => format!("{repository}/pull/{number}"),
            NotificationSubject::Issue(number) => format!("{repository}/issues/{number}"),
            NotificationSubject::Other => repository,
        }
    }
}
