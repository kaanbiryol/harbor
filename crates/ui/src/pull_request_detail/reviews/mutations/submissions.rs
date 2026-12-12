use gpui::{Context, Window};
use harbor_domain::{PullRequest, SubmitPullRequestReviewEvent};
use harbor_github::GitHubError;

use crate::{
    actions::DEFAULT_REQUEST_CHANGES_BODY,
    pull_request_detail::{
        PendingReviewSession, PullRequestDetailCacheKey, PullRequestDetailView,
        ReviewActionCommentTarget, ReviewCommentSubmission, ReviewComposer, ReviewLineSelection,
    },
};

/// A validated review comment, ready to show optimistically and send.
pub(in crate::pull_request_detail) struct ReviewCommentRequest {
    pull_request: PullRequest,
    composer: ReviewComposer,
    line_selection: Option<ReviewLineSelection>,
    body: String,
    /// The pending review the comment joins; only `AddToReview` has one.
    pending_review_node_id: Option<String>,
}

/// What a failed review comment submission must undo.
struct ReviewCommentRollback {
    detail_key: PullRequestDetailCacheKey,
    optimistic_comment_id: String,
    pending_review_before_increment: Option<PendingReviewSession>,
    composer: ReviewComposer,
    line_selection: Option<ReviewLineSelection>,
    body: String,
}

impl PullRequestDetailView {
    fn rollback_review_comment_submission(
        &mut self,
        rollback: ReviewCommentRollback,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let detail_key = &rollback.detail_key;
        self.remove_optimistic_review_comment_for_detail(
            detail_key,
            &rollback.optimistic_comment_id,
            cx,
        );
        if let Some(pending_review) = rollback.pending_review_before_increment.as_ref() {
            self.rollback_pending_review_comment_count_for_detail(detail_key, Some(pending_review));
        }

        if !self.selected_pull_request_matches(detail_key) {
            // The composer now belongs to another pull request, so the comment is only
            // reported, not restored.
            self.report_error(message, cx);
            return;
        }
        // Reopen the composer so the user can retry without retyping the comment.
        // Its lines belong to the pull request's diff, not to a commit's.
        let composer_state = &self.review_state.review_composer_state;
        if !self.showing_commit_diff()
            && composer_state.can_reopen(&composer_state.comment_input, &rollback.body, cx)
            && let Some(line_selection) = rollback.line_selection
        {
            self.review_state
                .review_composer_state
                .open_inline(rollback.composer, line_selection);
        }
        self.sync_diff_list_items(cx);
        self.reject_review_comment(message, cx);
    }

    pub(in crate::pull_request_detail::reviews) fn reject_review_comment(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        self.review_state.set_review_comment_error(message.clone());
        self.set_status(message, cx);
    }

    fn reject_pending_review(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        let message = message.into();
        self.review_state.set_pending_review_error(message.clone());
        self.set_status(message, cx);
    }

    pub(in crate::pull_request_detail) fn review_comment_request(
        &self,
        submission: ReviewCommentSubmission,
        body: &str,
    ) -> Result<ReviewCommentRequest, &'static str> {
        let composer_state = &self.review_state.review_composer_state;
        let composer = composer_state
            .inline_composer()
            .ok_or("Select diff lines before commenting")?;
        let pull_request = self
            .selected_pull_request()
            .ok_or("Select a pull request before commenting")?;
        let body = body.trim();
        if body.is_empty() {
            return Err("Enter a comment before sending");
        }
        let pending_review_node_id = match submission {
            ReviewCommentSubmission::AddToReview => Some(
                self.selected
                    .reviews
                    .pending_review()
                    .ok_or("Start a review before adding a review comment")?
                    .node_id
                    .clone(),
            ),
            ReviewCommentSubmission::SingleComment | ReviewCommentSubmission::StartReview => None,
        };

        Ok(ReviewCommentRequest {
            pull_request: pull_request.clone(),
            composer: composer.clone(),
            line_selection: composer_state.line_selection().cloned(),
            body: body.to_string(),
            pending_review_node_id,
        })
    }

    pub(in crate::pull_request_detail) fn submit_review_comment(
        &mut self,
        submission: ReviewCommentSubmission,
        cx: &mut Context<Self>,
    ) {
        if self.review_state.is_submitting_review_comment() {
            self.set_status(
                "A review comment is already being submitted".to_string(),
                cx,
            );
            return;
        }

        let body = self
            .review_state
            .review_composer_state
            .comment_input
            .read(cx)
            .value()
            .to_string();
        let ReviewCommentRequest {
            pull_request: pr,
            composer,
            line_selection,
            body,
            pending_review_node_id,
        } = match self.review_comment_request(submission, &body) {
            Ok(request) => request,
            Err(message) => {
                self.reject_review_comment(message, cx);
                return;
            }
        };

        if submission == ReviewCommentSubmission::StartReview && pr.node_id.is_empty() {
            self.review_state
                .set_review_comment_error("GitHub did not return a pull request node id");
            self.set_status(
                "Cannot start review without a pull request node id".to_string(),
                cx,
            );
            return;
        }

        let detail_key = PullRequestDetailCacheKey::for_pull_request(&pr);
        let optimistic_comment =
            self.insert_optimistic_review_thread(composer.range.clone(), body.clone(), cx);
        // Only AddToReview has a pending review here; it was checked above.
        let pending_review_before_increment = pending_review_node_id
            .is_some()
            .then(|| self.selected.reviews.pending_review_cloned())
            .flatten();
        if pending_review_before_increment.is_some() {
            self.selected
                .reviews
                .increment_pending_review_comment_count();
        }

        self.review_state
            .start_review_comment_submission(submission == ReviewCommentSubmission::StartReview);
        self.sync_diff_list_items(cx);
        self.set_status(submission.pending_status(pr.number), cx);
        let github_api = self.github_api_for_request();

        let number = pr.number;
        let range = composer.range.clone();
        let sent_body = body.clone();

        self.spawn_review_mutation(
            detail_key.clone(),
            "failed to update review comment submission state",
            async move {
                match submission {
                    ReviewCommentSubmission::SingleComment => github_api
                        .create_pull_request_review_comment(
                            &pr.reference(),
                            &pr.head_sha,
                            &range,
                            &body,
                        )
                        .await
                        .map(|()| None),
                    ReviewCommentSubmission::StartReview => github_api
                        .start_pull_request_review(&pr.node_id, &pr.head_sha, &range, &body)
                        .await
                        .map(Some),
                    ReviewCommentSubmission::AddToReview => {
                        if let Some(pending_review_node_id) = pending_review_node_id {
                            github_api
                                .add_pending_review_thread(&pending_review_node_id, &range, &body)
                                .await
                                .map(|()| None)
                        } else {
                            Err(GitHubError::Transport(
                                "missing pending review id".to_string(),
                            ))
                        }
                    }
                }
            },
            move |view, result, is_still_selected, cx| {
                if submission == ReviewCommentSubmission::StartReview {
                    view.review_state.finish_review_comment_submission();
                }

                match result {
                    Ok(new_pending_review_node_id) => {
                        if let (ReviewCommentSubmission::StartReview, Some(node_id)) =
                            (submission, new_pending_review_node_id)
                        {
                            view.set_pending_review_for_detail(
                                &detail_key,
                                PendingReviewSession {
                                    node_id,
                                    comment_count: 1,
                                },
                            );
                        }

                        if is_still_selected {
                            view.review_state.clear_review_comment_error();
                            view.set_status(submission.success_status(number), cx);
                        }
                    }
                    Err(error) => view.rollback_review_comment_submission(
                        ReviewCommentRollback {
                            detail_key,
                            optimistic_comment_id: optimistic_comment.comment_id,
                            pending_review_before_increment,
                            composer,
                            line_selection,
                            body: sent_body,
                        },
                        format!("Failed to submit review comment on PR #{number}: {error}"),
                        cx,
                    ),
                }
            },
            cx,
        );
    }
}

impl PullRequestDetailView {
    /// Submits the viewer's pending review. `body` is text typed for this action, such as in
    /// the approve dialog; without it the pending review's summary field is the body.
    /// Returns whether the submission started; a refused one says why.
    pub(in crate::pull_request_detail) fn submit_pending_pull_request_review(
        &mut self,
        event: SubmitPullRequestReviewEvent,
        body: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.review_state.is_submitting_pending_review()
            || self.action_runtime.pull_request_action_running()
        {
            self.set_status("A pull request action is already running".to_string(), cx);
            return false;
        }

        let Some(pending_review) = self.selected.reviews.pending_review_cloned() else {
            self.reject_pending_review("No pending review to submit", cx);
            return false;
        };
        let Some(pr) = self.selected_pull_request().cloned() else {
            self.reject_pending_review("Select a pull request before submitting a review", cx);
            return false;
        };

        // Text passed in came from the review dialog, which reopens with it on failure.
        let dialog_text = body.clone();
        let body = body.unwrap_or_else(|| {
            self.review_state
                .review_composer_state
                .pending_review_body_input
                .read(cx)
                .value()
                .to_string()
        });
        if event == SubmitPullRequestReviewEvent::Comment
            && pending_review.comment_count == 0
            && body.trim().is_empty()
        {
            self.reject_pending_review("Add a review summary or at least one pending comment", cx);
            return false;
        }
        let open = pr.reference();
        if dialog_text.is_none()
            && !body.trim().is_empty()
            && let Err(typed_on) = self
                .review_state
                .review_composer_state
                .pending_review_body_owner
                .claim(&open)
        {
            self.reject_pending_review(
                format!(
                    "This review summary was written on {}#{}. Submit again to submit it on {}#{}.",
                    typed_on.repo.full_name(),
                    typed_on.number,
                    open.repo.full_name(),
                    open.number
                ),
                cx,
            );
            return false;
        }

        let body = match event {
            SubmitPullRequestReviewEvent::RequestChanges if body.trim().is_empty() => {
                Some(DEFAULT_REQUEST_CHANGES_BODY.to_string())
            }
            _ => {
                let trimmed = body.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            }
        };

        let detail_key = PullRequestDetailCacheKey::for_pull_request(&pr);
        self.review_state.start_pending_review_submission();
        self.action_runtime
            .start_pull_request_action(crate::actions::PullRequestActionKind::Review);
        self.set_status(
            format!("Submitting pending review on PR #{}", pr.number),
            cx,
        );
        let github_api = self.github_api_for_request();

        self.spawn_in_window_for_pull_request(
            detail_key.clone(),
            "failed to update pending review submission state",
            async move {
                github_api
                    .submit_pull_request_review(&pending_review.node_id, event, body.as_deref())
                    .await
            },
            move |view, result, is_still_selected, window, cx| {
                view.review_state.finish_pending_review_submission();
                view.action_runtime.finish_pull_request_action();

                match result {
                    Ok(()) => {
                        view.clear_pending_review_for_detail(&detail_key);
                        // The summary input now belongs to whichever pull request is open.
                        if is_still_selected {
                            view.review_state.clear_pending_review_error();
                            view.review_state
                                .review_composer_state
                                .pending_review_body_input
                                .update(cx, |input, cx| {
                                    input.set_value("", window, cx);
                                });
                            view.review_state
                                .review_composer_state
                                .pending_review_body_owner
                                .clear();
                        }
                        view.set_status(
                            format!("Submitted pending review on PR #{}", pr.number),
                            cx,
                        );
                        if is_still_selected {
                            view.reload_after_review(cx);
                        } else {
                            view.reload_pull_request_inbox(cx);
                        }
                    }
                    Err(error) => {
                        let message = format!(
                            "Failed to submit pending review on PR #{}: {error}",
                            pr.number
                        );
                        if is_still_selected {
                            view.review_state.set_pending_review_error(message.clone());
                        }
                        let target = match event {
                            SubmitPullRequestReviewEvent::Approve => {
                                Some(ReviewActionCommentTarget::Approve)
                            }
                            SubmitPullRequestReviewEvent::RequestChanges => {
                                Some(ReviewActionCommentTarget::RequestChanges)
                            }
                            SubmitPullRequestReviewEvent::Comment => None,
                        };
                        if let (Some(target), Some(text)) = (target, dialog_text) {
                            view.reopen_review_action_comment_dialog(
                                target,
                                detail_key.clone(),
                                text,
                                window,
                                cx,
                            );
                        }
                        view.report_error(message, cx);
                    }
                }
            },
            window,
            cx,
        )
        .detach();
        true
    }
}
