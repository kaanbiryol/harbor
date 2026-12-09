use std::collections::{HashMap, HashSet, VecDeque};

use chrono::{DateTime, Utc};
use gpui::{SharedString, Task};
use harbor_domain::{PullRequest, notifications::NotificationThread};
use harbor_sync::NotificationInboxValidator;

use crate::workspace::notifications::NotificationPullRequest;

// Keys embed versions like head SHAs and timestamps, so old keys stop matching new events
// and only the most recent ones are worth remembering.
const NOTIFICATION_DEDUPE_CAPACITY: usize = 1024;

#[derive(Default)]
pub(crate) struct NotificationState {
    /// Pull requests to open when the notification with that tag is clicked.
    pub(crate) click_targets: HashMap<SharedString, NotificationPullRequest>,
    /// Pages to open on GitHub when the notification with that tag is clicked, for mentions
    /// outside pull requests.
    pub(crate) url_targets: HashMap<SharedString, String>,
    /// Lets an unchanged notification inbox answer 304, which costs no rate limit.
    pub(crate) notification_inbox_validator: NotificationInboxValidator,
    /// The first inbox read only marks existing mentions as seen.
    pub(crate) mentions_baseline_set: bool,
    /// Some sign-ins, such as fine-grained tokens, cannot read the notification inbox.
    pub(crate) notification_inbox_unavailable: bool,
    /// The most recent threads in the viewer's GitHub notification inbox, newest first.
    pub(crate) inbox_threads: Option<Vec<NotificationThread>>,
    /// The notifications panel lists only unread threads unless this is set.
    pub(crate) inbox_show_all: bool,
    pub(crate) inbox_refresh_task: Option<Task<()>>,
    pub(crate) notification_dedupe: NotificationDedupe,
    /// The last result of the cross-repository check, compared with the next one.
    pub(crate) involved_pull_requests: Option<InvolvedPullRequests>,
    pub(crate) involved_check_task: Option<Task<()>>,
    /// A pull request from another repository to select once that repository's inbox loads,
    /// whether a notification or a pasted link asked for it.
    pub(crate) pending_pull_request: Option<PullRequest>,
    /// Open pull requests in any repository that request the viewer's review.
    pub(crate) review_request_count: Option<usize>,
}

impl NotificationState {
    /// Cancels checks and drops their results. Click targets, dedupe keys and the pending
    /// pull request stay so notifications already shown keep working.
    pub(crate) fn stop_checks(&mut self) {
        self.involved_check_task = None;
        self.inbox_refresh_task = None;
        self.inbox_threads = None;
        self.involved_pull_requests = None;
        self.review_request_count = None;
        self.notification_inbox_validator = NotificationInboxValidator::default();
        // Turning checks back on starts from a fresh baseline instead of a burst of old changes.
        self.mentions_baseline_set = false;
    }

    pub(crate) fn involved_pull_request(
        &self,
        repo: &harbor_domain::RepoId,
        number: u64,
    ) -> Option<&PullRequest> {
        self.involved_pull_requests
            .as_ref()?
            .pull_requests
            .iter()
            .find(|pull_request| &pull_request.repo == repo && pull_request.number == number)
    }
}

pub(crate) struct InvolvedPullRequests {
    pub(crate) pull_requests: Vec<PullRequest>,
    pub(crate) checked_at: DateTime<Utc>,
}

#[derive(Default)]
pub(crate) struct NotificationDedupe {
    keys: HashSet<String>,
    insertion_order: VecDeque<String>,
}

impl NotificationDedupe {
    /// Returns `false` when the key was already seen.
    pub(crate) fn insert(&mut self, key: String) -> bool {
        if self.keys.contains(&key) {
            return false;
        }
        if self.insertion_order.len() == NOTIFICATION_DEDUPE_CAPACITY
            && let Some(oldest) = self.insertion_order.pop_front()
        {
            self.keys.remove(&oldest);
        }
        self.keys.insert(key.clone());
        self.insertion_order.push_back(key);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupe_rejects_repeated_keys_and_evicts_oldest_at_capacity() {
        let mut dedupe = NotificationDedupe::default();
        assert!(dedupe.insert("first".to_string()));
        assert!(!dedupe.insert("first".to_string()));

        for index in 1..NOTIFICATION_DEDUPE_CAPACITY {
            assert!(dedupe.insert(index.to_string()));
        }
        assert!(!dedupe.insert("first".to_string()));

        assert!(dedupe.insert("overflow".to_string()));
        assert_eq!(dedupe.keys.len(), NOTIFICATION_DEDUPE_CAPACITY);
        assert!(dedupe.insert("first".to_string()));
    }

    #[test]
    fn stopping_checks_resets_the_mention_baseline_and_keeps_click_targets() {
        let mut state = NotificationState {
            mentions_baseline_set: true,
            review_request_count: Some(3),
            inbox_threads: Some(Vec::new()),
            ..Default::default()
        };
        state
            .url_targets
            .insert("tag".into(), "https://github.com".into());

        state.stop_checks();

        assert!(!state.mentions_baseline_set);
        assert_eq!(state.review_request_count, None);
        assert!(state.inbox_threads.is_none());
        assert_eq!(state.url_targets.len(), 1);
    }
}
