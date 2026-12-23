use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

mod activity;
mod optimistic;
mod reactions;
mod reviewers;

pub use activity::{OverviewTimelineItem, overview_timeline_items};
pub use optimistic::{
    LOCAL_REVIEW_COMMENT_ID_PREFIX, LOCAL_REVIEW_THREAD_ID_PREFIX, OptimisticReviewCommentHandle,
    PendingReviewSession, apply_review_thread_state_overrides,
    increment_pending_review_comment_count, is_local_review_comment_id, is_local_review_thread_id,
    merge_optimistic_review_threads, pending_review_from_reviews,
    remove_review_comment_from_threads, review_comment_pending_sync, review_position_from_range,
    rollback_pending_review_comment_count, unresolved_review_thread_count, viewer_pending_review,
};
pub use reactions::{
    ReviewReactionKey, apply_review_reaction_overrides, review_reaction,
    set_review_comment_reaction_state,
};
pub use reviewers::{PullRequestReviewer, ReviewerStatus, pull_request_reviewers};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ReviewThreadState {
    Resolved,
    Unresolved,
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

/// A diff line picked for a review comment, by its place in the parsed diff.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewLineTarget {
    pub hunk_index: usize,
    pub line_index: usize,
    pub range: ReviewCommentRange,
}

/// The lines picked for a review comment, in the order they were picked.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewLineSelection {
    pub anchor: ReviewLineTarget,
    pub current: ReviewLineTarget,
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

/// Declares an id that review mutations take, so one kind cannot be passed as another.
macro_rules! review_node_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, Eq, PartialEq)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl<T: Into<String>> From<T> for $name {
            fn from(id: T) -> Self {
                Self(id.into())
            }
        }
    };
}

review_node_id!(
    /// The node id of a review thread.
    ReviewThreadId
);
review_node_id!(
    /// The node id of a review comment.
    ReviewCommentId
);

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
    /// The lines it was left on changed since, so it no longer anchors to the current diff.
    /// It still counts as unresolved until someone resolves it.
    #[serde(default)]
    pub is_outdated: bool,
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
