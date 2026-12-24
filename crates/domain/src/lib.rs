use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub mod changed_files;
pub mod checks;
pub mod diff;
pub mod diff_reviews;
pub mod in_progress;
pub mod notifications;
pub mod pages;
pub mod preferences;
pub mod pull_request_filters;
pub mod pull_request_signals;
mod repository;
pub mod repository_switcher;
pub mod reviews;
pub mod stacks;
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used, reason = "fixtures only build test data")]
pub mod test_fixtures;
mod workflows;

pub use checks::{
    CheckConclusion, CheckRun, CheckStatus, ChecksSummary, check_outcome_label,
    checks_summary_from_runs,
};
pub use diff::{DiffFile, FileStatus, FileViewedState};
pub use in_progress::PanelTab;
pub use repository::{PullRequestRef, RepoId, Repository};
pub use reviews::{
    PullRequestReview, PullRequestReviewState, ReactionContent, ReviewComment, ReviewCommentId,
    ReviewCommentPosition, ReviewCommentRange, ReviewLineSelection, ReviewLineTarget,
    ReviewReaction, ReviewSide, ReviewThread, ReviewThreadId, ReviewThreadState,
};
pub use stacks::{
    PullRequestStack, PullRequestStackMembership, StackMemberStatus, StackMergeAction,
    StackMergeBlocker, StackMergeOutcome, stack_member_status,
};
pub use workflows::{
    Workflow, WorkflowJob, WorkflowRun, WorkflowState, WorkflowStep, dispatchable_workflow_run,
    failed_or_first_workflow_run, job_display_name,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestPerson {
    pub login: String,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestCommit {
    pub sha: String,
    pub message: String,
    pub author: String,
    pub author_avatar_url: Option<String>,
    pub authored_at: Option<DateTime<Utc>>,
}

impl PullRequestCommit {
    pub fn subject(&self) -> &str {
        self.message.lines().next().unwrap_or_default()
    }
}

pub fn short_commit_sha(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestTeam {
    pub name: String,
    pub slug: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PullRequestMetadataOptions {
    pub reviewers: Vec<PullRequestPerson>,
    pub assignees: Vec<PullRequestPerson>,
    pub labels: Vec<Label>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullRequestEnrichment {
    pub node_id: String,
    pub review_decision: Option<ReviewDecision>,
    pub merge_state: Option<MergeState>,
    pub checks_summary: ChecksSummary,
    pub merge_capabilities: PullRequestMergeCapabilities,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmitPullRequestReviewEvent {
    Approve,
    Comment,
    RequestChanges,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum PullRequestState {
    Open,
    Closed,
    Merged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ReviewDecision {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MergeState {
    Clean,
    Dirty,
    Blocked,
    Behind,
    Unknown,
}

impl MergeState {
    /// GitHub reports `UNKNOWN`, or nothing, while it is still computing the merge state, so
    /// the last known state is the better answer until it finishes.
    pub fn latest_known(incoming: Option<Self>, known: Option<Self>) -> Option<Self> {
        match incoming {
            None | Some(Self::Unknown) => known.or(incoming),
            incoming => incoming,
        }
    }
}

/// Gives each of `pull_requests` whose merge state GitHub is still computing the one it has in
/// `known`, so the state coming back does not count as a change.
pub fn keep_known_merge_states(pull_requests: &mut [PullRequest], known: &[PullRequest]) {
    let known_states = known
        .iter()
        .map(|known| ((&known.repo, known.number), known.merge_state))
        .collect::<HashMap<_, _>>();
    for pull_request in pull_requests {
        if let Some(known) = known_states.get(&(&pull_request.repo, pull_request.number)) {
            pull_request.merge_state = MergeState::latest_known(pull_request.merge_state, *known);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MergeMethod {
    Merge,
    Squash,
    Rebase,
}

impl MergeMethod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Merge => "Create a merge commit",
            Self::Squash => "Squash and merge",
            Self::Rebase => "Rebase and merge",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum MergeQueueState {
    #[default]
    Unknown,
    Disabled,
    Enabled,
    Queued,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestMergeCapabilities {
    pub queue_state: MergeQueueState,
    pub auto_merge_enabled: bool,
    pub viewer_can_queue: bool,
    pub viewer_can_merge_as_admin: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequest {
    pub repo: RepoId,
    pub node_id: String,
    pub number: u64,
    pub title: String,
    pub body: Option<String>,
    pub author: String,
    #[serde(default)]
    pub author_avatar_url: Option<String>,
    pub url: String,
    pub state: PullRequestState,
    pub is_draft: bool,
    pub head_ref: String,
    pub base_ref: String,
    pub head_sha: String,
    /// The head branch lives in a fork, which the base repository cannot build by name.
    #[serde(default)]
    pub is_cross_repository: bool,
    pub review_decision: Option<ReviewDecision>,
    pub merge_state: Option<MergeState>,
    #[serde(default)]
    pub merge_capabilities: PullRequestMergeCapabilities,
    #[serde(default)]
    pub stack: Option<PullRequestStackMembership>,
    pub labels: Vec<Label>,
    pub assignees: Vec<PullRequestPerson>,
    pub requested_reviewers: Vec<PullRequestPerson>,
    pub requested_teams: Vec<PullRequestTeam>,
    pub checks_summary: ChecksSummary,
    pub unresolved_threads: usize,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

impl PullRequest {
    pub fn reference(&self) -> PullRequestRef {
        self.repo.pull_request(self.number)
    }

    /// Whether `other` is the same pull request, whatever its head or state.
    pub fn is_same_pull_request(&self, other: &PullRequest) -> bool {
        self.number == other.number && self.repo == other.repo
    }

    /// Whether this pull request belongs to stack `stack_number` in `repo`.
    pub fn is_in_stack(&self, repo: &RepoId, stack_number: u64) -> bool {
        &self.repo == repo
            && self
                .stack
                .as_ref()
                .is_some_and(|membership| membership.number == stack_number)
    }

    /// REST responses leave out the review, merge and checks fields that GraphQL rows carry,
    /// and the thread count the thread load sets. A response for the same head keeps them
    /// from the copy already known.
    pub fn keep_row_fields_from(&mut self, known: &PullRequest) {
        if self.created_at.is_none() {
            self.created_at = known.created_at;
        }
        if self.head_sha != known.head_sha {
            return;
        }
        if self.node_id.is_empty() {
            self.node_id = known.node_id.clone();
        }
        self.review_decision = self.review_decision.or(known.review_decision);
        self.merge_state = MergeState::latest_known(self.merge_state, known.merge_state);
        self.checks_summary = known.checks_summary;
        self.merge_capabilities = known.merge_capabilities;
        if self.unresolved_threads == 0 {
            self.unresolved_threads = known.unresolved_threads;
        }
    }

    /// Inbox search rows leave out the description, review requests and thread count, and
    /// the labels unless a filter needs them; the detail load fetches them. A refreshed row of
    /// the open pull request takes them from it.
    pub fn fill_detail_fields_from(&mut self, detail: PullRequest) {
        if self.body.is_none() {
            self.body = detail.body;
        }
        if self.labels.is_empty() {
            self.labels = detail.labels;
        }
        if self.requested_reviewers.is_empty() {
            self.requested_reviewers = detail.requested_reviewers;
        }
        if self.requested_teams.is_empty() {
            self.requested_teams = detail.requested_teams;
        }
        if self.unresolved_threads == 0 {
            self.unresolved_threads = detail.unresolved_threads;
        }
    }

    /// Applies the review and merge fields loaded after the row. Returns whether any changed.
    pub fn apply_enrichment(&mut self, enrichment: PullRequestEnrichment) -> bool {
        let merge_state = MergeState::latest_known(enrichment.merge_state, self.merge_state);
        let changed = self.review_decision != enrichment.review_decision
            || self.merge_state != merge_state
            || self.checks_summary != enrichment.checks_summary
            || self.merge_capabilities != enrichment.merge_capabilities;
        self.review_decision = enrichment.review_decision;
        self.merge_state = merge_state;
        self.checks_summary = enrichment.checks_summary;
        self.merge_capabilities = enrichment.merge_capabilities;
        changed
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestComment {
    pub id: String,
    pub author: String,
    pub author_avatar_url: Option<String>,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::{
        MergeState, PullRequestStackMembership, RepoId, ReviewDecision, short_commit_sha,
        test_fixtures::pull_request_numbered,
    };

    #[test]
    fn pull_request_identity_ignores_head_and_state() {
        let pull_request = pull_request_numbered(7);
        let mut moved = pull_request.clone();
        moved.head_sha = "new-head".to_string();
        moved.title = "Renamed".to_string();
        assert!(pull_request.is_same_pull_request(&moved));
        assert!(pull_request.reference().refers_to(&moved));

        let other_number = pull_request_numbered(8);
        assert!(!pull_request.is_same_pull_request(&other_number));
        assert!(!pull_request.reference().refers_to(&other_number));

        let mut other_repo = pull_request.clone();
        other_repo.repo = RepoId::new("acme", "other");
        assert!(!pull_request.is_same_pull_request(&other_repo));
        assert!(!pull_request.reference().refers_to(&other_repo));
    }

    #[test]
    fn stack_membership_needs_the_same_repository_and_stack() {
        let mut pull_request = pull_request_numbered(7);
        let repo = pull_request.repo.clone();
        assert!(!pull_request.is_in_stack(&repo, 3));

        pull_request.stack = Some(PullRequestStackMembership {
            number: 3,
            position: 1,
            size: 2,
            base_ref: "main".to_string(),
        });
        assert!(pull_request.is_in_stack(&repo, 3));
        assert!(!pull_request.is_in_stack(&repo, 4));
        assert!(!pull_request.is_in_stack(&RepoId::new("acme", "other"), 3));
    }

    #[test]
    fn row_fields_are_kept_only_for_the_same_head() {
        let mut known = pull_request_numbered(7);
        known.review_decision = Some(ReviewDecision::Approved);
        known.merge_state = Some(MergeState::Clean);
        known.unresolved_threads = 2;
        let mut response = pull_request_numbered(7);
        response.review_decision = None;
        response.merge_state = Some(MergeState::Unknown);
        response.created_at = None;

        let mut same_head = response.clone();
        same_head.keep_row_fields_from(&known);
        assert_eq!(same_head.review_decision, Some(ReviewDecision::Approved));
        assert_eq!(same_head.merge_state, Some(MergeState::Clean));
        assert_eq!(same_head.unresolved_threads, 2);
        assert_eq!(same_head.created_at, known.created_at);

        let mut new_head = response;
        new_head.head_sha = "new-head".to_string();
        new_head.keep_row_fields_from(&known);
        assert_eq!(new_head.review_decision, None);
        assert_eq!(new_head.merge_state, Some(MergeState::Unknown));
        assert_eq!(new_head.created_at, known.created_at);
    }

    #[test]
    fn short_commit_sha_limits_full_hashes_to_seven_characters() {
        assert_eq!(
            short_commit_sha("ffe970011a044b2d6aa767d1608993b9c94d690e"),
            "ffe9700"
        );
    }

    #[test]
    fn short_commit_sha_preserves_short_hashes() {
        assert_eq!(short_commit_sha("abc123"), "abc123");
    }
}
