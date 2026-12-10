use gpui::Context;
use harbor_domain::{RepoId, dispatchable_workflow_run, failed_or_first_workflow_run};

use crate::{
    actions::{PanelTab, WorkflowAction},
    pull_request_detail::PullRequestDetailView,
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn workflow_action_request(
        &self,
        action: WorkflowAction,
    ) -> std::result::Result<WorkflowActionRequest, String> {
        let Some(pr) = self.selected_pull_request() else {
            return Err("Select a pull request before running a workflow action".into());
        };
        let repo = pr.repo.clone();

        match action {
            WorkflowAction::DispatchBuild => {
                if pr.is_cross_repository {
                    return Err(
                        "Trigger build runs on a branch of this repository, so it cannot build a pull request from a fork".into(),
                    );
                }
                let Some((run, workflow_id)) =
                    dispatchable_workflow_run(self.selected.detail.workflow_runs())
                else {
                    return Err(
                        "No workflow id is available for the selected pull request head".into(),
                    );
                };

                Ok(WorkflowActionRequest::DispatchBuild {
                    repository: repo,
                    workflow_id,
                    git_ref: pr.head_ref.clone(),
                    workflow_name: run.label().to_string(),
                })
            }
            WorkflowAction::RerunFailedJobs => {
                let Some(run) = failed_or_first_workflow_run(self.selected.detail.workflow_runs())
                else {
                    return Err(
                        "No workflow run is available for the selected pull request head".into(),
                    );
                };

                Ok(WorkflowActionRequest::RerunFailedJobs {
                    repository: repo,
                    run_id: run.id,
                    workflow_name: run.label().to_string(),
                })
            }
        }
    }

    pub(in crate::pull_request_detail) fn run_workflow_action(
        &mut self,
        action: WorkflowAction,
        cx: &mut Context<Self>,
    ) {
        self.active_tab = PanelTab::Actions;

        if self.action_runtime.workflow_action_running() {
            self.set_status("A workflow action is already running".to_string(), cx);
            return;
        }

        let request = match self.workflow_action_request(action) {
            Ok(request) => request,
            Err(message) => {
                self.report_error(message, cx);
                return;
            }
        };

        self.action_runtime.start_workflow_action(action);
        self.set_status(request.start_status(), cx);
        let github_api = self.github_api_for_request();
        let detail_key = self.selected_pull_request_detail_key();

        self.spawn_in_session(
            "failed to update workflow action state",
            async move {
                let result = match &request {
                    WorkflowActionRequest::DispatchBuild {
                        repository,
                        workflow_id,
                        git_ref,
                        ..
                    } => {
                        github_api
                            .dispatch_workflow(repository, *workflow_id, git_ref)
                            .await
                    }
                    WorkflowActionRequest::RerunFailedJobs {
                        repository, run_id, ..
                    } => github_api.rerun_failed_jobs(repository, *run_id).await,
                };
                (request, result)
            },
            move |view, (request, result), cx| match result {
                Ok(()) => {
                    view.action_runtime.finish_workflow_action();
                    if detail_key
                        .as_ref()
                        .is_some_and(|key| view.selected_pull_request_matches(key))
                    {
                        view.reload_selected_checks_and_workflows(cx);
                    }
                    view.set_status(request.success_status(), cx);
                }
                Err(error) => {
                    let message = format!("Failed to {}: {error}", request.failure_label());
                    view.action_runtime.finish_workflow_action();
                    view.report_error(message, cx);
                }
            },
            cx,
        )
        .detach();
    }
}

#[derive(Clone, Debug)]
pub(in crate::pull_request_detail) enum WorkflowActionRequest {
    DispatchBuild {
        repository: RepoId,
        workflow_id: u64,
        git_ref: String,
        workflow_name: String,
    },
    RerunFailedJobs {
        repository: RepoId,
        run_id: u64,
        workflow_name: String,
    },
}

impl WorkflowActionRequest {
    pub(crate) fn start_status(&self) -> String {
        match self {
            Self::DispatchBuild {
                workflow_name,
                git_ref,
                ..
            } => format!("Dispatching {workflow_name} on {git_ref}"),
            Self::RerunFailedJobs { workflow_name, .. } => {
                format!("Requesting failed job rerun for {workflow_name}")
            }
        }
    }

    pub(crate) fn success_status(&self) -> String {
        match self {
            Self::DispatchBuild {
                workflow_name,
                git_ref,
                ..
            } => format!("Dispatched {workflow_name} on {git_ref}"),
            Self::RerunFailedJobs { workflow_name, .. } => {
                format!("Requested failed job rerun for {workflow_name}")
            }
        }
    }

    pub(crate) fn failure_label(&self) -> &'static str {
        match self {
            Self::DispatchBuild { .. } => "dispatch workflow",
            Self::RerunFailedJobs { .. } => "rerun failed jobs",
        }
    }
}
