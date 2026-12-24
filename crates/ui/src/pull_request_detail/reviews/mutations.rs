mod comments;
mod reactions;
mod submissions;
mod threads;

use std::future::Future;

use gpui::Context;
use harbor_domain::ReviewCommentRange;

use crate::pull_request_detail::{
    PendingReviewSession, PullRequestDetailCacheKey, PullRequestDetailView,
    reviews::OptimisticReviewCommentHandle,
};

impl PullRequestDetailView {
    /// Sends a review mutation for the pull request `detail_key` names. `settle` gets the
    /// result and whether that pull request is still the open one at the same head. GitHub's
    /// version then replaces the local one: at once, or when that pull request is opened again.
    fn spawn_review_mutation<T: Send + 'static>(
        &self,
        detail_key: PullRequestDetailCacheKey,
        context: &'static str,
        request: impl Future<Output = harbor_github::Result<T>> + Send + 'static,
        settle: impl FnOnce(&mut Self, harbor_github::Result<T>, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.spawn_for_pull_request(
            detail_key.clone(),
            context,
            request,
            move |view, result, is_still_selected, cx| {
                let succeeded = result.is_ok();
                settle(view, result, is_still_selected, cx);
                if !is_still_selected {
                    view.account.detail_cache.mark_reviews_stale(&detail_key);
                }
                // At a new head the local change is still shown, so a failure reloads there too.
                if view.is_open_pull_request(detail_key.pull_request())
                    && (succeeded || !is_still_selected)
                {
                    view.load_selected_review_data(cx);
                }
            },
            cx,
        )
        .detach();
    }

    fn remove_optimistic_review_comment_for_detail(
        &mut self,
        detail_key: &PullRequestDetailCacheKey,
        comment_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.selected_pull_request_matches(detail_key) {
            self.selected.reviews.remove_review_comment(comment_id);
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
            self.selected
                .reviews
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
            self.selected
                .reviews
                .set_pending_review(pending_review.clone());
        }

        self.account
            .detail_cache
            .set_pending_review(detail_key, pending_review);
    }

    fn clear_pending_review_for_detail(&mut self, detail_key: &PullRequestDetailCacheKey) {
        if self.selected_pull_request_matches(detail_key) {
            self.selected.reviews.clear_pending_review();
        }

        self.account.detail_cache.clear_pending_review(detail_key);
    }

    fn insert_optimistic_review_thread(
        &mut self,
        range: ReviewCommentRange,
        body: String,
        cx: &mut Context<Self>,
    ) -> OptimisticReviewCommentHandle {
        let sequence = self.review_state.next_local_review_comment_sequence();
        let handle = self.selected.reviews.insert_optimistic_review_thread(
            sequence,
            range,
            body,
            self.context.login.as_deref(),
        );
        self.sync_unresolved_thread_count(cx);
        handle
    }
}
