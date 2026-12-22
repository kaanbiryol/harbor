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

/// Tasks that load data for the open pull request.
#[derive(Default)]
pub(crate) struct DetailTasks {
    selected_pull_request_tasks: HashMap<SelectedPullRequestTaskKind, Task<()>>,
}

impl DetailTasks {
    pub(crate) fn cancel_selected_pull_request_tasks(&mut self) {
        self.selected_pull_request_tasks.clear();
    }

    pub(crate) fn set_selected_pull_request_task(
        &mut self,
        kind: SelectedPullRequestTaskKind,
        task: Task<()>,
    ) {
        self.selected_pull_request_tasks.insert(kind, task);
    }
}
