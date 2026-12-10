use std::{cell::OnceCell, sync::Arc};

use chrono::Utc;
use harbor_domain::{
    PullRequestComment, PullRequestReview, ReactionContent, ReviewComment, ReviewCommentPosition,
    ReviewCommentRange, ReviewThread, ReviewThreadState, diff_reviews::ReviewThreadIndex,
};

use crate::{
    load_status::LoadStatus,
    pull_request_detail::{
        PendingReviewSession,
        reviews::{
            LOCAL_REVIEW_COMMENT_ID_PREFIX, LOCAL_REVIEW_THREAD_ID_PREFIX,
            OptimisticReviewCommentHandle, increment_pending_review_comment_count,
            merge_optimistic_review_threads, pending_review_from_reviews,
            remove_review_comment_from_threads, review_position_from_range,
            rollback_pending_review_comment_count, set_review_comment_reaction_state,
            unresolved_review_thread_count,
        },
    },
};

/// Reviews, comments and threads loaded for the selected pull request. Part of
/// `SelectedPullRequestState`, so it is dropped with the rest of the selection.
#[derive(Default)]
pub(crate) struct ReviewData {
    pull_request_reviews: Arc<Vec<PullRequestReview>>,
    pull_request_comments: Arc<Vec<PullRequestComment>>,
    review_threads: Arc<Vec<ReviewThread>>,
    review_thread_index: OnceCell<Arc<ReviewThreadIndex>>,
    pending_review: Option<PendingReviewSession>,
    reviews_load: LoadStatus,
}

impl ReviewData {
    pub(crate) fn reset_reviews_load(&mut self) {
        self.reviews_load.reset();
    }

    pub(crate) fn pull_request_reviews(&self) -> &[PullRequestReview] {
        self.pull_request_reviews.as_slice()
    }

    pub(crate) fn shared_pull_request_reviews(&self) -> Arc<Vec<PullRequestReview>> {
        self.pull_request_reviews.clone()
    }

    pub(crate) fn pull_request_comments(&self) -> &[PullRequestComment] {
        self.pull_request_comments.as_slice()
    }

    pub(crate) fn shared_pull_request_comments(&self) -> Arc<Vec<PullRequestComment>> {
        self.pull_request_comments.clone()
    }

    pub(crate) fn review_threads(&self) -> &[ReviewThread] {
        self.review_threads.as_slice()
    }

    pub(crate) fn shared_review_threads(&self) -> Arc<Vec<ReviewThread>> {
        self.review_threads.clone()
    }

    pub(crate) fn review_thread_index(&self) -> Arc<ReviewThreadIndex> {
        self.review_thread_index
            .get_or_init(|| Arc::new(ReviewThreadIndex::new(&self.review_threads)))
            .clone()
    }

    fn set_review_threads(&mut self, review_threads: Arc<Vec<ReviewThread>>) {
        self.review_thread_index.take();
        self.review_threads = review_threads;
    }

    fn review_threads_mut(&mut self) -> &mut Vec<ReviewThread> {
        // Comment positions can supply anchors, so invalidate before exposing mutable data.
        self.review_thread_index.take();
        Arc::make_mut(&mut self.review_threads)
    }

    pub(crate) fn mark_reviews_stale(&mut self) {
        self.reviews_load.reset();
    }

    pub(crate) fn start_reviews_load(&mut self) {
        self.reviews_load.start();
    }

    pub(crate) fn apply_reviews_success(&mut self) {
        if self
            .review_threads
            .iter()
            .any(|thread| !thread.comments_complete)
        {
            self.reviews_load.fail("Some review comments are not loaded. Open the thread on GitHub to see the full conversation.");
        } else {
            self.reviews_load.succeed();
        }
    }

    pub(crate) fn apply_reviews_failure(&mut self, error: impl Into<String>) {
        self.reviews_load.fail(error);
    }

    pub(crate) fn reviews_loading(&self) -> bool {
        self.reviews_load.is_loading()
    }

    pub(crate) fn reviews_load_status(&self) -> LoadStatus {
        self.reviews_load.clone()
    }

    pub(crate) fn reviews_finished(&self) -> bool {
        self.reviews_load.is_finished()
    }

    pub(crate) fn should_load_reviews(&self) -> bool {
        !self.reviews_load.is_loading() && !self.reviews_load.is_finished()
    }

    pub(crate) fn reviews_error(&self) -> Option<&str> {
        self.reviews_load.error()
    }

    pub(crate) fn pending_review(&self) -> Option<&PendingReviewSession> {
        self.pending_review.as_ref()
    }

    pub(crate) fn pending_review_cloned(&self) -> Option<PendingReviewSession> {
        self.pending_review.clone()
    }

    pub(crate) fn has_pending_review(&self) -> bool {
        self.pending_review.is_some()
    }

    pub(crate) fn clear_pending_review(&mut self) {
        self.pending_review = None;
    }

    pub(crate) fn increment_pending_review_comment_count(&mut self) {
        increment_pending_review_comment_count(&mut self.pending_review);
    }

    pub(crate) fn restore_review_snapshot(
        &mut self,
        pull_request_reviews: Arc<Vec<PullRequestReview>>,
        pull_request_comments: Arc<Vec<PullRequestComment>>,
        review_threads: Arc<Vec<ReviewThread>>,
        pending_review: Option<PendingReviewSession>,
        reviews_load: LoadStatus,
    ) {
        self.pull_request_reviews = pull_request_reviews;
        self.pull_request_comments = pull_request_comments;
        self.set_review_threads(review_threads);
        self.pending_review = pending_review;
        self.reviews_load = reviews_load;
    }

    pub(crate) fn apply_loaded_review_data(
        &mut self,
        reviews: Vec<PullRequestReview>,
        pull_request_comments: Vec<PullRequestComment>,
        review_threads: Vec<ReviewThread>,
        current_user_login: Option<&str>,
        pending_review_comment_count: Option<usize>,
    ) -> usize {
        let existing_pending_review = self.pending_review.clone();
        self.pending_review = pending_review_from_reviews(
            &reviews,
            current_user_login,
            existing_pending_review.as_ref(),
            pending_review_comment_count,
        );
        self.pull_request_reviews = Arc::new(reviews);
        self.pull_request_comments = Arc::new(pull_request_comments);
        self.apply_loaded_review_threads(review_threads)
    }

    pub(crate) fn replace_pull_request_comments(
        &mut self,
        pull_request_comments: Vec<PullRequestComment>,
    ) {
        self.pull_request_comments = Arc::new(pull_request_comments);
    }

    pub(crate) fn replace_loaded_review_threads(
        &mut self,
        review_threads: Vec<ReviewThread>,
    ) -> usize {
        self.apply_loaded_review_threads(review_threads)
    }

    pub(crate) fn replace_reviews_and_loaded_threads(
        &mut self,
        reviews: Vec<PullRequestReview>,
        pull_request_comments: Vec<PullRequestComment>,
        review_threads: Vec<ReviewThread>,
    ) -> usize {
        self.pull_request_reviews = Arc::new(reviews);
        self.pull_request_comments = Arc::new(pull_request_comments);
        self.apply_loaded_review_threads(review_threads)
    }

    pub(crate) fn clear_pull_request_reviews(&mut self) {
        self.pull_request_reviews = Arc::new(Vec::new());
    }

    // The view runs `ReviewRuntimeState::settle_overrides` on loaded threads before they
    // get here, because the overrides outlive the selection and this data does not.
    fn apply_loaded_review_threads(&mut self, review_threads: Vec<ReviewThread>) -> usize {
        self.set_review_threads(Arc::new(merge_optimistic_review_threads(
            review_threads,
            self.review_threads.as_slice(),
        )));
        self.unresolved_thread_count()
    }

    pub(crate) fn unresolved_thread_count(&self) -> usize {
        unresolved_review_thread_count(&self.review_threads)
    }

    /// Returns the state the thread had, so a failed request can put it back.
    pub(crate) fn set_review_thread_state(
        &mut self,
        thread_id: &str,
        state: ReviewThreadState,
    ) -> Option<ReviewThreadState> {
        let thread = self
            .review_threads_mut()
            .iter_mut()
            .find(|thread| thread.id == thread_id)?;
        Some(std::mem::replace(&mut thread.state, state))
    }

    pub(crate) fn review_comment(&self, comment_id: &str) -> Option<&ReviewComment> {
        self.review_threads
            .iter()
            .flat_map(|thread| thread.comments.iter())
            .find(|comment| comment.id == comment_id)
    }

    pub(crate) fn review_comment_mut(&mut self, comment_id: &str) -> Option<&mut ReviewComment> {
        self.review_threads_mut()
            .iter_mut()
            .flat_map(|thread| thread.comments.iter_mut())
            .find(|comment| comment.id == comment_id)
    }

    pub(crate) fn remove_review_comment(&mut self, comment_id: &str) {
        remove_review_comment_from_threads(self.review_threads_mut(), comment_id);
    }

    pub(crate) fn rollback_pending_review_comment_count(
        &mut self,
        previous_pending_review: Option<&PendingReviewSession>,
    ) {
        rollback_pending_review_comment_count(&mut self.pending_review, previous_pending_review);
    }

    pub(crate) fn set_pending_review(&mut self, pending_review: PendingReviewSession) {
        self.pending_review = Some(pending_review);
    }

    pub(crate) fn set_review_comment_reaction(
        &mut self,
        comment_id: &str,
        content: ReactionContent,
        viewer_has_reacted: bool,
    ) {
        if let Some(comment) = self.review_comment_mut(comment_id) {
            set_review_comment_reaction_state(comment, content, viewer_has_reacted);
        }
    }
}

impl ReviewData {
    /// `sequence` comes from `ReviewRuntimeState::next_local_review_comment_sequence`, which
    /// keeps local ids unique across selections.
    pub(crate) fn insert_optimistic_review_thread(
        &mut self,
        sequence: u64,
        range: ReviewCommentRange,
        body: String,
        author: Option<&str>,
    ) -> OptimisticReviewCommentHandle {
        let comment_id = format!("{LOCAL_REVIEW_COMMENT_ID_PREFIX}{sequence}");
        let comment = optimistic_review_comment(
            comment_id.clone(),
            Some(review_position_from_range(&range)),
            body,
            author,
        );

        self.review_threads_mut().push(ReviewThread {
            comments_complete: true,
            is_outdated: false,
            id: format!("{LOCAL_REVIEW_THREAD_ID_PREFIX}{sequence}"),
            path: range.path.clone(),
            range: Some(range),
            state: ReviewThreadState::Unresolved,
            comments: vec![comment],
        });

        OptimisticReviewCommentHandle { comment_id }
    }

    pub(crate) fn append_optimistic_review_reply(
        &mut self,
        sequence: u64,
        thread_id: &str,
        body: String,
        author: Option<&str>,
    ) -> Option<OptimisticReviewCommentHandle> {
        let thread_index = self
            .review_threads
            .iter()
            .position(|thread| thread.id == thread_id)?;

        let position = self.review_threads[thread_index]
            .range
            .as_ref()
            .map(review_position_from_range)
            .or_else(|| {
                self.review_threads[thread_index]
                    .comments
                    .iter()
                    .find_map(|comment| comment.position.clone())
            });
        let comment_id = format!("{LOCAL_REVIEW_COMMENT_ID_PREFIX}{sequence}");
        let comment = optimistic_review_comment(comment_id.clone(), position, body, author);

        self.review_threads_mut()[thread_index]
            .comments
            .push(comment);

        Some(OptimisticReviewCommentHandle { comment_id })
    }
}

fn optimistic_review_comment(
    id: String,
    position: Option<ReviewCommentPosition>,
    body: String,
    author: Option<&str>,
) -> ReviewComment {
    ReviewComment {
        id,
        url: None,
        pull_request_review_id: None,
        pull_request_review_node_id: None,
        author: author.unwrap_or("you").to_string(),
        author_avatar_url: None,
        body,
        created_at: Utc::now(),
        updated_at: None,
        position,
        viewer_did_author: true,
        viewer_can_update: false,
        viewer_can_delete: false,
        viewer_can_react: false,
        reactions: Vec::new(),
    }
}
