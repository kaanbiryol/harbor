mod comments;
mod reactions;
mod submissions;
mod threads;

use gpui::Context;
use harbor_domain::ReviewCommentRange;

use crate::{
    pull_request_detail::{
        PendingReviewSession, PullRequestDetailView, reviews::OptimisticReviewCommentHandle,
    },
    workspace::PullRequestDetailCacheKey,
};

impl PullRequestDetailView {
    fn remove_optimistic_review_comment_for_detail(
        &mut self,
        detail_key: &PullRequestDetailCacheKey,
        comment_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.selected_pull_request_matches(detail_key) {
            self.review_state.remove_review_comment(comment_id);
            self.sync_unresolved_thread_count(cx);
        }

        self.account
            .detail_cache
            .remove_optimistic_comment(detail_key, comment_id);
    }

    fn rollback_pending_review_comment_count_for_detail(
        &mut self,
        detail_key: &PullRequestDetailCacheKey,
        previous_pending_review: Option<&PendingReviewSession>,
    ) {
        if self.selected_pull_request_matches(detail_key) {
            self.review_state
                .rollback_pending_review_comment_count(previous_pending_review);
        }

        self.account
            .detail_cache
            .rollback_pending_review_comment_count(detail_key, previous_pending_review);
    }

    fn set_pending_review_for_detail(
        &mut self,
        detail_key: &PullRequestDetailCacheKey,
        pending_review: PendingReviewSession,
    ) {
        if self.selected_pull_request_matches(detail_key) {
            self.review_state.set_pending_review(pending_review.clone());
        }

        self.account
            .detail_cache
            .set_pending_review(detail_key, pending_review);
    }

    fn insert_optimistic_review_thread(
        &mut self,
        range: ReviewCommentRange,
        body: String,
        cx: &mut Context<Self>,
    ) -> OptimisticReviewCommentHandle {
        let handle = self.review_state.insert_optimistic_review_thread(
            range,
            body,
            self.account.login.as_deref(),
        );
        self.sync_unresolved_thread_count(cx);
        handle
    }
}
