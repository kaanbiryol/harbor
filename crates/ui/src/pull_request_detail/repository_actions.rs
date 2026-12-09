mod state;

pub(crate) use state::RepositoryActionsUiState;

use gpui::{Context, ListOffset};
use harbor_domain::RepoId;
use harbor_github::{GitHubApi, WorkflowRunPage};

use crate::{
    actions::PanelTab,
    pull_request_detail::{
        PullRequestDetailEvent, PullRequestDetailView, RepositoryActionsTaskKind,
    },
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn load_repository_actions_if_needed(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if !self.github_api.has_auth() {
            cx.emit(PullRequestDetailEvent::SignInRequired);
            return;
        }

        let Some(repository) = self.current_repository().cloned() else {
            self.set_status("Select a repository before loading Actions".to_string(), cx);
            return;
        };

        self.repository_actions_state
            .reset_for_repository(repository.clone());

        if self.repository_actions_state.workflows_load.should_load() {
            self.spawn_repository_workflows_loader(repository.clone(), cx);
        }

        if self.repository_actions_state.runs_load.should_load() {
            self.spawn_repository_workflow_runs_loader(repository, cx);
        }
    }

    pub(crate) fn refresh_repository_actions(&mut self, cx: &mut Context<Self>) {
        self.tasks.cancel_repository_actions_tasks();
        self.repository_actions_state.workflows_load.reset();
        self.repository_actions_state.mark_runs_stale();
        self.load_repository_actions_if_needed(cx);
    }

    pub(in crate::pull_request_detail) fn select_repository_actions_workflow(
        &mut self,
        workflow_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if !self.repository_actions_state.select_workflow(workflow_id) {
            return;
        }

        self.panel_list_state
            .action_runs
            .scroll_to(ListOffset::default());
        self.set_status(
            match self.repository_actions_state.selected_workflow() {
                Some(workflow) => format!("Showing runs for {}", workflow.name),
                None => "Showing runs from all workflows".to_string(),
            },
            cx,
        );
        self.load_repository_actions_if_needed(cx);
        cx.notify();
    }

    fn spawn_repository_workflows_loader(&mut self, repository: RepoId, cx: &mut Context<Self>) {
        self.repository_actions_state.workflows_load.start();
        self.set_status(
            format!("Loading workflows for {}", repository.full_name()),
            cx,
        );
        let github_api = self.github_api_for_request();

        let task = self.spawn_in_session(
            "failed to update repository workflow state",
            {
                let repository = repository.clone();
                async move { github_api.list_workflows(&repository).await }
            },
            move |view, result, cx| {
                if view.current_repository() != Some(&repository) {
                    return;
                }

                match result {
                    Ok(workflows) => {
                        let count = workflows.len();
                        view.repository_actions_state.replace_workflows(workflows);
                        view.repository_actions_state.workflows_load.succeed();
                        if view.active_tab == PanelTab::Actions {
                            view.set_status(
                                format!("Loaded {count} workflows for {}", repository.full_name()),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        view.repository_actions_state
                            .workflows_load
                            .fail(error.to_string());
                        if view.active_tab == PanelTab::Actions {
                            view.set_status(
                                format!("Failed to load workflows for {}", repository.full_name()),
                                cx,
                            );
                        }
                    }
                }
            },
            cx,
        );
        self.tasks
            .set_repository_actions_task(RepositoryActionsTaskKind::Workflows, task);
    }

    fn spawn_repository_workflow_runs_loader(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        self.repository_actions_state.runs_load.start();
        let workflow_id = self.repository_actions_state.selected_workflow_id();
        self.set_status(
            match self.repository_actions_state.selected_workflow() {
                Some(workflow) => format!("Loading runs for {}", workflow.name),
                None => format!("Loading workflow runs for {}", repository.full_name()),
            },
            cx,
        );
        let github_api = self.github_api_for_request();

        let task = self.spawn_in_session(
            "failed to update repository workflow run state",
            {
                let repository = repository.clone();
                async move {
                    fetch_workflow_run_page(github_api.as_ref(), &repository, workflow_id, 1).await
                }
            },
            move |view, result, cx| {
                if view.current_repository() != Some(&repository)
                    || view.repository_actions_state.selected_workflow_id() != workflow_id
                {
                    return;
                }

                match result {
                    Ok(page) => {
                        let count = page.workflow_runs.len();
                        let first_run = page
                            .workflow_runs
                            .first()
                            .map(|run| run.label().to_string());
                        view.repository_actions_state.replace_workflow_runs(
                            page.workflow_runs,
                            page.total_count,
                            page.next_page,
                        );
                        view.repository_actions_state.runs_load.succeed();
                        if view.active_tab == PanelTab::Actions {
                            view.set_status(
                                first_run.map_or_else(
                                    || format!("Loaded {count} workflow runs"),
                                    |run| format!("Loaded {count} workflow runs; latest: {run}"),
                                ),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        view.repository_actions_state
                            .runs_load
                            .fail(error.to_string());
                        if view.active_tab == PanelTab::Actions {
                            view.set_status(
                                format!(
                                    "Failed to load workflow runs for {}",
                                    repository.full_name()
                                ),
                                cx,
                            );
                        }
                    }
                }
            },
            cx,
        );
        self.tasks
            .set_repository_actions_task(RepositoryActionsTaskKind::Runs, task);
    }

    pub(in crate::pull_request_detail) fn load_more_repository_workflow_runs(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.repository_actions_state.runs_load.is_loading()
            || self.repository_actions_state.more_runs_load.is_loading()
        {
            return;
        }

        let Some(repository) = self.current_repository().cloned() else {
            self.set_status(
                "Select a repository before loading more workflow runs".to_string(),
                cx,
            );
            return;
        };
        let Some(page) = self.repository_actions_state.next_workflow_run_page() else {
            self.set_status("All workflow runs are loaded".to_string(), cx);
            return;
        };

        let workflow_id = self.repository_actions_state.selected_workflow_id();
        let github_api = self.github_api_for_request();
        self.repository_actions_state.more_runs_load.start();
        self.set_status(
            match self.repository_actions_state.selected_workflow() {
                Some(workflow) => format!("Loading more runs for {}", workflow.name),
                None => format!("Loading more workflow runs for {}", repository.full_name()),
            },
            cx,
        );

        let task = self.spawn_in_session(
            "failed to append repository workflow runs",
            {
                let repository = repository.clone();
                async move {
                    fetch_workflow_run_page(github_api.as_ref(), &repository, workflow_id, page)
                        .await
                }
            },
            move |view, result, cx| {
                if view.current_repository() != Some(&repository)
                    || view.repository_actions_state.selected_workflow_id() != workflow_id
                    || view.repository_actions_state.next_workflow_run_page() != Some(page)
                {
                    return;
                }

                match result {
                    Ok(result_page) => {
                        let appended_count = view.repository_actions_state.append_workflow_runs(
                            result_page.workflow_runs,
                            result_page.total_count,
                            result_page.next_page,
                        );
                        view.repository_actions_state.more_runs_load.succeed();
                        view.set_status(
                            format!(
                                "Loaded {appended_count} more workflow runs; {} loaded",
                                view.repository_actions_state.workflow_runs().len()
                            ),
                            cx,
                        );
                    }
                    Err(error) => {
                        view.repository_actions_state
                            .more_runs_load
                            .fail(error.to_string());
                        view.set_status(
                            format!(
                                "Failed to load more workflow runs for {}",
                                repository.full_name()
                            ),
                            cx,
                        );
                    }
                }
            },
            cx,
        );
        self.tasks
            .set_repository_actions_task(RepositoryActionsTaskKind::Runs, task);
    }
}

async fn fetch_workflow_run_page(
    github_api: &dyn GitHubApi,
    repository: &RepoId,
    workflow_id: Option<u64>,
    page: usize,
) -> harbor_github::Result<WorkflowRunPage> {
    match workflow_id {
        Some(workflow_id) => {
            github_api
                .list_workflow_run_page_for_workflow(repository, workflow_id, page)
                .await
        }
        None => {
            github_api
                .list_repository_workflow_run_page(repository, page)
                .await
        }
    }
}
