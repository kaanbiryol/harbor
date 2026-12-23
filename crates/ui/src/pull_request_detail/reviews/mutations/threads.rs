use gpui::{Context, Window};
use harbor_domain::{ReviewThreadId, ReviewThreadState, in_progress::ThreadReplyDraft};

use crate::pull_request_detail::{
    PendingReviewSession, PullRequestDetailCacheKey, PullRequestDetailView,
    reviews::is_local_review_thread_id,
};

/// A validated thread reply, ready to show optimistically and send.
pub(in crate::pull_request_detail) struct ReviewThreadReplyRequest {
    detail_key: PullRequestDetailCacheKey,
    number: u64,
    body: String,
    /// The pending review the reply joins, as it was before the reply was counted.
    pending_review: Option<PendingReviewSession>,
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn open_review_thread_reply(
        &mut self,
        thread_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let overview_thread_id = thread_id.clone();
        let composer = &mut self.review_state.review_composer_state;
        let has_unsent_reply = composer.thread_reply_anchor().is_some();
        composer.open_thread_reply(thread_id);
        self.review_state.clear_review_thread_reply_error();
        self.review_state
            .review_composer_state
            .thread_reply_input
            .update(cx, |input, cx| {
                if !has_unsent_reply {
                    input.set_value("", window, cx);
                }
                input.focus(window, cx);
            });
        self.sync_diff_list_items(cx);
        self.remeasure_overview_thread_item(&overview_thread_id);
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn open_review_thread_quote_reply(
        &mut self,
        thread_id: String,
        comment_body: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_review_thread_reply(thread_id, window, cx);
        let quoted_body = quote_review_comment_body(&comment_body);
        self.review_state
            .review_composer_state
            .thread_reply_input
            .update(cx, |input, cx| {
                let unsent = input.value();
                let body = if unsent.trim().is_empty() {
                    quoted_body
                } else {
                    format!("{}\n\n{quoted_body}", unsent.trim_end())
                };
                input.set_value(body, window, cx);
                input.focus(window, cx);
            });
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn cancel_review_thread_reply(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let overview_thread_id = self
            .review_state
            .review_composer_state
            .active_thread_reply()
            .map(str::to_string);
        self.review_state.review_composer_state.clear();
        self.review_state.clear_review_thread_reply_error();
        self.review_state
            .review_composer_state
            .thread_reply_input
            .update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
        self.reopen_detached_composer(cx);
        self.sync_diff_list_items(cx);
        if let Some(thread_id) = overview_thread_id.as_deref() {
            self.remeasure_overview_thread_item(thread_id);
        }
        cx.notify();
    }

    fn reject_review_thread_reply(
        &mut self,
        thread_id: String,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        self.review_state
            .set_review_thread_reply_error(thread_id, message.clone());
        self.set_status(message, cx);
    }

    pub(in crate::pull_request_detail) fn review_thread_reply_request(
        &self,
        thread_id: &str,
        body: &str,
    ) -> Result<ReviewThreadReplyRequest, &'static str> {
        let pull_request = self
            .selected_pull_request()
            .ok_or("Select a pull request before replying")?;
        let body = body.trim();
        if body.is_empty() {
            return Err("Enter a reply before sending");
        }
        if is_local_review_thread_id(thread_id) {
            return Err("Wait for the review thread to finish syncing before replying");
        }
        if !self
            .selected
            .reviews
            .review_threads()
            .iter()
            .any(|thread| thread.id == thread_id)
        {
            return Err("Review thread is no longer loaded");
        }

        Ok(ReviewThreadReplyRequest {
            detail_key: PullRequestDetailCacheKey::for_pull_request(pull_request),
            number: pull_request.number,
            body: body.to_string(),
            pending_review: self.selected.reviews.pending_review_cloned(),
        })
    }

    pub(in crate::pull_request_detail) fn submit_review_thread_reply(
        &mut self,
        thread_id: String,
        cx: &mut Context<Self>,
    ) {
        let body = self
            .review_state
            .review_composer_state
            .thread_reply_input
            .read(cx)
            .value()
            .to_string();
        let ReviewThreadReplyRequest {
            detail_key,
            number,
            body,
            pending_review,
        } = match self.review_thread_reply_request(&thread_id, &body) {
            Ok(request) => request,
            Err(message) => {
                self.reject_review_thread_reply(thread_id, message, cx);
                return;
            }
        };

        let sequence = self.review_state.next_local_review_comment_sequence();
        let Some(optimistic_comment) = self.selected.reviews.append_optimistic_review_reply(
            sequence,
            &thread_id,
            body.clone(),
            self.context.login.as_deref(),
        ) else {
            self.reject_review_thread_reply(thread_id, "Review thread is no longer loaded", cx);
            return;
        };

        if pending_review.is_some() {
            self.selected
                .reviews
                .increment_pending_review_comment_count();
        }

        self.review_state.review_composer_state.clear();
        self.review_state.clear_review_thread_reply_error();
        self.remeasure_overview_thread_item(&thread_id);
        self.set_status(format!("Added reply locally on PR #{number}; syncing"), cx);
        cx.notify();
        let github_api = self.github_api_for_request();
        let overview_thread_id = thread_id.clone();
        let reply_body = body.clone();

        self.spawn_review_mutation(
            detail_key.clone(),
            "failed to update review thread reply state",
            {
                let thread_id = ReviewThreadId::from(thread_id.clone());
                let pending_review_node_id = pending_review
                    .as_ref()
                    .map(|pending_review| pending_review.node_id.clone());
                async move {
                    github_api
                        .add_review_thread_reply(
                            &thread_id,
                            pending_review_node_id.as_deref(),
                            &body,
                        )
                        .await
                }
            },
            move |view, result, is_still_selected, cx| {
                match result {
                    Ok(()) => {
                        if is_still_selected {
                            view.set_status(format!("Posted reply on PR #{number}"), cx);
                            if view.reopen_detached_composer(cx) {
                                view.sync_diff_list_items(cx);
                            }
                        }
                    }
                    Err(error) => {
                        view.remove_optimistic_review_comment_for_detail(
                            &detail_key,
                            &optimistic_comment.comment_id,
                            cx,
                        );
                        if pending_review.is_some() {
                            view.rollback_pending_review_comment_count_for_detail(
                                &detail_key,
                                pending_review.as_ref(),
                            );
                        }

                        let message = format!("Failed to post reply on PR #{number}: {error}");
                        view.return_composer_draft(
                            detail_key.pull_request(),
                            |drafts| {
                                drafts.thread_reply.get_or_insert(ThreadReplyDraft {
                                    thread_id: thread_id.clone(),
                                    body: reply_body,
                                });
                            },
                            cx,
                        );
                        if is_still_selected {
                            view.reject_review_thread_reply(thread_id, message, cx);
                        } else {
                            view.review_state
                                .set_review_thread_reply_error(thread_id, message.clone());
                            view.report_error(message, cx);
                        }
                    }
                }

                view.remeasure_overview_thread_item(&overview_thread_id);
            },
            cx,
        );
    }
}

fn quote_review_comment_body(body: &str) -> String {
    let mut quoted = body
        .lines()
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    quoted.push_str("\n\n");
    quoted
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn set_review_thread_resolved(
        &mut self,
        thread_id: String,
        resolved: bool,
        cx: &mut Context<Self>,
    ) {
        if self.review_state.thread_action_running() {
            self.set_status("A review thread action is already running".to_string(), cx);
            return;
        }

        let Some(pr) = self.selected_pull_request().cloned() else {
            self.report_error(
                "Select a pull request before updating a thread".to_string(),
                cx,
            );
            return;
        };

        let desired_state = if resolved {
            ReviewThreadState::Resolved
        } else {
            ReviewThreadState::Unresolved
        };
        let previous_state = self
            .selected
            .reviews
            .set_review_thread_state(&thread_id, desired_state);
        self.review_state
            .set_review_thread_state_override(thread_id.clone(), desired_state);
        self.overview_state
            .set_thread_expansion_override(thread_id.clone(), !resolved);
        self.sync_unresolved_thread_count(cx);
        self.review_state
            .start_review_thread_action(thread_id.clone());
        self.remeasure_overview_thread_item(&thread_id);
        self.set_status(
            if resolved {
                format!("Resolving review thread on PR #{}", pr.number)
            } else {
                format!("Reopening review thread on PR #{}", pr.number)
            },
            cx,
        );
        let github_api = self.github_api_for_request();
        let overview_thread_id = thread_id.clone();

        self.spawn_review_mutation(
            PullRequestDetailCacheKey::for_pull_request(&pr),
            "failed to update review thread action state",
            {
                let thread_id = ReviewThreadId::from(thread_id.clone());
                async move {
                    if resolved {
                        github_api.resolve_review_thread(&thread_id).await
                    } else {
                        github_api.unresolve_review_thread(&thread_id).await
                    }
                }
            },
            move |view, result, is_still_selected, cx| {
                view.review_state.finish_review_thread_action();

                match result {
                    Ok(()) => {
                        view.set_status(
                            if resolved {
                                format!("Resolved review thread on PR #{}", pr.number)
                            } else {
                                format!("Reopened review thread on PR #{}", pr.number)
                            },
                            cx,
                        );
                        if is_still_selected {
                            view.selected
                                .reviews
                                .set_review_thread_state(&thread_id, desired_state);
                            view.sync_unresolved_thread_count(cx);
                        }
                    }
                    Err(error) => {
                        view.review_state
                            .remove_review_thread_state_override(&thread_id);
                        if is_still_selected {
                            if let Some(previous_state) = previous_state {
                                view.selected
                                    .reviews
                                    .set_review_thread_state(&thread_id, previous_state);
                                view.sync_unresolved_thread_count(cx);
                            }
                            view.overview_state
                                .set_thread_expansion_override(thread_id.clone(), resolved);
                        }
                        let message = if resolved {
                            format!("Failed to resolve review thread: {error}")
                        } else {
                            format!("Failed to reopen review thread: {error}")
                        };
                        view.report_error(message, cx);
                    }
                }

                if is_still_selected {
                    view.remeasure_overview_thread_item(&overview_thread_id);
                }
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::quote_review_comment_body;

    #[test]
    fn quotes_each_review_comment_line_for_a_reply() {
        assert_eq!(
            quote_review_comment_body("First line\n\nSecond line"),
            "> First line\n>\n> Second line\n\n"
        );
    }
}
