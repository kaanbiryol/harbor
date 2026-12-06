use gpui::{AppContext, Context, ListOffset, px};
use harbor_domain::RepoId;
use harbor_github::{GitHubApi, WorkflowRunPage};

use crate::{
    actions::PanelTab,
    workspace::{AppView, RepositoryActionsTaskKind, async_updates::AppViewAsyncUpdateExt},
};

impl AppView {
    pub(crate) fn load_repository_actions_if_needed(&mut self, cx: &mut Context<Self>) {
        if !self.github_api.has_auth() {
            self.show_github_sign_in_required();
            cx.notify();
            return;
        }

        let Some(repository) = self.current_repository().cloned() else {
            self.status = "Select a repository before loading Actions".to_string();
            cx.notify();
            return;
        };

        self.repository_actions_state
            .reset_for_repository(repository.clone());

        if self.repository_actions_state.should_load_workflows() {
            self.spawn_repository_workflows_loader(repository.clone(), cx);
        }

        if self.repository_actions_state.should_load_runs() {
            self.spawn_repository_workflow_runs_loader(repository, cx);
        }
    }

    pub(crate) fn refresh_repository_actions(&mut self, cx: &mut Context<Self>) {
        self.tasks.cancel_repository_actions_tasks();
        self.repository_actions_state.mark_workflows_stale();
        self.repository_actions_state.mark_runs_stale();
        self.load_repository_actions_if_needed(cx);
    }

    pub(crate) fn select_repository_actions_workflow(
        &mut self,
        workflow_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if !self.repository_actions_state.select_workflow(workflow_id) {
            return;
        }

        self.panel_list_state.action_runs.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.0),
        });
        self.status = match self.repository_actions_state.selected_workflow() {
            Some(workflow) => format!("Showing runs for {}", workflow.name),
            None => "Showing runs from all workflows".to_string(),
        };
        self.load_repository_actions_if_needed(cx);
        cx.notify();
    }

    fn spawn_repository_workflows_loader(&mut self, repository: RepoId, cx: &mut Context<Self>) {
        let auth_generation = self.auth_generation;
        self.repository_actions_state.start_workflows_load();
        self.status = format!("Loading workflows for {}", repository.full_name());
        let github_api = self.github_api_for_request();

        self.tasks.set_repository_actions_task(
            RepositoryActionsTaskKind::Workflows,
            cx.spawn({
                let repository = repository.clone();

                async move |this, cx| {
                    let result = cx
                        .background_spawn({
                            let repository = repository.clone();
                            async move {
                                github_api
                                    .list_workflows(&repository.owner, &repository.name)
                                    .await
                            }
                        })
                        .await;

                    this.update_in_session_or_log(
                        cx,
                        auth_generation,
                        "failed to update repository workflow state",
                        move |view, cx| {
                            if view.current_repository() != Some(&repository) {
                                return;
                            }

                            match result {
                                Ok(workflows) => {
                                    let count = workflows.len();
                                    view.repository_actions_state.replace_workflows(workflows);
                                    view.repository_actions_state.apply_workflows_success();
                                    if view.active_tab == PanelTab::Actions {
                                        view.status = format!(
                                            "Loaded {count} workflows for {}",
                                            repository.full_name()
                                        );
                                    }
                                }
                                Err(error) => {
                                    view.repository_actions_state
                                        .apply_workflows_failure(error.to_string());
                                    if view.active_tab == PanelTab::Actions {
                                        view.status = format!(
                                            "Failed to load workflows for {}",
                                            repository.full_name()
                                        );
                                    }
                                }
                            }

                            cx.notify();
                        },
                    );
                }
            }),
        );
    }

    fn spawn_repository_workflow_runs_loader(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        let auth_generation = self.auth_generation;
        self.repository_actions_state.start_runs_load();
        let workflow_id = self.repository_actions_state.selected_workflow_id();
        self.status = match self.repository_actions_state.selected_workflow() {
            Some(workflow) => format!("Loading runs for {}", workflow.name),
            None => format!("Loading workflow runs for {}", repository.full_name()),
        };
        let github_api = self.github_api_for_request();

        self.tasks.set_repository_actions_task(
            RepositoryActionsTaskKind::Runs,
            cx.spawn({
                let repository = repository.clone();

                async move |this, cx| {
                    let result = cx
                        .background_spawn({
                            let repository = repository.clone();
                            async move {
                                fetch_workflow_run_page(
                                    github_api.as_ref(),
                                    &repository,
                                    workflow_id,
                                    1,
                                )
                                .await
                            }
                        })
                        .await;

                    this.update_in_session_or_log(
                        cx,
                        auth_generation,
                        "failed to update repository workflow run state",
                        move |view, cx| {
                            if view.current_repository() != Some(&repository)
                                || view.repository_actions_state.selected_workflow_id()
                                    != workflow_id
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
                                    view.repository_actions_state.apply_runs_success();
                                    if view.active_tab == PanelTab::Actions {
                                        view.status = first_run.map_or_else(
                                            || format!("Loaded {count} workflow runs"),
                                            |run| {
                                                format!(
                                                    "Loaded {count} workflow runs; latest: {run}"
                                                )
                                            },
                                        );
                                    }
                                }
                                Err(error) => {
                                    view.repository_actions_state
                                        .apply_runs_failure(error.to_string());
                                    if view.active_tab == PanelTab::Actions {
                                        view.status = format!(
                                            "Failed to load workflow runs for {}",
                                            repository.full_name()
                                        );
                                    }
                                }
                            }

                            cx.notify();
                        },
                    );
                }
            }),
        );
    }

    pub(crate) fn load_more_repository_workflow_runs(&mut self, cx: &mut Context<Self>) {
        let auth_generation = self.auth_generation;
        if self.repository_actions_state.runs_loading()
            || self.repository_actions_state.is_loading_more_runs()
        {
            return;
        }

        let Some(repository) = self.current_repository().cloned() else {
            self.status = "Select a repository before loading more workflow runs".to_string();
            cx.notify();
            return;
        };
        let Some(page) = self.repository_actions_state.next_workflow_run_page() else {
            self.status = "All workflow runs are loaded".to_string();
            cx.notify();
            return;
        };

        let workflow_id = self.repository_actions_state.selected_workflow_id();
        let github_api = self.github_api_for_request();
        self.repository_actions_state.start_loading_more_runs();
        self.status = match self.repository_actions_state.selected_workflow() {
            Some(workflow) => format!("Loading more runs for {}", workflow.name),
            None => format!("Loading more workflow runs for {}", repository.full_name()),
        };

        self.tasks.set_repository_actions_task(
            RepositoryActionsTaskKind::Runs,
            cx.spawn({
                let repository = repository.clone();

                async move |this, cx| {
                    let result = cx
                        .background_spawn({
                            let repository = repository.clone();
                            async move {
                                fetch_workflow_run_page(
                                    github_api.as_ref(),
                                    &repository,
                                    workflow_id,
                                    page,
                                )
                                .await
                            }
                        })
                        .await;

                    this.update_in_session_or_log(
                        cx,
                        auth_generation,
                        "failed to append repository workflow runs",
                        move |view, cx| {
                            if view.current_repository() != Some(&repository)
                                || view.repository_actions_state.selected_workflow_id()
                                    != workflow_id
                                || view.repository_actions_state.next_workflow_run_page()
                                    != Some(page)
                            {
                                return;
                            }

                            match result {
                                Ok(result_page) => {
                                    let appended_count =
                                        view.repository_actions_state.append_workflow_runs(
                                            result_page.workflow_runs,
                                            result_page.total_count,
                                            result_page.next_page,
                                        );
                                    view.repository_actions_state.apply_load_more_runs_success();
                                    view.status = format!(
                                        "Loaded {appended_count} more workflow runs; {} loaded",
                                        view.repository_actions_state.workflow_runs().len()
                                    );
                                }
                                Err(error) => {
                                    view.repository_actions_state
                                        .apply_load_more_runs_failure(error.to_string());
                                    view.status = format!(
                                        "Failed to load more workflow runs for {}",
                                        repository.full_name()
                                    );
                                }
                            }

                            cx.notify();
                        },
                    );
                }
            }),
        );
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
                .list_workflow_run_page_for_workflow(
                    &repository.owner,
                    &repository.name,
                    workflow_id,
                    page,
                )
                .await
        }
        None => {
            github_api
                .list_repository_workflow_run_page(&repository.owner, &repository.name, page)
                .await
        }
    }
}
