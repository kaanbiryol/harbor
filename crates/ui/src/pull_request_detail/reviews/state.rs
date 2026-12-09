use std::collections::HashMap;

use harbor_domain::{ReviewThread, ReviewThreadState};

use crate::pull_request_detail::{
    ReviewCommentUiError, ReviewComposerState, ReviewReactionAction, ReviewReactionKey,
    ReviewThreadUiError,
    reviews::{apply_review_reaction_overrides, apply_review_thread_state_overrides},
};

/// Review state that outlives the selection: the composer, the requests in flight and what
/// they changed ahead of GitHub. The loaded reviews themselves are in `ReviewData`.
pub(crate) struct ReviewRuntimeState {
    pub(crate) review_composer_state: ReviewComposerState,
    pub(super) is_submitting_review_comment: bool,
    pub(super) is_submitting_review_thread_reply: bool,
    pub(super) is_submitting_review_comment_edit: bool,
    pub(super) is_submitting_pending_review: bool,
    pub(super) review_thread_action_thread_id: Option<String>,
    pub(super) review_comment_action_comment_id: Option<String>,
    pub(super) review_reaction_action: Option<ReviewReactionAction>,
    review_thread_state_overrides: HashMap<String, ReviewThreadState>,
    review_reaction_overrides: HashMap<ReviewReactionKey, bool>,
    pub(super) review_comment_error: Option<String>,
    pub(super) review_thread_reply_error: Option<ReviewThreadUiError>,
    pub(super) review_comment_edit_error: Option<ReviewCommentUiError>,
    pub(super) pending_review_error: Option<String>,
    local_review_comment_sequence: u64,
    review_data_generation: u64,
}

impl ReviewRuntimeState {
    pub(crate) fn new(review_composer_state: ReviewComposerState) -> Self {
        Self {
            review_composer_state,
            is_submitting_review_comment: false,
            is_submitting_review_thread_reply: false,
            is_submitting_review_comment_edit: false,
            is_submitting_pending_review: false,
            review_thread_action_thread_id: None,
            review_comment_action_comment_id: None,
            review_reaction_action: None,
            review_thread_state_overrides: HashMap::new(),
            review_reaction_overrides: HashMap::new(),
            review_comment_error: None,
            review_thread_reply_error: None,
            review_comment_edit_error: None,
            pending_review_error: None,
            local_review_comment_sequence: 0,
            review_data_generation: 0,
        }
    }

    pub(crate) fn set_review_thread_state_override(
        &mut self,
        thread_id: String,
        state: ReviewThreadState,
    ) {
        self.review_thread_state_overrides.insert(thread_id, state);
    }

    pub(crate) fn remove_review_thread_state_override(&mut self, thread_id: &str) {
        self.review_thread_state_overrides.remove(thread_id);
    }

    pub(crate) fn set_review_reaction_override(
        &mut self,
        key: ReviewReactionKey,
        viewer_has_reacted: bool,
    ) {
        self.review_reaction_overrides
            .insert(key, viewer_has_reacted);
    }

    pub(crate) fn remove_review_reaction_override(&mut self, key: &ReviewReactionKey) {
        self.review_reaction_overrides.remove(key);
    }

    pub(crate) fn next_review_data_generation(&mut self) -> u64 {
        self.review_data_generation = self.review_data_generation.saturating_add(1);
        self.review_data_generation
    }

    pub(crate) fn review_data_generation(&self) -> u64 {
        self.review_data_generation
    }

    /// Applies the overrides to freshly loaded threads and forgets the ones GitHub now
    /// agrees with.
    pub(crate) fn settle_overrides(&mut self, review_threads: &mut [ReviewThread]) {
        for thread_id in
            apply_review_thread_state_overrides(review_threads, &self.review_thread_state_overrides)
        {
            self.review_thread_state_overrides.remove(&thread_id);
        }
        for key in apply_review_reaction_overrides(review_threads, &self.review_reaction_overrides)
        {
            self.review_reaction_overrides.remove(&key);
        }
    }

    pub(crate) fn next_local_review_comment_sequence(&mut self) -> u64 {
        self.local_review_comment_sequence = self.local_review_comment_sequence.saturating_add(1);
        self.local_review_comment_sequence
    }
}
