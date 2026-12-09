use harbor_domain::{CheckRun, RepoId, Workflow, WorkflowJob, WorkflowRun};
use serde_json::json;

use crate::{GitHubTransport, Result, WorkflowRunPage, dto};

use super::GitHubClient;

const WORKFLOW_RUN_PAGE_SIZE: usize = 100;
const WORKFLOW_RUN_PAGE_SIZE_QUERY: &str = "100";

impl<T> GitHubClient<T>
where
    T: GitHubTransport,
{
    pub async fn list_workflows(&self, repository: &RepoId) -> Result<Vec<Workflow>> {
        let path = format!(
            "/repos/{}/{}/actions/workflows",
            repository.owner, repository.name
        );
        let response = self
            .transport
            .rest_get(&path, &[("per_page", "100")])
            .await?;

        dto::workflows_from_value(response)
    }

    pub async fn list_repository_workflow_run_page(
        &self,
        repository: &RepoId,
        page: usize,
    ) -> Result<WorkflowRunPage> {
        let page = page.max(1);
        let page_string = page.to_string();
        let path = format!(
            "/repos/{}/{}/actions/runs",
            repository.owner, repository.name
        );
        let mut query = vec![("per_page", WORKFLOW_RUN_PAGE_SIZE_QUERY)];
        if page > 1 {
            query.push(("page", page_string.as_str()));
        }
        let response = self.transport.rest_get(&path, &query).await?;

        dto::workflow_run_page_from_value(response, page, WORKFLOW_RUN_PAGE_SIZE)
    }

    pub async fn list_workflow_run_page_for_workflow(
        &self,
        repository: &RepoId,
        workflow_id: u64,
        page: usize,
    ) -> Result<WorkflowRunPage> {
        let page = page.max(1);
        let page_string = page.to_string();
        let path = format!(
            "/repos/{}/{}/actions/workflows/{workflow_id}/runs",
            repository.owner, repository.name
        );
        let mut query = vec![("per_page", WORKFLOW_RUN_PAGE_SIZE_QUERY)];
        if page > 1 {
            query.push(("page", page_string.as_str()));
        }
        let response = self.transport.rest_get(&path, &query).await?;

        dto::workflow_run_page_from_value(response, page, WORKFLOW_RUN_PAGE_SIZE)
    }

    pub async fn list_check_runs(
        &self,
        repository: &RepoId,
        git_ref: &str,
    ) -> Result<Vec<CheckRun>> {
        let path = format!(
            "/repos/{}/{}/commits/{git_ref}/check-runs",
            repository.owner, repository.name
        );
        self.rest_get_pages(&path, &[], usize::MAX, dto::check_runs_from_value)
            .await
    }

    pub async fn list_workflow_runs_for_head(
        &self,
        repository: &RepoId,
        head_sha: &str,
    ) -> Result<Vec<WorkflowRun>> {
        let path = format!(
            "/repos/{}/{}/actions/runs",
            repository.owner, repository.name
        );
        self.rest_get_pages(
            &path,
            &[("head_sha", head_sha)],
            usize::MAX,
            dto::workflow_runs_from_value,
        )
        .await
    }

    pub async fn list_workflow_jobs_for_run(
        &self,
        repository: &RepoId,
        run_id: u64,
        attempt: Option<u64>,
    ) -> Result<Vec<WorkflowJob>> {
        let suffix = attempt
            .map(|attempt| format!("/attempts/{attempt}"))
            .unwrap_or_default();
        let path = format!(
            "/repos/{}/{}/actions/runs/{run_id}{suffix}/jobs",
            repository.owner, repository.name
        );
        self.rest_get_pages(&path, &[], usize::MAX, dto::workflow_jobs_from_value)
            .await
    }

    pub async fn workflow_run_log(
        &self,
        repository: &RepoId,
        run_id: u64,
        attempt: Option<u64>,
    ) -> Result<String> {
        self.transport
            .workflow_run_log(&repository.owner, &repository.name, run_id, attempt)
            .await
    }

    pub async fn rerun_failed_jobs(&self, repository: &RepoId, run_id: u64) -> Result<()> {
        let path = format!(
            "/repos/{}/{}/actions/runs/{run_id}/rerun-failed-jobs",
            repository.owner, repository.name
        );
        self.transport.rest_post(&path, json!({})).await?;

        Ok(())
    }

    pub async fn dispatch_workflow(
        &self,
        repository: &RepoId,
        workflow_id: u64,
        git_ref: &str,
    ) -> Result<()> {
        let path = format!(
            "/repos/{}/{}/actions/workflows/{workflow_id}/dispatches",
            repository.owner, repository.name
        );
        self.transport
            .rest_post(&path, json!({ "ref": git_ref }))
            .await?;

        Ok(())
    }
}
