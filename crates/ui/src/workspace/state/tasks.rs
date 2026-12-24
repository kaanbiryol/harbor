use gpui::Task;

#[derive(Default)]
pub(crate) struct WorkspaceTasks {
    pull_request_list_task: Option<Task<()>>,
    pull_request_search_task: Option<Task<()>>,
    repository_workflows_task: Option<Task<()>>,
    repository_runs_task: Option<Task<()>>,
    repository_task: Option<Task<()>>,
    repository_lookup_task: Option<Task<()>>,
    local_task: Option<Task<()>>,
    sync_task: Option<Task<()>>,
    auth_task: Option<Task<()>>,
}

impl WorkspaceTasks {
    /// Cancels every task that loads data for the signed-in account.
    pub(crate) fn cancel_account_tasks(&mut self) {
        self.repository_task = None;
        self.repository_lookup_task = None;
        self.pull_request_list_task = None;
        self.cancel_repository_actions_tasks();
    }

    pub(crate) fn cancel_repository_actions_tasks(&mut self) {
        self.repository_workflows_task = None;
        self.repository_runs_task = None;
    }

    pub(crate) fn set_repository_workflows_task(&mut self, task: Task<()>) {
        self.repository_workflows_task = Some(task);
    }

    pub(crate) fn set_repository_runs_task(&mut self, task: Task<()>) {
        self.repository_runs_task = Some(task);
    }

    pub(crate) fn set_pull_request_list_task(&mut self, task: Task<()>) {
        self.pull_request_list_task = Some(task);
    }

    pub(crate) fn set_pull_request_search_task(&mut self, task: Task<()>) {
        self.pull_request_search_task = Some(task);
    }

    pub(crate) fn cancel_pull_request_list_task(&mut self) {
        self.pull_request_list_task = None;
    }

    pub(crate) fn cancel_pull_request_search_task(&mut self) {
        self.pull_request_search_task = None;
    }

    pub(crate) fn set_repository_task(&mut self, task: Task<()>) {
        self.repository_task = Some(task);
    }

    pub(crate) fn set_repository_lookup_task(&mut self, task: Task<()>) {
        self.repository_lookup_task = Some(task);
    }

    pub(crate) fn set_local_task(&mut self, task: Task<()>) {
        self.local_task = Some(task);
    }

    pub(crate) fn clear_local_task(&mut self) {
        self.local_task = None;
    }

    pub(crate) fn set_sync_task(&mut self, task: Task<()>) {
        self.sync_task = Some(task);
    }

    pub(crate) fn clear_sync_task(&mut self) {
        self.sync_task = None;
    }

    pub(crate) fn set_auth_task(&mut self, task: Task<()>) {
        self.auth_task = Some(task);
    }

    pub(crate) fn sync_task_running(&self) -> bool {
        self.sync_task.is_some()
    }
}
