use crate::gpui_component::input::Position;
use gpui::{Context, Window};
use harbor_domain::{PullRequestRef, ReviewCommentId};

use crate::pull_request_detail::{PullRequestDetailCacheKey, PullRequestDetailView};

/// A validated comment edit, ready to send.
pub(in crate::pull_request_detail) struct ReviewCommentEditRequest {
    detail_key: PullRequestDetailCacheKey,
    number: u64,
    body: String,
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn open_review_comment_edit(
        &mut self,
        comment_id: String,
        body: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = &mut self.review_state.review_composer_state;
        let has_unsaved_edit = composer.comment_edit_anchor() == Some(comment_id.as_str());
        composer.open_comment_edit(comment_id.clone());
        composer.comment_edit_input.update(cx, |input, cx| {
            if has_unsaved_edit {
                input.focus(window, cx);
                return;
            }
            let cursor_position = review_comment_edit_cursor_position(&body);
            input.set_value(body, window, cx);
            input.set_cursor_position(cursor_position, window, cx);
        });
        self.review_state.clear_review_comment_edit_error();
        self.sync_diff_list_items(cx);
        self.remeasure_overview_thread_item_for_comment(&comment_id);
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn cancel_review_comment_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_comment_id = self
            .review_state
            .review_composer_state
            .active_comment_edit()
            .map(str::to_string);
        self.review_state.review_composer_state.clear();
        self.review_state.clear_review_comment_edit_error();
        self.review_state
            .review_composer_state
            .comment_edit_input
            .update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
        self.reopen_detached_composer(cx);
        self.sync_diff_list_items(cx);
        if let Some(comment_id) = active_comment_id {
            self.remeasure_overview_thread_item_for_comment(&comment_id);
        }
        cx.notify();
    }

    fn reject_review_comment_edit(
        &mut self,
        comment_id: String,
        message: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.review_state
            .set_review_comment_edit_error(comment_id, message);
        self.set_status(message.to_string(), cx);
    }

    pub(in crate::pull_request_detail) fn review_comment_edit_request(
        &self,
        comment_id: &str,
        body: &str,
    ) -> Result<ReviewCommentEditRequest, &'static str> {
        let pull_request = self
            .selected_pull_request()
            .ok_or("Select a pull request before editing")?;
        let comment = self
            .selected
            .reviews
            .review_comment(comment_id)
            .ok_or("Review comment is no longer loaded")?;
        if !comment.viewer_can_update {
            return Err("GitHub does not allow you to edit this comment");
        }
        let body = body.trim();
        if body.is_empty() {
            return Err("Enter a comment before saving");
        }

        Ok(ReviewCommentEditRequest {
            detail_key: PullRequestDetailCacheKey::for_pull_request(pull_request),
            number: pull_request.number,
            body: body.to_string(),
        })
    }

    pub(in crate::pull_request_detail) fn submit_review_comment_edit(
        &mut self,
        comment_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.review_state.is_submitting_review_comment_edit() {
            self.set_status(
                "A review comment edit is already being submitted".to_string(),
                cx,
            );
            return;
        }

        let body = self
            .review_state
            .review_composer_state
            .comment_edit_input
            .read(cx)
            .value()
            .to_string();
        let ReviewCommentEditRequest {
            detail_key,
            number,
            body,
        } = match self.review_comment_edit_request(&comment_id, &body) {
            Ok(request) => request,
            Err(message) => {
                self.reject_review_comment_edit(comment_id, message, cx);
                return;
            }
        };

        self.review_state
            .start_review_comment_edit_submission(comment_id.clone());
        self.set_status(format!("Updating review comment on PR #{number}"), cx);
        let github_api = self.github_api_for_request();

        let pull_request = detail_key.pull_request().clone();
        self.spawn_review_mutation(
            detail_key,
            "failed to update review comment edit state",
            {
                let comment_id = ReviewCommentId::from(comment_id.clone());
                let body = body.clone();
                async move { github_api.update_review_comment(&comment_id, &body).await }
            },
            move |view, result, is_still_selected, cx| {
                view.review_state.finish_review_comment_edit_submission();

                match result {
                    Ok(()) => {
                        view.set_status(format!("Updated review comment on PR #{number}"), cx);
                        if is_still_selected
                            && let Some(comment) =
                                view.selected.reviews.review_comment_mut(&comment_id)
                        {
                            comment.body = body;
                        }
                        view.drop_parked_comment_edit(&pull_request, &comment_id);
                        // Unless the reader opened another composer while this saved.
                        if view
                            .review_state
                            .review_composer_state
                            .finish_comment_edit(&comment_id)
                        {
                            view.review_state.clear_review_comment_edit_error();
                            if view.reopen_detached_composer(cx) {
                                view.sync_diff_list_items(cx);
                            }
                        }
                    }
                    Err(error) => {
                        let message = format!("Failed to update review comment: {error}");
                        view.review_state
                            .set_review_comment_edit_error(comment_id, message.clone());
                        view.set_status(message, cx);
                    }
                }
            },
            cx,
        );
    }

    fn drop_parked_comment_edit(&mut self, pull_request: &PullRequestRef, comment_id: &str) {
        self.update_parked_drafts(pull_request, |drafts| {
            drafts
                .comment_edit
                .take_if(|edit| edit.comment_id == comment_id);
        });
    }

    pub(in crate::pull_request_detail) fn delete_review_comment(
        &mut self,
        comment_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.review_state.comment_action_running() {
            self.set_status("A review comment action is already running".to_string(), cx);
            return;
        }

        let Some(pr) = self.selected_pull_request().cloned() else {
            self.report_error("Select a pull request before deleting".to_string(), cx);
            return;
        };

        let Some(comment) = self.selected.reviews.review_comment(&comment_id) else {
            self.report_error("Review comment is no longer loaded".to_string(), cx);
            return;
        };

        if !comment.viewer_can_delete {
            self.report_error(
                "GitHub does not allow you to delete this comment".to_string(),
                cx,
            );
            return;
        }

        self.review_state
            .start_review_comment_action(comment_id.clone());
        self.set_status(format!("Deleting review comment on PR #{}", pr.number), cx);
        let github_api = self.github_api_for_request();

        self.spawn_review_mutation(
            PullRequestDetailCacheKey::for_pull_request(&pr),
            "failed to update review comment action state",
            {
                let comment_id = ReviewCommentId::from(comment_id.clone());
                async move { github_api.delete_review_comment(&comment_id).await }
            },
            move |view, result, is_still_selected, cx| {
                // The marker blocks every comment action until this request finishes, whichever
                // pull request is selected by then.
                view.review_state.finish_review_comment_action();

                match result {
                    Ok(()) => {
                        view.set_status(format!("Deleted review comment on PR #{}", pr.number), cx);
                        if is_still_selected {
                            view.selected.reviews.remove_review_comment(&comment_id);
                            view.sync_unresolved_thread_count(cx);
                        }
                        view.drop_parked_comment_edit(&pr.reference(), &comment_id);
                        view.review_state
                            .review_composer_state
                            .finish_comment_edit(&comment_id);
                    }
                    Err(error) => {
                        let message = format!("Failed to delete review comment: {error}");
                        view.report_error(message, cx);
                    }
                }
            },
            cx,
        );
    }
}

fn review_comment_edit_cursor_position(body: &str) -> Position {
    let mut line = 0;
    let mut character = 0;

    for (line_index, line_text) in body.split('\n').enumerate() {
        line = u32::try_from(line_index).unwrap_or(u32::MAX);
        character = line_text.chars().count().min(u32::MAX as usize) as u32;
    }

    Position::new(line, character)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_cursor_position_points_to_body_end() {
        assert_eq!(
            review_comment_edit_cursor_position("first line\nsecond line"),
            Position::new(1, 11)
        );
    }

    #[test]
    fn edit_cursor_position_preserves_trailing_empty_line() {
        assert_eq!(
            review_comment_edit_cursor_position("first line\n"),
            Position::new(1, 0)
        );
    }
}
