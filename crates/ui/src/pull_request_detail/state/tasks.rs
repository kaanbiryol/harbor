use std::collections::HashMap;

use gpui::Task;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum SelectedPullRequestTaskKind {
    Cache,
    Metadata,
    Stack,
    Files,
    FileViewedStates,
    Checks,
    Commits,
    Workflows,
    Reviews,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum RepositoryActionsTaskKind {
    Workflows,
    Runs,
}

/// Tasks that load data for the open pull request and the repository's Actions tab.
#[derive(Default)]
pub(crate) struct DetailTasks {
    selected_pull_request_tasks: HashMap<SelectedPullRequestTaskKind, Task<()>>,
    repository_actions_tasks: HashMap<RepositoryActionsTaskKind, Task<()>>,
}

impl DetailTasks {
    pub(crate) fn cancel_all(&mut self) {
        self.selected_pull_request_tasks.clear();
        self.repository_actions_tasks.clear();
    }

    pub(crate) fn cancel_selected_pull_request_tasks(&mut self) {
        self.selected_pull_request_tasks.clear();
    }

    pub(crate) fn cancel_repository_actions_tasks(&mut self) {
        self.repository_actions_tasks.clear();
    }

    pub(crate) fn set_selected_pull_request_task(
        &mut self,
        kind: SelectedPullRequestTaskKind,
        task: Task<()>,
    ) {
        self.selected_pull_request_tasks.insert(kind, task);
    }

    pub(crate) fn set_repository_actions_task(
        &mut self,
        kind: RepositoryActionsTaskKind,
        task: Task<()>,
    ) {
        self.repository_actions_tasks.insert(kind, task);
    }
}
