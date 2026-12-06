use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub mod changed_files;
pub mod checks;
pub mod diff;
pub mod diff_reviews;
pub mod preferences;
pub mod pull_request_filters;
pub mod pull_request_signals;
mod repository;
pub mod repository_switcher;
pub mod reviews;
pub mod stacks;
#[cfg(test)]
mod test_fixtures;
mod workflows;

pub use checks::checks_summary_from_runs;
pub use repository::{RepoId, Repository};
pub use stacks::{
    PullRequestStack, PullRequestStackMembership, StackMergeAction, StackMergeOutcome,
};
pub use workflows::{
    Workflow, WorkflowConclusion, WorkflowJob, WorkflowRun, WorkflowState, WorkflowStatus,
    WorkflowStep, job_display_name, workflow_outcome_label,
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChecksSummary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub pending: usize,
    pub skipped: usize,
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestComment {
    pub id: String,
    pub author: String,
    pub author_avatar_url: Option<String>,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FileStatus {
    Added,
    Modified,
    Removed,
    Renamed,
    Copied,
    Changed,
    Unchanged,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum FileViewedState {
    ChangedSinceViewed,
    #[default]
    Unviewed,
    Viewed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiffFile {
    pub path: String,
    pub previous_path: Option<String>,
    pub status: FileStatus,
    pub additions: u32,
    pub deletions: u32,
    pub changes: u32,
    pub patch: Option<String>,
    pub viewed_state: FileViewedState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ReviewThreadState {
    Resolved,
    Unresolved,
    Outdated,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum ReviewSide {
    Left,
    Right,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewCommentPosition {
    pub path: String,
    pub line: Option<u32>,
    pub original_line: Option<u32>,
    pub side: ReviewSide,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewCommentRange {
    pub path: String,
    pub line: u32,
    pub side: ReviewSide,
    pub start_line: Option<u32>,
    pub start_side: Option<ReviewSide>,
}

impl ReviewCommentRange {
    pub fn is_single_line(&self) -> bool {
        self.start_line.is_none() && self.start_side.is_none()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum ReactionContent {
    ThumbsUp,
    ThumbsDown,
    Laugh,
    Confused,
    Heart,
    Hooray,
    Rocket,
    Eyes,
}

impl ReactionContent {
    pub const ALL: [Self; 8] = [
        Self::ThumbsUp,
        Self::ThumbsDown,
        Self::Laugh,
        Self::Confused,
        Self::Heart,
        Self::Hooray,
        Self::Rocket,
        Self::Eyes,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ThumbsUp => "+1",
            Self::ThumbsDown => "-1",
            Self::Laugh => "laugh",
            Self::Confused => "confused",
            Self::Heart => "heart",
            Self::Hooray => "hooray",
            Self::Rocket => "rocket",
            Self::Eyes => "eyes",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewReaction {
    pub content: ReactionContent,
    pub count: usize,
    pub viewer_has_reacted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub id: String,
    pub url: Option<String>,
    pub pull_request_review_id: Option<String>,
    pub pull_request_review_node_id: Option<String>,
    pub author: String,
    pub author_avatar_url: Option<String>,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: Option<DateTime<Utc>>,
    pub position: Option<ReviewCommentPosition>,
    pub viewer_did_author: bool,
    pub viewer_can_update: bool,
    pub viewer_can_delete: bool,
    pub viewer_can_react: bool,
    pub reactions: Vec<ReviewReaction>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewThread {
    pub id: String,
    pub path: String,
    pub range: Option<ReviewCommentRange>,
    pub state: ReviewThreadState,
    pub comments: Vec<ReviewComment>,
    /// False when pagination stopped before all comments were loaded.
    #[serde(default)]
    pub comments_complete: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum PullRequestReviewState {
    Pending,
    Commented,
    Approved,
    ChangesRequested,
    Dismissed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestReview {
    pub id: String,
    pub node_id: Option<String>,
    pub author: String,
    pub author_avatar_url: Option<String>,
    pub state: PullRequestReviewState,
    pub body: Option<String>,
    pub submitted_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum CheckStatus {
    Queued,
    InProgress,
    Completed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum CheckConclusion {
    Success,
    Failure,
    Neutral,
    Cancelled,
    Skipped,
    TimedOut,
    ActionRequired,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CheckRun {
    pub id: Option<u64>,
    pub name: String,
    pub status: CheckStatus,
    pub conclusion: Option<CheckConclusion>,
    pub details_url: Option<String>,
    pub html_url: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::short_commit_sha;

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
