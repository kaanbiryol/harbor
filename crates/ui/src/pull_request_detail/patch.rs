use std::collections::HashMap;

use harbor_domain::{
    ChecksSummary, Label, MergeQueueState, PullRequest, PullRequestPerson, PullRequestStack,
    PullRequestState, RepoId,
};

use super::PullRequestMetadataField;

/// One change to a pull request, as data so the workspace can apply it to its inbox row.
pub(crate) enum PullRequestPatch {
    Replace(Box<PullRequest>),
    Body(Option<String>),
    ChecksSummary(ChecksSummary),
    UnresolvedThreads(usize),
    DraftStatus(bool),
    Dequeued {
        head_sha: String,
    },
    AutoMergeEnabled {
        head_sha: String,
    },
    AddMetadata {
        field: PullRequestMetadataField,
        value: String,
    },
    RemoveMetadata {
        field: PullRequestMetadataField,
        value: String,
    },
}

impl PullRequestPatch {
    pub(crate) fn apply(&self, pull_request: &mut PullRequest) {
        match self {
            Self::Replace(replacement) => *pull_request = replacement.as_ref().clone(),
            Self::Body(body) => pull_request.body = body.clone(),
            Self::ChecksSummary(summary) => pull_request.checks_summary = *summary,
            Self::UnresolvedThreads(count) => pull_request.unresolved_threads = *count,
            Self::DraftStatus(is_draft) => pull_request.is_draft = *is_draft,
            Self::Dequeued { head_sha } => {
                if pull_request.head_sha == *head_sha
                    && pull_request.merge_capabilities.queue_state == MergeQueueState::Queued
                {
                    pull_request.merge_capabilities.queue_state = MergeQueueState::Enabled;
                }
            }
            Self::AutoMergeEnabled { head_sha } => {
                if pull_request.head_sha == *head_sha {
                    pull_request.merge_capabilities.auto_merge_enabled = true;
                }
            }
            Self::AddMetadata { field, value } => match field {
                PullRequestMetadataField::Reviewer => {
                    pull_request.requested_reviewers.push(PullRequestPerson {
                        login: value.clone(),
                        avatar_url: None,
                    });
                }
                PullRequestMetadataField::Assignee => {
                    pull_request.assignees.push(PullRequestPerson {
                        login: value.clone(),
                        avatar_url: None,
                    });
                }
                PullRequestMetadataField::Label => {
                    pull_request.labels.push(Label {
                        name: value.clone(),
                        color: None,
                    });
                }
            },
            Self::RemoveMetadata { field, value } => match field {
                PullRequestMetadataField::Reviewer => pull_request
                    .requested_reviewers
                    .retain(|reviewer| !reviewer.login.eq_ignore_ascii_case(value)),
                PullRequestMetadataField::Assignee => pull_request
                    .assignees
                    .retain(|assignee| !assignee.login.eq_ignore_ascii_case(value)),
                PullRequestMetadataField::Label => pull_request
                    .labels
                    .retain(|label| !label.name.eq_ignore_ascii_case(value)),
            },
        }
    }
}

/// A stack entering or leaving the merge queue, as data so the workspace can apply it to its
/// inbox rows. It covers the stack's members that were open, on the heads they had then.
#[derive(Clone, Debug)]
pub(crate) struct StackQueueChange {
    repository: RepoId,
    stack_number: u64,
    open_member_heads: HashMap<u64, String>,
    queued: bool,
}

impl StackQueueChange {
    pub(crate) fn new(repository: RepoId, stack: &PullRequestStack, queued: bool) -> Self {
        Self {
            repository,
            stack_number: stack.number,
            open_member_heads: stack
                .pull_requests
                .iter()
                .filter(|member| member.state == PullRequestState::Open)
                .map(|member| (member.number, member.head_sha.clone()))
                .collect(),
            queued,
        }
    }

    /// Updates `pull_request`'s queue state when the change covers it. Returns whether it did.
    pub(crate) fn apply(&self, pull_request: &mut PullRequest) -> bool {
        let covered = pull_request.state == PullRequestState::Open
            && pull_request.is_in_stack(&self.repository, self.stack_number)
            && self
                .open_member_heads
                .get(&pull_request.number)
                .is_some_and(|head_sha| *head_sha == pull_request.head_sha)
            && (self.queued
                || pull_request.merge_capabilities.queue_state == MergeQueueState::Queued);
        if covered {
            pull_request.merge_capabilities.queue_state = if self.queued {
                MergeQueueState::Queued
            } else {
                MergeQueueState::Unknown
            };
        }
        covered
    }
}

#[cfg(test)]
mod tests {
    use harbor_domain::{
        MergeQueueState, PullRequestStack, PullRequestStackMembership, PullRequestState, RepoId,
    };

    use super::{PullRequestPatch, StackQueueChange};
    use crate::test_fixtures::{pull_request, pull_request_numbered};

    #[test]
    fn dequeue_applies_only_to_the_queued_head() {
        let mut queued = pull_request();
        queued.merge_capabilities.queue_state = MergeQueueState::Queued;
        let patch = PullRequestPatch::Dequeued {
            head_sha: queued.head_sha.clone(),
        };

        let mut same_head = queued.clone();
        patch.apply(&mut same_head);
        assert_eq!(
            same_head.merge_capabilities.queue_state,
            MergeQueueState::Enabled
        );

        let mut new_head = queued;
        new_head.head_sha = "new-head".to_string();
        patch.apply(&mut new_head);
        assert_eq!(
            new_head.merge_capabilities.queue_state,
            MergeQueueState::Queued
        );

        let mut queue_disabled = pull_request();
        queue_disabled.merge_capabilities.queue_state = MergeQueueState::Disabled;
        patch.apply(&mut queue_disabled);
        assert_eq!(
            queue_disabled.merge_capabilities.queue_state,
            MergeQueueState::Disabled
        );
    }

    #[test]
    fn auto_merge_is_enabled_only_on_the_head_it_was_set_for() {
        let opened = pull_request();
        let patch = PullRequestPatch::AutoMergeEnabled {
            head_sha: opened.head_sha.clone(),
        };

        let mut same_head = opened.clone();
        patch.apply(&mut same_head);
        assert!(same_head.merge_capabilities.auto_merge_enabled);

        let mut new_head = opened;
        new_head.head_sha = "new-head".to_string();
        patch.apply(&mut new_head);
        assert!(!new_head.merge_capabilities.auto_merge_enabled);
    }

    fn stack_member(number: u64) -> harbor_domain::PullRequest {
        let mut member = pull_request_numbered(number);
        member.stack = Some(PullRequestStackMembership {
            number: 3,
            position: number as usize,
            size: 2,
            base_ref: "main".to_string(),
        });
        member
    }

    fn stack_change(queued: bool) -> StackQueueChange {
        let stack = PullRequestStack {
            number: 3,
            base_ref: "main".to_string(),
            pull_requests: vec![stack_member(1), stack_member(2)],
        };
        StackQueueChange::new(stack_member(1).repo, &stack, queued)
    }

    #[test]
    fn enqueued_stack_marks_its_open_members_on_their_heads() {
        let change = stack_change(true);

        let mut member = stack_member(2);
        assert!(change.apply(&mut member));
        assert_eq!(
            member.merge_capabilities.queue_state,
            MergeQueueState::Queued
        );

        let mut other_repository = stack_member(2);
        other_repository.repo = RepoId::new("acme", "other");
        let mut other_stack = stack_member(2);
        other_stack.stack.as_mut().unwrap().number = 4;
        let mut new_head = stack_member(2);
        new_head.head_sha = "new-head".to_string();
        let mut closed = stack_member(2);
        closed.state = PullRequestState::Closed;
        let mut not_a_member = stack_member(9);
        for pull_request in [
            &mut other_repository,
            &mut other_stack,
            &mut new_head,
            &mut closed,
            &mut not_a_member,
        ] {
            let before = pull_request.merge_capabilities.queue_state;
            assert!(!change.apply(pull_request));
            assert_eq!(pull_request.merge_capabilities.queue_state, before);
        }
    }

    #[test]
    fn dequeued_stack_clears_only_members_still_queued() {
        let change = stack_change(false);

        let mut queued = stack_member(1);
        queued.merge_capabilities.queue_state = MergeQueueState::Queued;
        assert!(change.apply(&mut queued));
        assert_eq!(
            queued.merge_capabilities.queue_state,
            MergeQueueState::Unknown
        );

        let mut queue_disabled = stack_member(1);
        queue_disabled.merge_capabilities.queue_state = MergeQueueState::Disabled;
        assert!(!change.apply(&mut queue_disabled));
        assert_eq!(
            queue_disabled.merge_capabilities.queue_state,
            MergeQueueState::Disabled
        );
    }
}
