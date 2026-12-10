use super::*;

#[async_trait]
impl GitHubWorkflowApi for FakeGitHubApi {
    async fn list_workflows(&self, _repository: &RepoId) -> Result<Vec<Workflow>> {
        self.respond(&self.workflows, "list_workflows").await
    }

    async fn list_repository_workflow_run_page(
        &self,
        _repository: &RepoId,
        _page: usize,
    ) -> Result<WorkflowRunPage> {
        self.respond(
            &self.repository_workflow_runs,
            "list_repository_workflow_runs",
        )
        .await
    }

    async fn list_workflow_run_page_for_workflow(
        &self,
        _repository: &RepoId,
        _workflow_id: u64,
        _page: usize,
    ) -> Result<WorkflowRunPage> {
        self.respond(
            &self.workflow_runs_for_workflow,
            "list_workflow_runs_for_workflow",
        )
        .await
    }

    async fn list_workflow_jobs_for_run(
        &self,
        _repository: &RepoId,
        _run_id: u64,
        _attempt: Option<u64>,
    ) -> Result<Vec<WorkflowJob>> {
        self.respond(&self.workflow_jobs, "list_workflow_jobs_for_run")
            .await
    }

    async fn workflow_run_log(
        &self,
        _repository: &RepoId,
        _run_id: u64,
        _attempt: Option<u64>,
    ) -> Result<String> {
        self.respond(&self.workflow_logs, "workflow_run_log").await
    }
}

#[async_trait]
impl GitHubWorkflowMutationApi for FakeGitHubApi {
    async fn dispatch_workflow(
        &self,
        repository: &RepoId,
        workflow_id: u64,
        git_ref: &str,
    ) -> Result<()> {
        self.record_mutation(
            "dispatch_workflow",
            (repository.full_name(), workflow_id, git_ref),
        );
        self.respond(&self.dispatch_workflow_results, "dispatch_workflow")
            .await
    }

    async fn rerun_failed_jobs(&self, repository: &RepoId, run_id: u64) -> Result<()> {
        self.record_mutation("rerun_failed_jobs", (repository.full_name(), run_id));
        self.respond(&self.rerun_failed_jobs_results, "rerun_failed_jobs")
            .await
    }
}
