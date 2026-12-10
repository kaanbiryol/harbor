use serde::{Deserialize, Serialize};

use crate::{
    MergeMethod, MergeQueueState, MergeState, PullRequest, PullRequestState, ReviewDecision,
    pull_request_signals::{PullRequestReadiness, merge_blocker, pull_request_readiness},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestStackMembership {
    pub number: u64,
    pub position: usize,
    pub size: usize,
    pub base_ref: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullRequestStack {
    pub number: u64,
    pub base_ref: String,
    /// Ordered from the bottom (nearest the base branch) to the top.
    pub pull_requests: Vec<PullRequest>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StackMergeAction {
    Enqueue,
    Merge(MergeMethod),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StackMergeOutcome {
    Merged,
    Enqueued,
}

pub struct StackMergeBlocker<'a> {
    pub message: String,
    pub pull_request: Option<&'a PullRequest>,
}

impl PullRequestStack {
    pub fn top_open_pull_request(&self) -> Option<&PullRequest> {
        self.pull_requests
            .iter()
            .rev()
            .find(|pull_request| pull_request.state == PullRequestState::Open)
    }

    pub fn open_count(&self) -> usize {
        self.pull_requests
            .iter()
            .filter(|pull_request| pull_request.state == PullRequestState::Open)
            .count()
    }

    pub fn uses_merge_queue(&self) -> bool {
        self.pull_requests
            .iter()
            .find(|pull_request| pull_request.state == PullRequestState::Open)
            .is_some_and(|pull_request| {
                matches!(
                    pull_request.merge_capabilities.queue_state,
                    MergeQueueState::Enabled | MergeQueueState::Queued
                )
            })
    }

    pub fn merge_blocker(&self) -> Option<String> {
        self.merge_blocker_details().map(|blocker| blocker.message)
    }

    pub fn merge_blocker_details(&self) -> Option<StackMergeBlocker<'_>> {
        let Some(top) = self.top_open_pull_request() else {
            return Some(StackMergeBlocker {
                message: "This stack has no open pull requests".into(),
                pull_request: None,
            });
        };
        if top.merge_capabilities.queue_state == MergeQueueState::Queued {
            return Some(StackMergeBlocker {
                message: format!("PR #{} is already in the merge queue", top.number),
                pull_request: Some(top),
            });
        }
        for pull_request in &self.pull_requests {
            if pull_request.state == PullRequestState::Merged
                || pull_request.merge_capabilities.queue_state == MergeQueueState::Queued
            {
                continue;
            }
            let blocker = merge_blocker(pull_request)
                .map(|blocker| blocker.message(pull_request.number))
                .or_else(|| {
                    if pull_request.merge_capabilities.queue_state == MergeQueueState::Unknown {
                        Some("Loading stack merge queue settings from GitHub".into())
                    } else if !pull_request.merge_capabilities.viewer_can_queue {
                        Some("You do not have permission to merge this stack".into())
                    } else {
                        None
                    }
                });
            if let Some(message) = blocker {
                return Some(StackMergeBlocker {
                    message,
                    pull_request: Some(pull_request),
                });
            }
        }
        None
    }
}

/// What a stack's row says about one of its pull requests: the first thing that decides
/// whether the stack can merge through it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StackMemberStatus {
    Merged,
    Closed,
    Queued,
    MergeConflict,
    Draft,
    BehindBase,
    Ready,
    ChecksFailed,
    ChecksPending,
    ChangesRequested,
    ReviewRequired,
    OpenThreads,
    /// GitHub has not computed mergeability yet.
    StatusPending,
    Blocked,
}

impl StackMemberStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Merged => "Merged",
            Self::Closed => "Closed",
            Self::Queued => "Queued",
            Self::MergeConflict => "Merge conflict",
            Self::Draft => "Draft",
            Self::BehindBase => "Behind base",
            Self::Ready => "Ready",
            Self::ChecksFailed => "Checks failed",
            Self::ChecksPending => "Checks pending",
            Self::ChangesRequested => "Changes requested",
            Self::ReviewRequired => "Review required",
            Self::OpenThreads => "Open threads",
            Self::StatusPending => "Status pending",
            Self::Blocked => "Blocked",
        }
    }
}

pub fn stack_member_status(pull_request: &PullRequest) -> StackMemberStatus {
    match pull_request.state {
        PullRequestState::Merged => StackMemberStatus::Merged,
        PullRequestState::Closed => StackMemberStatus::Closed,
        PullRequestState::Open
            if pull_request.merge_capabilities.queue_state == MergeQueueState::Queued =>
        {
            StackMemberStatus::Queued
        }
        PullRequestState::Open if pull_request.merge_state == Some(MergeState::Dirty) => {
            StackMemberStatus::MergeConflict
        }
        PullRequestState::Open if pull_request.is_draft => StackMemberStatus::Draft,
        PullRequestState::Open if pull_request.merge_state == Some(MergeState::Behind) => {
            StackMemberStatus::BehindBase
        }
        PullRequestState::Open if merge_blocker(pull_request).is_none() => StackMemberStatus::Ready,
        PullRequestState::Open => match pull_request_readiness(pull_request) {
            PullRequestReadiness::ChecksFailed => StackMemberStatus::ChecksFailed,
            PullRequestReadiness::ChecksPending => StackMemberStatus::ChecksPending,
            PullRequestReadiness::ChangesRequested => StackMemberStatus::ChangesRequested,
            PullRequestReadiness::ReviewRequired
                if pull_request.review_decision == Some(ReviewDecision::ReviewRequired) =>
            {
                StackMemberStatus::ReviewRequired
            }
            PullRequestReadiness::ConversationsOpen => StackMemberStatus::OpenThreads,
            _ if matches!(pull_request.merge_state, None | Some(MergeState::Unknown)) => {
                StackMemberStatus::StatusPending
            }
            _ => StackMemberStatus::Blocked,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::pull_request;

    fn stack() -> PullRequestStack {
        let mut bottom = pull_request();
        bottom.merge_capabilities.queue_state = MergeQueueState::Enabled;
        bottom.merge_capabilities.viewer_can_queue = true;
        let mut top = bottom.clone();
        top.number = 8;
        top.merge_capabilities.queue_state = MergeQueueState::Disabled;
        PullRequestStack {
            number: 9,
            base_ref: "main".into(),
            pull_requests: vec![bottom, top],
        }
    }

    #[test]
    fn uses_the_trunk_queue_and_targets_the_top_open_pull_request() {
        let mut stack = stack();
        assert!(stack.uses_merge_queue());
        assert_eq!(stack.top_open_pull_request().unwrap().number, 8);
        assert_eq!(stack.open_count(), 2);
        assert_eq!(stack.merge_blocker(), None);
        stack.pull_requests[1].state = PullRequestState::Merged;
        assert_eq!(stack.top_open_pull_request().unwrap().number, 7);
        assert_eq!(stack.open_count(), 1);
    }

    #[test]
    fn blocks_the_whole_stack_when_a_lower_layer_is_not_ready() {
        let mut stack = stack();
        stack.pull_requests[0].merge_state = Some(MergeState::Dirty);
        assert!(
            stack
                .merge_blocker()
                .unwrap()
                .contains("#7 has merge conflicts")
        );
        stack.pull_requests[0].state = PullRequestState::Merged;
        assert_eq!(stack.merge_blocker(), None);
        stack.pull_requests[1].is_draft = true;
        assert!(stack.merge_blocker().unwrap().contains("draft"));
    }

    #[test]
    fn requires_known_permissions_and_stops_duplicate_enqueues() {
        let mut stack = stack();
        stack.pull_requests[0].merge_capabilities.queue_state = MergeQueueState::Queued;
        assert_eq!(stack.merge_blocker(), None);
        stack.pull_requests[1].merge_capabilities.queue_state = MergeQueueState::Queued;
        assert!(
            stack
                .merge_blocker()
                .unwrap()
                .contains("already in the merge queue")
        );
        stack.pull_requests[1].merge_capabilities.queue_state = MergeQueueState::Disabled;
        stack.pull_requests[0].merge_capabilities.queue_state = MergeQueueState::Unknown;
        assert!(stack.merge_blocker().unwrap().contains("Loading"));
        stack.pull_requests[0].merge_capabilities.queue_state = MergeQueueState::Enabled;
        stack.pull_requests[1].merge_capabilities.viewer_can_queue = false;
        assert!(stack.merge_blocker().unwrap().contains("permission"));
        stack.pull_requests[1].state = PullRequestState::Closed;
        assert!(stack.merge_blocker().unwrap().contains("not open"));
    }

    #[test]
    fn member_status_names_the_first_thing_holding_a_pull_request_back() {
        let status = |edit: fn(&mut PullRequest)| {
            let mut pull_request = pull_request();
            edit(&mut pull_request);
            stack_member_status(&pull_request)
        };

        assert_eq!(status(|_| {}), StackMemberStatus::Ready);
        assert_eq!(
            status(|pr| pr.state = PullRequestState::Merged),
            StackMemberStatus::Merged
        );
        assert_eq!(
            status(|pr| pr.merge_capabilities.queue_state = MergeQueueState::Queued),
            StackMemberStatus::Queued
        );
        // Conflicts outrank a draft, which outranks being behind.
        assert_eq!(
            status(|pr| {
                pr.is_draft = true;
                pr.merge_state = Some(MergeState::Dirty);
            }),
            StackMemberStatus::MergeConflict
        );
        assert_eq!(
            status(|pr| {
                pr.is_draft = true;
                pr.merge_state = Some(MergeState::Behind);
            }),
            StackMemberStatus::Draft
        );
        assert_eq!(
            status(|pr| pr.merge_state = Some(MergeState::Behind)),
            StackMemberStatus::BehindBase
        );
        assert_eq!(
            status(|pr| pr.checks_summary.failed = 1),
            StackMemberStatus::ChecksFailed
        );
        assert_eq!(
            status(|pr| pr.checks_summary.pending = 1),
            StackMemberStatus::ChecksPending
        );
        assert_eq!(
            status(|pr| {
                pr.merge_state = Some(MergeState::Blocked);
                pr.review_decision = Some(ReviewDecision::ChangesRequested);
            }),
            StackMemberStatus::ChangesRequested
        );
        assert_eq!(
            status(|pr| {
                pr.merge_state = Some(MergeState::Blocked);
                pr.review_decision = Some(ReviewDecision::ReviewRequired);
            }),
            StackMemberStatus::ReviewRequired
        );
        assert_eq!(
            status(|pr| {
                pr.review_decision = Some(ReviewDecision::Approved);
                pr.unresolved_threads = 2;
            }),
            StackMemberStatus::OpenThreads
        );
        assert_eq!(
            status(|pr| pr.merge_state = None),
            StackMemberStatus::StatusPending
        );
        // Blocked by a rule the app cannot name, such as a missing required check.
        assert_eq!(
            status(|pr| {
                pr.merge_state = Some(MergeState::Blocked);
                pr.review_decision = Some(ReviewDecision::Approved);
            }),
            StackMemberStatus::Blocked
        );
    }
}
