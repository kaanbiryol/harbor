mod state;

pub(crate) use state::RepositoryActionsUiState;

use gpui::{Context, Window};
use harbor_domain::RepoId;
use harbor_github::{GitHubApi, WorkflowRunPage};
use harbor_sync::SyncTarget;

use crate::{
    actions::{PanelTab, SelectActionsPanel},
    workspace::{AppView, MainView},
};

impl AppView {
    /// Goes to the Actions of what is on screen: the open pull request, or the repository.
    pub(in crate::workspace) fn select_actions(
        &mut self,
        _: &SelectActionsPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_pull_request_open() {
            self.select_panel_tab(PanelTab::Actions, cx);
        } else {
            self.show_main_view(MainView::Actions, cx);
        }
    }

    /// Points Actions at `repository`, loading it only while Actions are on the main screen.
    pub(in crate::workspace) fn switch_repository_actions(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        if self.repository_actions.reset_for_repository(repository) {
            self.tasks.cancel_repository_actions_tasks();
            self.sync_runtime
                .clear_target(SyncTarget::RepositoryActions);
        }
        if self.main_view == MainView::Actions {
            self.load_repository_actions_if_needed(cx);
        }
    }

    fn load_repository_actions_if_needed(&mut self, cx: &mut Context<Self>) {
        if !self.github_api.has_auth() {
            self.show_github_sign_in_required(cx);
            return;
        }

        let Some(repository) = self.repository_actions.repository().cloned() else {
            return;
        };

        if self.repository_actions.workflows_load.should_load() {
            self.spawn_repository_workflows_loader(repository.clone(), cx);
        }

        if self.repository_actions.runs_load.should_load() {
            self.spawn_repository_workflow_runs_loader(repository, cx);
        }
    }

    pub(in crate::workspace) fn refresh_repository_actions(&mut self, cx: &mut Context<Self>) {
        self.tasks.cancel_repository_actions_tasks();
        self.repository_actions.workflows_load.reset();
        self.refresh_repository_workflow_runs(cx);
    }

    pub(in crate::workspace) fn refresh_repository_workflow_runs(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.repository_actions.mark_runs_stale();
        self.load_repository_actions_if_needed(cx);
    }

    pub(in crate::workspace) fn select_repository_workflow(
        &mut self,
        workflow_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if !self.repository_actions.select_workflow(workflow_id) {
            return;
        }

        self.load_repository_actions_if_needed(cx);
        cx.notify();
    }

    fn spawn_repository_workflows_loader(&mut self, repository: RepoId, cx: &mut Context<Self>) {
        self.repository_actions.workflows_load.start();
        cx.notify();
        let github_api = self.github_api_for_request();

        let task = self.spawn_in_session(
            "failed to update repository workflow state",
            {
                let repository = repository.clone();
                async move { github_api.list_workflows(&repository).await }
            },
            move |view, result, cx| {
                if view.repository_actions.repository() != Some(&repository) {
                    return;
                }

                match result {
                    Ok(workflows) => {
                        view.repository_actions.replace_workflows(workflows);
                        view.repository_actions.workflows_load.succeed();
                        if view.main_view == MainView::Actions {
                            cx.notify();
                            // A selected workflow that no longer exists falls back to all runs.
                            view.load_repository_actions_if_needed(cx);
                        }
                    }
                    Err(error) => {
                        view.repository_actions
                            .workflows_load
                            .fail(error.to_string());
                        if view.main_view == MainView::Actions {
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
        self.tasks.set_repository_workflows_task(task);
    }

    fn spawn_repository_workflow_runs_loader(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        self.repository_actions.runs_load.start();
        self.mark_sync_attempt(SyncTarget::RepositoryActions);
        let workflow_id = self.repository_actions.selected_workflow_id();
        cx.notify();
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
                if view.repository_actions.repository() != Some(&repository)
                    || view.repository_actions.selected_workflow_id() != workflow_id
                {
                    return;
                }

                match result {
                    Ok(page) => {
                        view.repository_actions.replace_workflow_runs(
                            page.workflow_runs,
                            page.total_count,
                            page.next_page,
                        );
                        view.repository_actions.runs_load.succeed();
                        view.mark_sync_success(SyncTarget::RepositoryActions);
                        if view.main_view == MainView::Actions {
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        view.repository_actions.runs_load.fail(error.to_string());
                        view.mark_sync_failure(SyncTarget::RepositoryActions);
                        if view.main_view == MainView::Actions {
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
        self.tasks.set_repository_runs_task(task);
    }

    pub(in crate::workspace) fn load_more_repository_workflow_runs(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.repository_actions.runs_load.is_loading()
            || self.repository_actions.more_runs_load.is_loading()
        {
            return;
        }

        let Some(repository) = self.repository_actions.repository().cloned() else {
            self.set_status(
                "Select a repository before loading more workflow runs".to_string(),
                cx,
            );
            return;
        };
        let Some(page) = self.repository_actions.next_workflow_run_page() else {
            self.set_status("All workflow runs are loaded".to_string(), cx);
            return;
        };

        let workflow_id = self.repository_actions.selected_workflow_id();
        let github_api = self.github_api_for_request();
        self.repository_actions.more_runs_load.start();
        cx.notify();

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
                if view.repository_actions.repository() != Some(&repository)
                    || view.repository_actions.selected_workflow_id() != workflow_id
                    || view.repository_actions.next_workflow_run_page() != Some(page)
                {
                    return;
                }

                match result {
                    Ok(result_page) => {
                        view.repository_actions.append_workflow_runs(
                            result_page.workflow_runs,
                            result_page.total_count,
                            result_page.next_page,
                        );
                        view.repository_actions.more_runs_load.succeed();
                        cx.notify();
                    }
                    Err(error) => {
                        view.repository_actions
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
        self.tasks.set_repository_runs_task(task);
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
