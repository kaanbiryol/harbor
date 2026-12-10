use super::*;

#[async_trait]
impl GitHubReviewApi for FakeGitHubApi {
    async fn list_pull_request_reviews(
        &self,
        _pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestReview>> {
        self.respond(&self.reviews, "list_pull_request_reviews")
            .await
    }

    async fn list_pull_request_comments(
        &self,
        _pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestComment>> {
        self.respond(&self.pull_request_comments, "list_pull_request_comments")
            .await
    }

    async fn pull_request_review_comment_count(
        &self,
        _pull_request: &PullRequestRef,
        _review_id: &str,
    ) -> Result<usize> {
        self.respond(
            &self.review_comment_counts,
            "pull_request_review_comment_count",
        )
        .await
    }

    async fn list_review_threads(
        &self,
        _pull_request: &PullRequestRef,
        on_page: &(dyn for<'page> Fn(&'page [ReviewThread]) + Sync),
    ) -> Result<Vec<ReviewThread>> {
        self.record_call("list_review_threads");
        let pages = std::mem::take(
            &mut *self
                .review_thread_pages
                .lock()
                .expect("review thread pages mutex should not be poisoned"),
        );
        for page in pages {
            on_page(&page);
        }
        pop_result(&self.review_threads, "list_review_threads").await
    }
}

#[async_trait]
impl GitHubReviewMutationApi for FakeGitHubApi {
    async fn submit_pull_request_review(
        &self,
        pull_request_review_node_id: &str,
        event: SubmitPullRequestReviewEvent,
        body: Option<&str>,
    ) -> Result<()> {
        self.record_mutation(
            "submit_pull_request_review",
            (pull_request_review_node_id, event, body),
        );
        self.respond(&self.submit_review_results, "submit_pull_request_review")
            .await
    }

    async fn create_pull_request_review_comment(
        &self,
        pull_request: &PullRequestRef,
        commit_id: &str,
        range: &ReviewCommentRange,
        body: &str,
    ) -> Result<()> {
        self.record_mutation(
            "create_pull_request_review_comment",
            (pull_request.number, commit_id, range, body),
        );
        self.respond(
            &self.create_comment_results,
            "create_pull_request_review_comment",
        )
        .await
    }

    async fn start_pull_request_review(
        &self,
        pull_request_node_id: &str,
        commit_id: &str,
        range: &ReviewCommentRange,
        body: &str,
    ) -> Result<String> {
        self.record_mutation(
            "start_pull_request_review",
            (pull_request_node_id, commit_id, range, body),
        );
        self.respond(&self.start_review_results, "start_pull_request_review")
            .await
    }

    async fn add_pending_review_thread(
        &self,
        pull_request_review_node_id: &str,
        range: &ReviewCommentRange,
        body: &str,
    ) -> Result<()> {
        self.record_mutation(
            "add_pending_review_thread",
            (pull_request_review_node_id, range, body),
        );
        self.respond(&self.pending_thread_results, "add_pending_review_thread")
            .await
    }

    async fn add_review_thread_reply(
        &self,
        thread_id: &ReviewThreadId,
        pull_request_review_node_id: Option<&str>,
        body: &str,
    ) -> Result<()> {
        self.record_mutation(
            "add_review_thread_reply",
            (thread_id.as_str(), pull_request_review_node_id, body),
        );
        self.respond(&self.reply_results, "add_review_thread_reply")
            .await
    }

    async fn resolve_review_thread(&self, thread_id: &ReviewThreadId) -> Result<()> {
        self.record_mutation("resolve_review_thread", (thread_id.as_str(),));
        self.respond(&self.resolve_thread_results, "resolve_review_thread")
            .await
    }

    async fn unresolve_review_thread(&self, thread_id: &ReviewThreadId) -> Result<()> {
        self.record_mutation("unresolve_review_thread", (thread_id.as_str(),));
        self.respond(&self.unresolve_thread_results, "unresolve_review_thread")
            .await
    }

    async fn update_review_comment(&self, comment_id: &ReviewCommentId, body: &str) -> Result<()> {
        self.record_mutation("update_review_comment", (comment_id.as_str(), body));
        self.respond(&self.update_comment_results, "update_review_comment")
            .await
    }

    async fn delete_review_comment(&self, comment_id: &ReviewCommentId) -> Result<()> {
        self.record_mutation("delete_review_comment", (comment_id.as_str(),));
        self.respond(&self.delete_comment_results, "delete_review_comment")
            .await
    }

    async fn add_review_comment_reaction(
        &self,
        comment_id: &ReviewCommentId,
        content: ReactionContent,
    ) -> Result<()> {
        self.record_mutation(
            "add_review_comment_reaction",
            (comment_id.as_str(), content),
        );
        self.respond(&self.add_reaction_results, "add_review_comment_reaction")
            .await
    }

    async fn remove_review_comment_reaction(
        &self,
        comment_id: &ReviewCommentId,
        content: ReactionContent,
    ) -> Result<()> {
        self.record_mutation(
            "remove_review_comment_reaction",
            (comment_id.as_str(), content),
        );
        self.respond(
            &self.remove_reaction_results,
            "remove_review_comment_reaction",
        )
        .await
    }
}
