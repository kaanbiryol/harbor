use gpui::{AnyWindowHandle, Entity};
use harbor_domain::ReactionContent;

use crate::gpui_component::input::TextareaState;

use crate::pull_request_detail::{PullRequestDetailCacheKey, ReviewRuntimeState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReviewCommentSubmission {
    SingleComment,
    StartReview,
    AddToReview,
}

impl ReviewCommentSubmission {
    pub(crate) fn pending_status(self, number: u64) -> String {
        match self {
            Self::SingleComment => format!("Added comment locally on PR #{number}; syncing"),
            Self::StartReview => format!("Started pending review locally on PR #{number}; syncing"),
            Self::AddToReview => format!("Added review comment locally on PR #{number}; syncing"),
        }
    }

    pub(crate) fn success_status(self, number: u64) -> String {
        match self {
            Self::SingleComment => format!("Posted comment on PR #{number}"),
            Self::StartReview => format!("Started pending review on PR #{number}"),
            Self::AddToReview => format!("Added review comment on PR #{number}"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReviewThreadUiError {
    pub(crate) thread_id: String,
    pub(crate) message: String,
}

impl ReviewThreadUiError {
    pub(crate) fn message_for(error: Option<&Self>, thread_id: &str) -> Option<String> {
        error
            .filter(|error| error.thread_id == thread_id)
            .map(|error| error.message.clone())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReviewCommentUiError {
    pub(crate) comment_id: String,
    pub(crate) message: String,
}

impl ReviewCommentUiError {
    pub(crate) fn message_for(error: Option<&Self>, comment_id: &str) -> Option<String> {
        error
            .filter(|error| error.comment_id == comment_id)
            .map(|error| error.message.clone())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReviewReactionAction {
    pub(crate) comment_id: String,
    pub(crate) content: ReactionContent,
}

impl ReviewRuntimeState {
    pub(crate) fn is_submitting_review_comment(&self) -> bool {
        self.is_submitting_review_comment
    }

    pub(crate) fn start_review_comment_submission(&mut self, show_submitting: bool) {
        self.is_submitting_review_comment = show_submitting;
        self.review_composer_state.clear();
        self.review_comment_error = None;
    }

    pub(crate) fn finish_review_comment_submission(&mut self) {
        self.is_submitting_review_comment = false;
    }

    pub(crate) fn review_comment_error(&self) -> Option<&str> {
        self.review_comment_error.as_deref()
    }

    pub(crate) fn set_review_comment_error(&mut self, error: impl Into<String>) {
        self.review_comment_error = Some(error.into());
    }

    pub(crate) fn clear_review_comment_error(&mut self) {
        self.review_comment_error = None;
    }

    pub(crate) fn review_thread_reply_error(&self) -> Option<&ReviewThreadUiError> {
        self.review_thread_reply_error.as_ref()
    }

    pub(crate) fn set_review_thread_reply_error(
        &mut self,
        thread_id: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.review_thread_reply_error = Some(ReviewThreadUiError {
            thread_id: thread_id.into(),
            message: message.into(),
        });
    }

    pub(crate) fn clear_review_thread_reply_error(&mut self) {
        self.review_thread_reply_error = None;
    }

    pub(crate) fn is_submitting_review_comment_edit(&self) -> bool {
        self.is_submitting_review_comment_edit
    }

    pub(crate) fn start_review_comment_edit_submission(&mut self, comment_id: String) {
        self.is_submitting_review_comment_edit = true;
        self.review_composer_state.open_comment_edit(comment_id);
        self.review_comment_edit_error = None;
    }

    pub(crate) fn finish_review_comment_edit_submission(&mut self) {
        self.is_submitting_review_comment_edit = false;
    }

    pub(crate) fn review_comment_edit_error(&self) -> Option<&ReviewCommentUiError> {
        self.review_comment_edit_error.as_ref()
    }

    pub(crate) fn set_review_comment_edit_error(
        &mut self,
        comment_id: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.review_comment_edit_error = Some(ReviewCommentUiError {
            comment_id: comment_id.into(),
            message: message.into(),
        });
    }

    pub(crate) fn clear_review_comment_edit_error(&mut self) {
        self.review_comment_edit_error = None;
    }

    pub(crate) fn comment_action_running(&self) -> bool {
        self.review_comment_action_comment_id.is_some()
    }

    pub(crate) fn review_comment_action_comment_id(&self) -> Option<&str> {
        self.review_comment_action_comment_id.as_deref()
    }

    pub(crate) fn start_review_comment_action(&mut self, comment_id: String) {
        self.review_comment_action_comment_id = Some(comment_id);
    }

    pub(crate) fn finish_review_comment_action(&mut self) {
        self.review_comment_action_comment_id = None;
    }

    pub(crate) fn thread_action_running(&self) -> bool {
        self.review_thread_action_thread_id.is_some()
    }

    pub(crate) fn review_thread_action_thread_id(&self) -> Option<&str> {
        self.review_thread_action_thread_id.as_deref()
    }

    pub(crate) fn start_review_thread_action(&mut self, thread_id: String) {
        self.review_thread_action_thread_id = Some(thread_id);
    }

    pub(crate) fn finish_review_thread_action(&mut self) {
        self.review_thread_action_thread_id = None;
    }

    pub(crate) fn reaction_action_running(&self) -> bool {
        self.review_reaction_action.is_some()
    }

    pub(crate) fn review_reaction_action(&self) -> Option<&ReviewReactionAction> {
        self.review_reaction_action.as_ref()
    }

    pub(crate) fn start_review_reaction_action(&mut self, action: ReviewReactionAction) {
        self.review_reaction_action = Some(action);
    }

    pub(crate) fn finish_review_reaction_action(&mut self) {
        self.review_reaction_action = None;
    }

    pub(crate) fn is_submitting_pending_review(&self) -> bool {
        self.is_submitting_pending_review
    }

    pub(crate) fn start_pending_review_submission(&mut self) {
        self.is_submitting_pending_review = true;
        self.pending_review_error = None;
    }

    pub(crate) fn finish_pending_review_submission(&mut self) {
        self.is_submitting_pending_review = false;
    }

    pub(crate) fn pending_review_error(&self) -> Option<&str> {
        self.pending_review_error.as_deref()
    }

    pub(crate) fn set_pending_review_error(&mut self, error: impl Into<String>) {
        self.pending_review_error = Some(error.into());
    }

    pub(crate) fn clear_pending_review_error(&mut self) {
        self.pending_review_error = None;
    }

    /// Closes the composer and drops its errors. The markers of requests in flight stay:
    /// only the request finishing clears them.
    pub(crate) fn clear_composer(&mut self) {
        self.review_composer_state.clear();
        self.review_comment_error = None;
        self.review_thread_reply_error = None;
        self.review_comment_edit_error = None;
    }

    /// Closes a line selection or inline comment and its error. See
    /// `ReviewComposerState::clear_line_anchored`.
    pub(crate) fn clear_line_anchored_composer(&mut self) {
        self.review_composer_state.clear_line_anchored();
        self.review_comment_error = None;
    }

    /// Clears errors and the line-anchored composer for a new selection or head. A thread
    /// reply or comment edit keeps its draft: it shows only next to its own thread or comment,
    /// so it returns with its pull request. Keeps the review data generation and the composer
    /// entity so late results stay detectable as stale.
    pub(crate) fn reset_for_selection(&mut self) {
        self.pending_review_error = None;
        self.clear_line_anchored_composer();
    }

    /// Forgets the requests in flight for an account that signed out. Their results are
    /// dropped with the session, so nothing else would clear these markers.
    pub(crate) fn reset_for_account(&mut self) {
        self.pending_review_error = None;
        self.clear_composer();
        self.is_submitting_review_comment = false;
        self.is_submitting_review_comment_edit = false;
        self.is_submitting_pending_review = false;
        self.review_thread_action_thread_id = None;
        self.review_comment_action_comment_id = None;
        self.review_reaction_action = None;
        self.review_thread_state_overrides.clear();
        self.review_reaction_overrides.clear();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReviewActionCommentTarget {
    Approve,
    RequestChanges,
}

impl ReviewActionCommentTarget {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Approve => "Approve with comment",
            Self::RequestChanges => "Request changes",
        }
    }

    pub(crate) fn placeholder(self) -> &'static str {
        match self {
            Self::Approve => "Leave an approval comment…",
            Self::RequestChanges => "Describe the requested changes…",
        }
    }

    pub(crate) fn submit_label(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::RequestChanges => "Request changes",
        }
    }

    pub(crate) fn requires_body(self) -> bool {
        match self {
            Self::Approve => true,
            Self::RequestChanges => false,
        }
    }
}

pub(crate) struct ReviewActionCommentDialogState {
    pub(crate) open: Option<OpenReviewActionCommentDialog>,
    pub(crate) input: Entity<TextareaState>,
    /// The window whose dialog layer shows the dialog, for closing it without a `Window`.
    pub(crate) window: AnyWindowHandle,
}

#[cfg(test)]
impl ReviewActionCommentDialogState {
    pub(crate) fn target(&self) -> Option<ReviewActionCommentTarget> {
        self.open.as_ref().map(|open| open.target)
    }
}

#[derive(Clone)]
pub(crate) struct OpenReviewActionCommentDialog {
    pub(crate) target: ReviewActionCommentTarget,
    /// The pull request and head the dialog was opened for. Selection resets keep the dialog,
    /// so its submit checks this against what is open.
    pub(crate) pull_request: PullRequestDetailCacheKey,
}
