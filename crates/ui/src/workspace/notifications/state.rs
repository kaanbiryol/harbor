use std::collections::{HashMap, HashSet, VecDeque};

use chrono::{DateTime, Utc};
use gpui::{SharedString, Task};
use harbor_domain::{PullRequest, PullRequestRef};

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
    /// The first inbox read only marks existing mentions as seen.
    pub(crate) mentions_baseline_set: bool,
    pub(crate) notification_dedupe: NotificationDedupe,
    /// The last result of the cross-repository check, compared with the next one.
    pub(crate) involved_pull_requests: Option<InvolvedPullRequests>,
    pub(crate) involved_check_task: Option<Task<()>>,
    /// Open pull requests in any repository that request the viewer's review.
    pub(crate) review_request_count: Option<usize>,
}

impl NotificationState {
    /// Cancels checks and drops their results. Click targets and dedupe keys stay so
    /// notifications already shown keep working.
    pub(crate) fn stop_checks(&mut self) {
        self.involved_check_task = None;
        self.involved_pull_requests = None;
        self.review_request_count = None;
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

    /// Whether the cross-repository check reports what happened to a pull request after `since`.
    pub(crate) fn reports_changes_since(
        &self,
        pull_request: &PullRequestRef,
        since: DateTime<Utc>,
    ) -> bool {
        self.involved_pull_requests
            .as_ref()
            .and_then(|involved| involved.watched_since.get(pull_request))
            .is_some_and(|watched_since| *watched_since <= since)
    }
}

pub(crate) struct InvolvedPullRequests {
    pub(crate) pull_requests: Vec<PullRequest>,
    pub(crate) checked_at: DateTime<Utc>,
    /// When each of them was first listed; changes before that went unnoticed here.
    watched_since: HashMap<PullRequestRef, DateTime<Utc>>,
}

impl InvolvedPullRequests {
    pub(crate) fn new(
        pull_requests: Vec<PullRequest>,
        checked_at: DateTime<Utc>,
        previous: Option<&Self>,
    ) -> Self {
        let watched_since = pull_requests
            .iter()
            .map(|pull_request| {
                let reference = pull_request.reference();
                let since = previous
                    .and_then(|previous| previous.watched_since.get(&reference))
                    .copied()
                    .unwrap_or(checked_at);
                (reference, since)
            })
            .collect();
        Self {
            pull_requests,
            checked_at,
            watched_since,
        }
    }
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
            ..Default::default()
        };
        state
            .url_targets
            .insert("tag".into(), "https://github.com".into());

        state.stop_checks();

        assert!(!state.mentions_baseline_set);
        assert_eq!(state.review_request_count, None);
        assert_eq!(state.url_targets.len(), 1);
    }
}
