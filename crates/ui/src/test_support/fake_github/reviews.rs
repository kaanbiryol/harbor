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
        _pull_request_review_node_id: &str,
        _event: SubmitPullRequestReviewEvent,
        _body: Option<&str>,
    ) -> Result<()> {
        self.respond(&self.submit_review_results, "submit_pull_request_review")
            .await
    }

    async fn create_pull_request_review_comment(
        &self,
        _pull_request: &PullRequestRef,
        _commit_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<()> {
        self.respond(
            &self.create_comment_results,
            "create_pull_request_review_comment",
        )
        .await
    }

    async fn start_pull_request_review(
        &self,
        _pull_request_node_id: &str,
        _commit_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<String> {
        self.respond(&self.start_review_results, "start_pull_request_review")
            .await
    }

    async fn add_pending_review_thread(
        &self,
        _pull_request_review_node_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<()> {
        self.respond(&self.pending_thread_results, "add_pending_review_thread")
            .await
    }

    async fn add_review_thread_reply(
        &self,
        _thread_id: &ReviewThreadId,
        _pull_request_review_node_id: Option<&str>,
        _body: &str,
    ) -> Result<()> {
        self.respond(&self.reply_results, "add_review_thread_reply")
            .await
    }

    async fn resolve_review_thread(&self, _thread_id: &ReviewThreadId) -> Result<()> {
        self.respond(&self.resolve_thread_results, "resolve_review_thread")
            .await
    }

    async fn unresolve_review_thread(&self, _thread_id: &ReviewThreadId) -> Result<()> {
        self.respond(&self.unresolve_thread_results, "unresolve_review_thread")
            .await
    }

    async fn update_review_comment(
        &self,
        _comment_id: &ReviewCommentId,
        _body: &str,
    ) -> Result<()> {
        self.respond(&self.update_comment_results, "update_review_comment")
            .await
    }

    async fn delete_review_comment(&self, _comment_id: &ReviewCommentId) -> Result<()> {
        self.respond(&self.delete_comment_results, "delete_review_comment")
            .await
    }

    async fn add_review_comment_reaction(
        &self,
        _comment_id: &ReviewCommentId,
        _content: ReactionContent,
    ) -> Result<()> {
        self.respond(&self.add_reaction_results, "add_review_comment_reaction")
            .await
    }

    async fn remove_review_comment_reaction(
        &self,
        _comment_id: &ReviewCommentId,
        _content: ReactionContent,
    ) -> Result<()> {
        self.respond(
            &self.remove_reaction_results,
            "remove_review_comment_reaction",
        )
        .await
    }
}
