use gpui::{Context, Window};
use harbor_domain::{ReviewThreadId, ReviewThreadState};

use crate::pull_request_detail::{
    PullRequestDetailCacheKey, PullRequestDetailView, reviews::is_local_review_thread_id,
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn open_review_thread_reply(
        &mut self,
        thread_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let overview_thread_id = thread_id.clone();
        self.review_state
            .review_composer_state
            .open_thread_reply(thread_id);
        self.review_state.clear_review_thread_reply_error();
        self.review_state
            .review_composer_state
            .thread_reply_input
            .update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
        self.sync_diff_list_items(cx);
        self.remeasure_overview_thread_item(&overview_thread_id);
        self.set_status("Opened review thread reply".to_string(), cx);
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
                input.set_value(quoted_body, window, cx);
                input.focus(window, cx);
            });
        self.set_status("Opened quoted review reply".to_string(), cx);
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
        self.sync_diff_list_items(cx);
        if let Some(thread_id) = overview_thread_id.as_deref() {
            self.remeasure_overview_thread_item(thread_id);
        }
        self.set_status("Cancelled review thread reply".to_string(), cx);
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

    pub(in crate::pull_request_detail) fn submit_review_thread_reply(
        &mut self,
        thread_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(pr) = self.selected_pull_request().cloned() else {
            self.reject_review_thread_reply(thread_id, "Select a pull request before replying", cx);
            return;
        };

        let body = self
            .review_state
            .review_composer_state
            .thread_reply_input
            .read(cx)
            .value()
            .to_string();
        let body = body.trim().to_string();
        if body.is_empty() {
            self.reject_review_thread_reply(thread_id, "Enter a reply before sending", cx);
            return;
        }

        if is_local_review_thread_id(&thread_id) {
            self.reject_review_thread_reply(
                thread_id,
                "Wait for the review thread to finish syncing before replying",
                cx,
            );
            cx.notify();
            return;
        }

        if !self
            .selected
            .reviews
            .review_threads()
            .iter()
            .any(|thread| thread.id == thread_id)
        {
            self.reject_review_thread_reply(thread_id, "Review thread is no longer loaded", cx);
            return;
        }

        let pending_review_node_id = self
            .selected
            .reviews
            .pending_review()
            .map(|pending_review| pending_review.node_id.clone());
        let increments_pending_review_count = pending_review_node_id.is_some();
        let pending_review_before_increment = if increments_pending_review_count {
            self.selected.reviews.pending_review_cloned()
        } else {
            None
        };
        let detail_key = PullRequestDetailCacheKey::for_pull_request(&pr);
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

        if increments_pending_review_count {
            self.selected
                .reviews
                .increment_pending_review_comment_count();
        }

        self.review_state.finish_review_thread_reply_submission();
        self.review_state.review_composer_state.clear();
        self.review_state.clear_review_thread_reply_error();
        self.remeasure_overview_thread_item(&thread_id);
        self.set_status(
            format!("Added reply locally on PR #{}; syncing", pr.number),
            cx,
        );
        cx.notify();
        let github_api = self.github_api_for_request();
        let overview_thread_id = thread_id.clone();

        self.spawn_in_session(
            "failed to update review thread reply state",
            {
                let thread_id = ReviewThreadId::from(thread_id.clone());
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
            move |view, result, cx| {
                match result {
                    Ok(()) => {
                        if view.selected_pull_request_matches(&detail_key) {
                            view.review_state.clear_review_thread_reply_error();
                            view.set_status(format!("Posted reply on PR #{}", pr.number), cx);
                            view.load_selected_review_data(cx);
                        }
                    }
                    Err(error) => {
                        view.remove_optimistic_review_comment_for_detail(
                            &detail_key,
                            &optimistic_comment.comment_id,
                            cx,
                        );
                        if increments_pending_review_count {
                            view.rollback_pending_review_comment_count_for_detail(
                                &detail_key,
                                pending_review_before_increment.as_ref(),
                            );
                        }

                        let message = format!("Failed to post reply: {error}");
                        if view.selected_pull_request_matches(&detail_key) {
                            if view
                                .review_state
                                .review_composer_state
                                .active_thread_reply()
                                .is_none()
                            {
                                view.review_state
                                    .review_composer_state
                                    .open_thread_reply(thread_id.clone());
                            }
                            view.reject_review_thread_reply(thread_id, message, cx);
                        }
                    }
                }

                view.remeasure_overview_thread_item(&overview_thread_id);
            },
            cx,
        )
        .detach();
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
            .review_threads()
            .iter()
            .find(|thread| thread.id == thread_id)
            .map(|thread| thread.state);
        self.selected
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

        self.spawn_in_session(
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
            move |view, result, cx| {
                view.review_state.finish_review_thread_action();

                match result {
                    Ok(()) => {
                        view.selected
                            .reviews
                            .set_review_thread_state(&thread_id, desired_state);
                        view.sync_unresolved_thread_count(cx);
                        view.set_status(
                            if resolved {
                                format!("Resolved review thread on PR #{}", pr.number)
                            } else {
                                format!("Reopened review thread on PR #{}", pr.number)
                            },
                            cx,
                        );
                        view.load_selected_review_data(cx);
                    }
                    Err(error) => {
                        view.review_state
                            .remove_review_thread_state_override(&thread_id);
                        if let Some(previous_state) = previous_state {
                            view.selected
                                .reviews
                                .set_review_thread_state(&thread_id, previous_state);
                            view.sync_unresolved_thread_count(cx);
                        }
                        view.overview_state
                            .set_thread_expansion_override(thread_id.clone(), resolved);
                        let message = if resolved {
                            format!("Failed to resolve review thread: {error}")
                        } else {
                            format!("Failed to reopen review thread: {error}")
                        };
                        view.report_error(message, cx);
                    }
                }

                view.remeasure_overview_thread_item(&overview_thread_id);
            },
            cx,
        )
        .detach();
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
