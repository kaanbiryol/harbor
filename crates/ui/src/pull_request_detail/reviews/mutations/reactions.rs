use gpui::Context;
use harbor_domain::{ReactionContent, ReviewCommentId};

use crate::pull_request_detail::{
    PullRequestDetailCacheKey, PullRequestDetailView, ReviewReactionAction,
    reviews::{ReviewReactionKey, review_reaction},
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn toggle_review_comment_reaction(
        &mut self,
        comment_id: String,
        content: ReactionContent,
        cx: &mut Context<Self>,
    ) {
        if self.review_state.reaction_action_running() {
            self.set_status(
                "A review reaction action is already running".to_string(),
                cx,
            );
            return;
        }

        let Some(pr) = self.selected_pull_request().cloned() else {
            self.report_error("Select a pull request before reacting".to_string(), cx);
            return;
        };

        let Some(comment) = self.selected.reviews.review_comment(&comment_id) else {
            self.report_error("Review comment is no longer loaded".to_string(), cx);
            return;
        };

        if !comment.viewer_can_react {
            self.report_error(
                "GitHub does not allow you to react to this comment".to_string(),
                cx,
            );
            return;
        }

        let had_reacted =
            review_reaction(comment, content).is_some_and(|reaction| reaction.viewer_has_reacted);
        let viewer_has_reacted = !had_reacted;
        let reaction_key = ReviewReactionKey::new(comment_id.clone(), content);
        self.selected
            .reviews
            .set_review_comment_reaction(&comment_id, content, viewer_has_reacted);
        self.review_state
            .set_review_reaction_override(reaction_key.clone(), viewer_has_reacted);
        self.review_state
            .start_review_reaction_action(ReviewReactionAction {
                comment_id: comment_id.clone(),
                content,
            });
        self.remeasure_overview_thread_item_for_comment(&comment_id);
        self.set_status(format!("Updating reaction on PR #{}", pr.number), cx);
        let github_api = self.github_api_for_request();
        let overview_comment_id = comment_id.clone();
        let detail_key = PullRequestDetailCacheKey::for_pull_request(&pr);

        self.spawn_in_session(
            "failed to update review reaction state",
            {
                let comment_id = ReviewCommentId::from(comment_id.clone());
                async move {
                    if had_reacted {
                        github_api
                            .remove_review_comment_reaction(&comment_id, content)
                            .await
                    } else {
                        github_api
                            .add_review_comment_reaction(&comment_id, content)
                            .await
                    }
                }
            },
            move |view, result, cx| {
                let is_still_selected = view.selected_pull_request_matches(&detail_key);
                // Selection changes already cleared the action flag, and a new action may
                // own it now.
                if is_still_selected {
                    view.review_state.finish_review_reaction_action();
                }

                match result {
                    Ok(()) => {
                        view.set_status(format!("Updated reaction on PR #{}", pr.number), cx);
                        if is_still_selected {
                            view.load_selected_review_data(cx);
                        }
                    }
                    Err(error) => {
                        view.review_state
                            .remove_review_reaction_override(&reaction_key);
                        if is_still_selected {
                            view.selected.reviews.set_review_comment_reaction(
                                &comment_id,
                                content,
                                had_reacted,
                            );
                        }
                        let message = format!("Failed to update reaction: {error}");
                        view.report_error(message, cx);
                    }
                }

                if is_still_selected {
                    view.remeasure_overview_thread_item_for_comment(&overview_comment_id);
                }
            },
            cx,
        )
        .detach();
    }
}
