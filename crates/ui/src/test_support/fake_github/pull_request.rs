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
    async fn get_pull_request(&self, _repository: &RepoId, _number: u64) -> Result<PullRequest> {
        self.respond(&self.pull_request_details, "get_pull_request")
            .await
    }

    async fn list_pull_request_files(
        &self,
        _repository: &RepoId,
        _number: u64,
    ) -> Result<Vec<DiffFile>> {
        self.respond(&self.files, "list_pull_request_files").await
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
        _repository: &RepoId,
        _number: u64,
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
        repository: &RepoId,
        number: u64,
        head_sha: &str,
        action: harbor_domain::StackMergeAction,
    ) -> Result<harbor_domain::StackMergeOutcome> {
        self.record_call("merge_pull_request_stack");
        self.stack_merge_requests
            .lock()
            .expect("stack merge requests mutex should not be poisoned")
            .push((repository.clone(), number, head_sha.to_string(), action));
        pop_result(&self.stack_merge_results, "merge_pull_request_stack").await
    }
    async fn update_pull_request_body(
        &self,
        _pull_request_node_id: &str,
        _body: &str,
    ) -> Result<()> {
        self.respond(
            &self.update_pull_request_body_results,
            "update_pull_request_body",
        )
        .await
    }

    async fn request_pull_request_reviewer(
        &self,
        _repository: &RepoId,
        _number: u64,
        _reviewer: &str,
    ) -> Result<()> {
        self.respond(
            &self.request_reviewer_results,
            "request_pull_request_reviewer",
        )
        .await
    }

    async fn add_pull_request_assignee(
        &self,
        _repository: &RepoId,
        _number: u64,
        _assignee: &str,
    ) -> Result<()> {
        self.respond(&self.add_assignee_results, "add_pull_request_assignee")
            .await
    }

    async fn add_pull_request_label(
        &self,
        _repository: &RepoId,
        _number: u64,
        _label: &str,
    ) -> Result<()> {
        self.respond(&self.add_label_results, "add_pull_request_label")
            .await
    }

    async fn create_pull_request_comment(
        &self,
        _repository: &RepoId,
        _number: u64,
        _body: &str,
    ) -> Result<()> {
        self.respond(
            &self.create_pull_request_comment_results,
            "create_pull_request_comment",
        )
        .await
    }

    async fn approve_pull_request(
        &self,
        _repository: &RepoId,
        _number: u64,
        _body: Option<&str>,
    ) -> Result<()> {
        self.respond(&self.approve_results, "approve_pull_request")
            .await
    }

    async fn request_pull_request_changes(
        &self,
        _repository: &RepoId,
        _number: u64,
        _body: &str,
    ) -> Result<()> {
        self.respond(
            &self.request_changes_results,
            "request_pull_request_changes",
        )
        .await
    }

    async fn merge_pull_request(
        &self,
        _repository: &RepoId,
        _number: u64,
        _head_sha: &str,
        _method: MergeMethod,
    ) -> Result<()> {
        self.respond(&self.merge_results, "merge_pull_request")
            .await
    }

    async fn merge_pull_request_when_ready(
        &self,
        _pull_request_node_id: &str,
        _head_sha: &str,
    ) -> Result<()> {
        self.respond(
            &self.merge_when_ready_results,
            "merge_pull_request_when_ready",
        )
        .await
    }
}
