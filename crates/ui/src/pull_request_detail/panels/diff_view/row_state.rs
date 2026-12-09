use std::sync::Arc;

use crate::gpui_component::input::TextareaState;
use gpui::{Entity, SharedString};
use harbor_domain::ReviewThread;

use crate::pull_request_detail::panels::ReviewRowFrameState;
use crate::pull_request_detail::{
    PendingReviewSession, PullRequestDetailView, ReviewCommentUiError, ReviewComposer,
    ReviewLineSelection, ReviewReactionAction, ReviewThreadUiError,
};
use harbor_domain::diff_reviews::ReviewThreadIndex;

pub(super) struct DiffRowRenderState<'a> {
    pub(super) review_threads: &'a [ReviewThread],
    pub(super) review_thread_index: Arc<ReviewThreadIndex>,
    pub(super) review_composer: Option<&'a ReviewComposer>,
    pub(super) review_line_selection: Option<&'a ReviewLineSelection>,
    pub(super) pending_review: Option<&'a PendingReviewSession>,
    pub(super) review_comment_input: Entity<TextareaState>,
    pub(super) review_comment_body_empty: bool,
    pub(super) is_submitting_review_comment: bool,
    pub(super) review_comment_error: Option<&'a str>,
    pub(super) active_review_thread_reply: Option<&'a str>,
    pub(super) review_thread_reply_input: Entity<TextareaState>,
    pub(super) review_thread_reply_body_empty: bool,
    pub(super) is_submitting_review_thread_reply: bool,
    pub(super) review_thread_reply_error: Option<&'a ReviewThreadUiError>,
    pub(super) review_thread_action_thread_id: Option<&'a str>,
    pub(super) active_review_comment_edit: Option<&'a str>,
    pub(super) review_comment_edit_input: Entity<TextareaState>,
    pub(super) review_comment_edit_body_empty: bool,
    pub(super) is_submitting_review_comment_edit: bool,
    pub(super) review_comment_edit_error: Option<&'a ReviewCommentUiError>,
    pub(super) review_comment_action_comment_id: Option<&'a str>,
    pub(super) review_reaction_action: Option<&'a ReviewReactionAction>,
    pub(super) active_file: usize,
    pub(super) view_entity: Entity<PullRequestDetailView>,
    pub(super) mono_font_family: SharedString,
    pub(super) code_font_size: f32,
    pub(super) wrap_lines: bool,
}

impl<'a> DiffRowRenderState<'a> {
    pub(super) fn from_view(
        view: &'a PullRequestDetailView,
        frame: &ReviewRowFrameState,
        view_entity: Entity<PullRequestDetailView>,
        review_thread_index: Arc<ReviewThreadIndex>,
    ) -> Self {
        Self {
            review_threads: view.selected.reviews.review_threads(),
            review_thread_index,
            review_composer: view.review_state.review_composer_state.inline_composer(),
            review_line_selection: view.review_state.review_composer_state.line_selection(),
            pending_review: view.selected.reviews.pending_review(),
            review_comment_input: view
                .review_state
                .review_composer_state
                .comment_input
                .clone(),
            review_comment_body_empty: frame.review_comment_body_empty,
            is_submitting_review_comment: view.review_state.is_submitting_review_comment(),
            review_comment_error: view.review_state.review_comment_error(),
            active_review_thread_reply: view
                .review_state
                .review_composer_state
                .active_thread_reply(),
            review_thread_reply_input: view
                .review_state
                .review_composer_state
                .thread_reply_input
                .clone(),
            review_thread_reply_body_empty: frame.review_thread_reply_body_empty,
            is_submitting_review_thread_reply: view
                .review_state
                .is_submitting_review_thread_reply(),
            review_thread_reply_error: view.review_state.review_thread_reply_error(),
            review_thread_action_thread_id: view.review_state.review_thread_action_thread_id(),
            active_review_comment_edit: view
                .review_state
                .review_composer_state
                .active_comment_edit(),
            review_comment_edit_input: view
                .review_state
                .review_composer_state
                .comment_edit_input
                .clone(),
            review_comment_edit_body_empty: frame.review_comment_edit_body_empty,
            is_submitting_review_comment_edit: view
                .review_state
                .is_submitting_review_comment_edit(),
            review_comment_edit_error: view.review_state.review_comment_edit_error(),
            review_comment_action_comment_id: view.review_state.review_comment_action_comment_id(),
            review_reaction_action: view.review_state.review_reaction_action(),
            active_file: view.active_file_index(),
            view_entity,
            mono_font_family: frame.mono_font_family.clone(),
            code_font_size: view.context.preferences.code_font_size,
            wrap_lines: view.context.preferences.wrap_diff_lines,
        }
    }
}
