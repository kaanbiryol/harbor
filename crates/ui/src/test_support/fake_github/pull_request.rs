use super::*;

#[async_trait]
impl PullRequestCiSource for FakeGitHubApi {
    async fn list_check_runs(
        &self,
        _repository: &RepoId,
        _head_sha: &str,
    ) -> Result<Vec<CheckRun>> {
        self.respond(&self.check_runs, "list_check_runs").await
    }

    async fn list_workflow_runs_for_head(
        &self,
        _repository: &RepoId,
        _head_sha: &str,
    ) -> Result<Vec<WorkflowRun>> {
        self.respond(&self.workflow_runs, "list_workflow_runs_for_head")
            .await
    }
}

#[async_trait]
impl PullRequestContentSource for FakeGitHubApi {
    async fn get_pull_request(&self, _pull_request: &PullRequestRef) -> Result<PullRequest> {
        self.respond(&self.pull_request_details, "get_pull_request")
            .await
    }

    async fn list_pull_request_files(
        &self,
        _pull_request: &PullRequestRef,
    ) -> Result<Vec<DiffFile>> {
        self.respond(&self.files, "list_pull_request_files").await
    }

    async fn list_pull_request_file_viewed_states(
        &self,
        _pull_request: &PullRequestRef,
    ) -> Result<HashMap<String, FileViewedState>> {
        self.respond(
            &self.file_viewed_states,
            "list_pull_request_file_viewed_states",
        )
        .await
    }

    async fn list_commit_files(&self, _repository: &RepoId, _sha: &str) -> Result<Vec<DiffFile>> {
        self.respond(&self.files, "list_commit_files").await
    }
}

#[async_trait]
impl GitHubPullRequestApi for FakeGitHubApi {
    async fn get_pull_request_stack(
        &self,
        _repository: &RepoId,
        _number: u64,
    ) -> Result<harbor_domain::PullRequestStack> {
        self.respond(&self.stacks, "get_pull_request_stack").await
    }
    async fn list_pull_request_commits(
        &self,
        _pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestCommit>> {
        self.respond(&self.commits, "list_pull_request_commits")
            .await
    }
}

#[async_trait]
impl GitHubPullRequestMutationApi for FakeGitHubApi {
    async fn mark_pull_request_file_viewed(
        &self,
        _pull_request_node_id: &str,
        _path: &str,
    ) -> Result<()> {
        self.respond(
            &self.mark_file_viewed_results,
            "mark_pull_request_file_viewed",
        )
        .await
    }

    async fn unmark_pull_request_file_viewed(
        &self,
        _pull_request_node_id: &str,
        _path: &str,
    ) -> Result<()> {
        self.respond(
            &self.unmark_file_viewed_results,
            "unmark_pull_request_file_viewed",
        )
        .await
    }

    async fn merge_pull_request_stack(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        action: harbor_domain::StackMergeAction,
    ) -> Result<harbor_domain::StackMergeOutcome> {
        self.record_call("merge_pull_request_stack");
        self.stack_merge_requests
            .lock()
            .expect("stack merge requests mutex should not be poisoned")
            .push((
                pull_request.repo.clone(),
                pull_request.number,
                head_sha.to_string(),
                action,
            ));
        pop_result(&self.stack_merge_results, "merge_pull_request_stack").await
    }
    async fn update_pull_request_body(&self, pull_request_node_id: &str, body: &str) -> Result<()> {
        self.record_mutation("update_pull_request_body", (pull_request_node_id, body));
        self.respond(
            &self.update_pull_request_body_results,
            "update_pull_request_body",
        )
        .await
    }

    async fn request_pull_request_reviewer(
        &self,
        pull_request: &PullRequestRef,
        reviewer: &str,
    ) -> Result<()> {
        self.record_mutation(
            "request_pull_request_reviewer",
            (pull_request.number, reviewer),
        );
        self.respond(
            &self.request_reviewer_results,
            "request_pull_request_reviewer",
        )
        .await
    }

    async fn add_pull_request_assignee(
        &self,
        pull_request: &PullRequestRef,
        assignee: &str,
    ) -> Result<()> {
        self.record_mutation("add_pull_request_assignee", (pull_request.number, assignee));
        self.respond(&self.add_assignee_results, "add_pull_request_assignee")
            .await
    }

    async fn add_pull_request_label(
        &self,
        pull_request: &PullRequestRef,
        label: &str,
    ) -> Result<()> {
        self.record_mutation("add_pull_request_label", (pull_request.number, label));
        self.respond(&self.add_label_results, "add_pull_request_label")
            .await
    }

    async fn remove_pull_request_reviewer(
        &self,
        pull_request: &PullRequestRef,
        reviewer: &str,
    ) -> Result<()> {
        self.record_mutation(
            "remove_pull_request_reviewer",
            (pull_request.number, reviewer),
        );
        self.respond(
            &self.remove_reviewer_results,
            "remove_pull_request_reviewer",
        )
        .await
    }

    async fn remove_pull_request_assignee(
        &self,
        pull_request: &PullRequestRef,
        assignee: &str,
    ) -> Result<()> {
        self.record_mutation(
            "remove_pull_request_assignee",
            (pull_request.number, assignee),
        );
        self.respond(
            &self.remove_assignee_results,
            "remove_pull_request_assignee",
        )
        .await
    }

    async fn remove_pull_request_label(
        &self,
        pull_request: &PullRequestRef,
        label: &str,
    ) -> Result<()> {
        self.record_mutation("remove_pull_request_label", (pull_request.number, label));
        self.respond(&self.remove_label_results, "remove_pull_request_label")
            .await
    }

    async fn create_pull_request_comment(
        &self,
        pull_request: &PullRequestRef,
        body: &str,
    ) -> Result<()> {
        self.record_mutation("create_pull_request_comment", (pull_request.number, body));
        self.respond(
            &self.create_pull_request_comment_results,
            "create_pull_request_comment",
        )
        .await
    }

    async fn approve_pull_request(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        body: Option<&str>,
    ) -> Result<()> {
        self.record_mutation(
            "approve_pull_request",
            (pull_request.number, head_sha, body),
        );
        self.respond(&self.approve_results, "approve_pull_request")
            .await
    }

    async fn request_pull_request_changes(
        &self,
        pull_request: &PullRequestRef,
        body: &str,
    ) -> Result<()> {
        self.record_mutation("request_pull_request_changes", (pull_request.number, body));
        self.respond(
            &self.request_changes_results,
            "request_pull_request_changes",
        )
        .await
    }

    async fn merge_pull_request(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        method: MergeMethod,
    ) -> Result<()> {
        self.record_mutation(
            "merge_pull_request",
            (pull_request.number, head_sha, method),
        );
        self.respond(&self.merge_results, "merge_pull_request")
            .await
    }

    async fn merge_pull_request_when_ready(
        &self,
        pull_request_node_id: &str,
        head_sha: &str,
    ) -> Result<()> {
        self.record_mutation(
            "merge_pull_request_when_ready",
            (pull_request_node_id, head_sha),
        );
        self.respond(
            &self.merge_when_ready_results,
            "merge_pull_request_when_ready",
        )
        .await
    }

    async fn dequeue_pull_request(&self, pull_request_node_id: &str) -> Result<()> {
        self.record_mutation("dequeue_pull_request", pull_request_node_id);
        self.respond(&self.dequeue_results, "dequeue_pull_request")
            .await
    }

    async fn set_pull_request_draft(
        &self,
        pull_request_node_id: &str,
        is_draft: bool,
    ) -> Result<()> {
        self.record_mutation("set_pull_request_draft", (pull_request_node_id, is_draft));
        self.respond(&self.set_draft_results, "set_pull_request_draft")
            .await
    }
}
