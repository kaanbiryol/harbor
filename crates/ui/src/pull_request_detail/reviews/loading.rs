use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, unbounded},
};
use gpui::Context;
use harbor_domain::{PullRequestComment, PullRequestRef, PullRequestReview, ReviewThread};
use harbor_sync::{
    PullRequestReviewRefresh, PullRequestReviewRefreshRequest, SyncTarget,
    refresh_pull_request_reviews,
};

use crate::pull_request_detail::{
    PullRequestDetailCacheKey, PullRequestDetailView, PullRequestPatch, SelectedPullRequestTaskKind,
};

#[derive(Clone, Debug)]
pub(in crate::pull_request_detail) struct ReviewDataLoadTarget {
    pull_request: PullRequestRef,
    head_sha: String,
    generation: u64,
}

impl ReviewDataLoadTarget {
    pub(in crate::pull_request_detail) fn new(
        pull_request: PullRequestRef,
        head_sha: impl Into<String>,
        generation: u64,
    ) -> Self {
        Self {
            pull_request,
            head_sha: head_sha.into(),
            generation,
        }
    }

    fn detail_key(&self) -> PullRequestDetailCacheKey {
        PullRequestDetailCacheKey::new(self.pull_request.clone(), self.head_sha.clone())
    }
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn apply_loaded_review_data(
        &mut self,
        reviews: Vec<PullRequestReview>,
        pull_request_comments: Vec<PullRequestComment>,
        mut review_threads: Vec<ReviewThread>,
        current_user_login: Option<String>,
        pending_review_comment_count: Option<usize>,
        cx: &mut Context<Self>,
    ) -> usize {
        self.review_state.settle_overrides(&mut review_threads);
        let unresolved_count = self.update_overview_review_data(move |review_data| {
            review_data.apply_loaded_review_data(
                reviews,
                pull_request_comments,
                review_threads,
                current_user_login.as_deref(),
                pending_review_comment_count,
            )
        });

        self.set_selected_unresolved_thread_count(unresolved_count, cx);
        unresolved_count
    }

    pub(in crate::pull_request_detail) fn replace_pull_request_comments(
        &mut self,
        pull_request_comments: Vec<PullRequestComment>,
    ) {
        self.update_overview_review_data(move |review_data| {
            review_data.replace_pull_request_comments(pull_request_comments);
        });
    }

    pub(in crate::pull_request_detail) fn replace_loaded_review_threads(
        &mut self,
        mut review_threads: Vec<ReviewThread>,
        cx: &mut Context<Self>,
    ) {
        self.review_state.settle_overrides(&mut review_threads);
        let unresolved_count = self.update_overview_review_data(move |review_data| {
            review_data.replace_loaded_review_threads(review_threads)
        });
        self.set_selected_unresolved_thread_count(unresolved_count, cx);
    }

    pub(in crate::pull_request_detail) fn replace_reviews_and_loaded_threads(
        &mut self,
        reviews: Vec<PullRequestReview>,
        pull_request_comments: Vec<PullRequestComment>,
        mut review_threads: Vec<ReviewThread>,
        cx: &mut Context<Self>,
    ) {
        self.review_state.settle_overrides(&mut review_threads);
        let unresolved_count = self.update_overview_review_data(move |review_data| {
            review_data.replace_reviews_and_loaded_threads(
                reviews,
                pull_request_comments,
                review_threads,
            )
        });
        self.set_selected_unresolved_thread_count(unresolved_count, cx);
    }

    pub(in crate::pull_request_detail) fn sync_unresolved_thread_count(
        &mut self,
        cx: &mut Context<Self>,
    ) -> usize {
        let unresolved_count = self.selected.reviews.unresolved_thread_count();
        self.set_selected_unresolved_thread_count(unresolved_count, cx);
        unresolved_count
    }

    fn set_selected_unresolved_thread_count(
        &mut self,
        unresolved_count: usize,
        cx: &mut Context<Self>,
    ) {
        self.update_selected_pull_request(
            PullRequestPatch::UnresolvedThreads(unresolved_count),
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn load_selected_review_data(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(pull_request) = self.selected_pull_request().cloned() else {
            return;
        };
        self.mark_active_inbox_stale(cx);
        let number = pull_request.number;

        self.selected.reviews.start_reviews_load();
        self.set_status(format!("Refreshing review data for PR #{number}"), cx);

        let review_data_generation = self.review_state.next_review_data_generation();
        let target = ReviewDataLoadTarget::new(
            pull_request.reference(),
            pull_request.head_sha,
            review_data_generation,
        );

        self.spawn_review_data_loader(target, ReviewDataLoadMode::Refresh, cx);
    }

    pub(in crate::pull_request_detail) fn spawn_review_data_loader(
        &mut self,
        target: ReviewDataLoadTarget,
        mode: ReviewDataLoadMode,
        cx: &mut Context<Self>,
    ) {
        self.selected.reviews.start_reviews_load();
        let cached_current_user_login = self.context.login.clone();
        let existing_pending_review = self.selected.reviews.pending_review_cloned();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        tracing::info!(
            repository = %target.pull_request.repo.full_name(),
            pull_request = target.pull_request.number,
            mode = ?mode,
            "github graphql source: selected pull request review threads"
        );
        let (thread_page_sender, thread_page_receiver) = unbounded::<Vec<ReviewThread>>();
        self.spawn_partial_review_thread_updates(target.clone(), thread_page_receiver, cx);
        let load = {
            let target = target.clone();
            async move {
                let on_thread_page = |threads: &[ReviewThread]| {
                    if thread_page_sender.unbounded_send(threads.to_vec()).is_err() {
                        tracing::debug!("review thread page arrived after its loader was dropped");
                    }
                };
                refresh_pull_request_reviews(
                    github_api.as_ref(),
                    PullRequestReviewRefreshRequest {
                        store: store.as_ref(),
                        pull_request: &target.pull_request,
                        head_sha: &target.head_sha,
                        cached_current_user: cached_current_user_login,
                        existing_pending_review: existing_pending_review.as_ref(),
                        on_thread_page: &on_thread_page,
                    },
                )
                .await
            }
        };
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Reviews,
            target.detail_key(),
            mode.update_error_log_message(),
            load,
            move |view, refresh, cx| {
                if view.review_state.review_data_generation() == target.generation {
                    view.apply_review_refresh(refresh, &target, mode, cx);
                }
            },
            cx,
        );
    }

    fn spawn_partial_review_thread_updates(
        &mut self,
        target: ReviewDataLoadTarget,
        mut thread_pages: UnboundedReceiver<Vec<ReviewThread>>,
        cx: &mut Context<Self>,
    ) {
        let detail_key = target.detail_key();
        cx.spawn(async move |this, cx| {
            while let Some(threads) = thread_pages.next().await {
                let update = this.update(cx, |view, cx| {
                    // Only fill an empty or shorter list, so a refresh never swaps a complete
                    // set of threads for a partial one.
                    if view.review_state.review_data_generation() == target.generation
                        && view.selected.reviews.reviews_loading()
                        && view.selected_pull_request_matches(&detail_key)
                        && threads.len() > view.selected.reviews.review_threads().len()
                    {
                        view.replace_loaded_review_threads(threads, cx);
                        view.sync_diff_list_items(cx);
                        cx.notify();
                    }
                });
                if update.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_review_refresh(
        &mut self,
        refresh: PullRequestReviewRefresh,
        target: &ReviewDataLoadTarget,
        mode: ReviewDataLoadMode,
        cx: &mut Context<Self>,
    ) {
        self.report_cache_error(refresh.cache_error, cx);
        let failed_part = [
            refresh.reviews.as_ref().err(),
            refresh.threads.as_ref().err(),
            refresh.comments.as_ref().err(),
        ]
        .into_iter()
        .flatten()
        .next();
        // A failed refresh keeps the review data already shown rather than mixing in empty
        // parts.
        if let Some(error) = failed_part
            && !self.selected.unfilled_sections().reviews
        {
            self.mark_sync_failure(SyncTarget::SelectedPullRequestReviews, cx);
            self.selected.reviews.apply_reviews_success();
            self.set_status(
                format!(
                    "{}: {error}",
                    mode.failed_status(target.pull_request.number)
                ),
                cx,
            );
            return;
        }
        let incomplete_comments = refresh
            .threads
            .as_ref()
            .is_ok_and(|threads| threads.iter().any(|thread| !thread.comments_complete));
        let mut review_error = incomplete_comments.then(|| "Some review comments are not loaded because the pagination limit was reached. Open the thread on GitHub to see the full conversation.".to_string());
        let current_user_login = match refresh.current_user {
            Ok(login) => Some(login),
            Err(error) => {
                append_review_error(
                    &mut review_error,
                    format!("Failed to detect current user: {error}"),
                );
                None
            }
        };
        let pending_review_comment_count = match refresh.pending_review_comment_count {
            Some(Ok(count)) => Some(count),
            Some(Err(error)) => {
                let message = format!("Failed to count pending review comments: {error}");
                append_review_error(&mut review_error, message);
                None
            }
            None => None,
        };
        let pull_request_comments = match refresh.comments {
            Ok(comments) => comments,
            Err(error) => {
                append_review_error(
                    &mut review_error,
                    format!("Failed to load pull request comments: {error}"),
                );
                Vec::new()
            }
        };

        match (refresh.reviews, refresh.threads) {
            (Ok(reviews), Ok(threads)) => {
                if incomplete_comments {
                    self.mark_sync_failure(SyncTarget::SelectedPullRequestReviews, cx);
                } else {
                    self.mark_sync_success(SyncTarget::SelectedPullRequestReviews, cx);
                }
                let thread_count = threads.len();
                self.apply_loaded_review_data(
                    reviews,
                    pull_request_comments,
                    threads,
                    current_user_login,
                    pending_review_comment_count,
                    cx,
                );
                self.sync_diff_list_items(cx);
                self.refresh_owned_file_filters(cx);
                self.set_status(
                    mode.loaded_review_data_status(
                        target.pull_request.number,
                        thread_count,
                        review_error.is_some(),
                    ),
                    cx,
                );
            }
            (Err(reviews_error), Ok(threads)) => {
                self.mark_sync_failure(SyncTarget::SelectedPullRequestReviews, cx);
                let thread_count = threads.len();
                self.selected.reviews.clear_pull_request_reviews();
                self.replace_pull_request_comments(pull_request_comments);
                self.replace_loaded_review_threads(threads, cx);
                self.sync_diff_list_items(cx);
                let message = format!("Failed to load review history: {reviews_error}");
                append_review_error(&mut review_error, message);
                self.set_status(
                    mode.loaded_threads_only_status(target.pull_request.number, thread_count),
                    cx,
                );
            }
            (Ok(reviews), Err(threads_error)) => {
                self.mark_sync_failure(SyncTarget::SelectedPullRequestReviews, cx);
                self.apply_loaded_review_data(
                    reviews,
                    pull_request_comments,
                    Vec::new(),
                    current_user_login,
                    pending_review_comment_count,
                    cx,
                );
                self.sync_diff_list_items(cx);
                self.refresh_owned_file_filters(cx);
                let message = format!("Failed to load review threads: {threads_error}");
                append_review_error(&mut review_error, message);
                self.set_status(
                    mode.loaded_reviews_only_status(target.pull_request.number),
                    cx,
                );
            }
            (Err(reviews_error), Err(threads_error)) => {
                self.mark_sync_failure(SyncTarget::SelectedPullRequestReviews, cx);
                self.selected.reviews.clear_pull_request_reviews();
                self.replace_pull_request_comments(pull_request_comments);
                let message = format!(
                    "Failed to load review history: {reviews_error}; Failed to load review threads: {threads_error}"
                );
                append_review_error(&mut review_error, message);
                self.set_status(mode.failed_status(target.pull_request.number), cx);
            }
        }
        if let Some(error) = review_error {
            self.selected.reviews.apply_reviews_failure(error);
        } else {
            self.selected.reviews.apply_reviews_success();
        }
    }
}

fn append_review_error(error: &mut Option<String>, message: String) {
    *error = Some(match error.take() {
        Some(existing) => format!("{existing}; {message}"),
        None => message,
    });
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::pull_request_detail) enum ReviewDataLoadMode {
    Initial,
    Refresh,
}

impl ReviewDataLoadMode {
    fn loaded_review_data_status(
        self,
        number: u64,
        thread_count: usize,
        has_warnings: bool,
    ) -> String {
        match (self, has_warnings) {
            (Self::Initial, false) => {
                format!("Loaded review history and {thread_count} threads for PR #{number}")
            }
            (Self::Initial, true) => {
                format!(
                    "Loaded {thread_count} review threads for PR #{number}, with review warnings"
                )
            }
            (Self::Refresh, false) => {
                format!("Refreshed review data and {thread_count} threads for PR #{number}")
            }
            (Self::Refresh, true) => {
                format!(
                    "Refreshed review data and {thread_count} threads for PR #{number}, with warnings"
                )
            }
        }
    }

    fn loaded_threads_only_status(self, number: u64, thread_count: usize) -> String {
        match self {
            Self::Initial => {
                format!(
                    "Loaded {thread_count} review threads for PR #{number}, with review warnings"
                )
            }
            Self::Refresh => {
                format!(
                    "Refreshed {thread_count} review threads for PR #{number}, but review history failed"
                )
            }
        }
    }

    fn loaded_reviews_only_status(self, number: u64) -> String {
        match self {
            Self::Initial => format!("Failed to load review data for PR #{number}"),
            Self::Refresh => {
                format!("Refreshed review history for PR #{number}, but threads failed")
            }
        }
    }

    fn failed_status(self, number: u64) -> String {
        match self {
            Self::Initial => format!("Failed to load review data for PR #{number}"),
            Self::Refresh => format!("Failed to refresh review data for PR #{number}"),
        }
    }

    fn update_error_log_message(self) -> &'static str {
        match self {
            Self::Initial => "failed to update pull request review state",
            Self::Refresh => "failed to update refreshed review state",
        }
    }
}
