use gpui::{ListAlignment, ListOffset, ListState, px};
use harbor_domain::{RepoId, Workflow, WorkflowRun};

use crate::load_status::LoadStatus;

const LIST_OVERDRAW: f32 = 160.;

/// The main screen's Actions view: the current repository's workflows and their runs.
pub(crate) struct RepositoryActionsUiState {
    /// Whether the main screen shows Actions instead of the pull request inbox.
    pub(crate) visible: bool,
    repository: Option<RepoId>,
    workflows: Vec<Workflow>,
    workflow_runs: Vec<WorkflowRun>,
    workflow_run_total_count: Option<usize>,
    next_workflow_run_page: Option<usize>,
    /// Whether pages after the first are loaded. A refresh would drop them.
    has_appended_runs: bool,
    selected_workflow_id: Option<u64>,
    pub(crate) workflow_list: ListState,
    pub(crate) run_list: ListState,
    pub(crate) workflows_load: LoadStatus,
    pub(crate) runs_load: LoadStatus,
    pub(crate) more_runs_load: LoadStatus,
}

impl RepositoryActionsUiState {
    pub(crate) fn new() -> Self {
        Self {
            visible: false,
            repository: None,
            workflows: Vec::new(),
            workflow_runs: Vec::new(),
            workflow_run_total_count: None,
            next_workflow_run_page: None,
            has_appended_runs: false,
            selected_workflow_id: None,
            workflow_list: ListState::new(0, ListAlignment::Top, px(LIST_OVERDRAW)),
            run_list: ListState::new(0, ListAlignment::Top, px(LIST_OVERDRAW)),
            workflows_load: LoadStatus::Idle,
            runs_load: LoadStatus::Idle,
            more_runs_load: LoadStatus::Idle,
        }
    }

    pub(crate) fn repository(&self) -> Option<&RepoId> {
        self.repository.as_ref()
    }

    /// Returns whether `repository` replaced another one, which drops everything loaded.
    pub(crate) fn reset_for_repository(&mut self, repository: RepoId) -> bool {
        if self.repository.as_ref() == Some(&repository) {
            return false;
        }

        *self = Self {
            visible: self.visible,
            repository: Some(repository),
            ..Self::new()
        };
        true
    }

    pub(crate) fn select_workflow(&mut self, workflow_id: Option<u64>) -> bool {
        if self.selected_workflow_id == workflow_id {
            return false;
        }

        self.selected_workflow_id = workflow_id;
        self.clear_workflow_runs();
        self.runs_load.reset();
        true
    }

    pub(crate) fn selected_workflow_id(&self) -> Option<u64> {
        self.selected_workflow_id
    }

    pub(crate) fn selected_workflow(&self) -> Option<&Workflow> {
        self.selected_workflow_id.and_then(|workflow_id| {
            self.workflows
                .iter()
                .find(|workflow| workflow.id == workflow_id)
        })
    }

    pub(crate) fn workflows(&self) -> &[Workflow] {
        &self.workflows
    }

    pub(crate) fn workflow_runs(&self) -> &[WorkflowRun] {
        &self.workflow_runs
    }

    pub(crate) fn replace_workflows(&mut self, workflows: Vec<Workflow>) {
        self.workflows = workflows;
        if let Some(selected_workflow_id) = self.selected_workflow_id
            && !self
                .workflows
                .iter()
                .any(|workflow| workflow.id == selected_workflow_id)
        {
            self.selected_workflow_id = None;
            self.clear_workflow_runs();
            self.runs_load.reset();
        }
    }

    pub(crate) fn replace_workflow_runs(
        &mut self,
        workflow_runs: Vec<WorkflowRun>,
        total_count: usize,
        next_page: Option<usize>,
    ) {
        self.workflow_runs = workflow_runs;
        self.workflow_run_total_count = Some(total_count);
        self.next_workflow_run_page = next_page;
        self.has_appended_runs = false;
        self.more_runs_load.reset();
    }

    pub(crate) fn append_workflow_runs(
        &mut self,
        workflow_runs: Vec<WorkflowRun>,
        total_count: usize,
        next_page: Option<usize>,
    ) -> usize {
        let previous_count = self.workflow_runs.len();
        let mut existing_ids = self
            .workflow_runs
            .iter()
            .map(|run| run.id)
            .collect::<std::collections::HashSet<_>>();
        self.workflow_runs.extend(
            workflow_runs
                .into_iter()
                .filter(|run| existing_ids.insert(run.id)),
        );
        self.workflow_run_total_count = Some(total_count);
        self.next_workflow_run_page = next_page;
        self.has_appended_runs = true;
        self.workflow_runs.len() - previous_count
    }

    fn clear_workflow_runs(&mut self) {
        self.workflow_runs.clear();
        self.workflow_run_total_count = None;
        self.next_workflow_run_page = None;
        self.has_appended_runs = false;
        self.more_runs_load.reset();
        self.run_list.scroll_to(ListOffset::default());
    }

    pub(crate) fn mark_runs_stale(&mut self) {
        self.runs_load.reset();
        self.more_runs_load.reset();
    }

    pub(crate) fn workflow_run_total_count(&self) -> Option<usize> {
        self.workflow_run_total_count
    }

    pub(crate) fn has_appended_runs(&self) -> bool {
        self.has_appended_runs
    }

    pub(crate) fn next_workflow_run_page(&self) -> Option<usize> {
        self.next_workflow_run_page
    }
}

#[cfg(test)]
mod tests {
    use harbor_domain::RepoId;

    use crate::test_fixtures::workflow_run;

    use super::RepositoryActionsUiState;

    #[test]
    fn selecting_workflow_resets_run_load() {
        let mut state = RepositoryActionsUiState::new();
        state.reset_for_repository(RepoId::new("acme", "app"));
        state.runs_load.start();
        state.runs_load.succeed();

        assert!(state.select_workflow(Some(42)));
        assert!(state.runs_load.should_load());
        assert_eq!(state.selected_workflow_id(), Some(42));
    }

    #[test]
    fn repository_change_clears_actions_state() {
        let mut state = RepositoryActionsUiState::new();
        state.reset_for_repository(RepoId::new("acme", "app"));
        state.select_workflow(Some(42));
        state.workflows_load.start();
        state.workflows_load.succeed();

        state.reset_for_repository(RepoId::new("acme", "other"));

        assert!(state.workflows().is_empty());
        assert!(state.workflow_runs().is_empty());
        assert_eq!(state.selected_workflow_id(), None);
        assert!(state.workflows_load.should_load());
    }

    #[test]
    fn appending_run_page_deduplicates_runs_and_updates_pagination() {
        let mut state = RepositoryActionsUiState::new();
        let first_run = workflow_run();
        let mut second_run = first_run.clone();
        second_run.id += 1;
        state.replace_workflow_runs(vec![first_run.clone()], 250, Some(2));

        let appended_count =
            state.append_workflow_runs(vec![first_run, second_run.clone()], 250, Some(3));

        assert_eq!(appended_count, 1);
        assert_eq!(state.workflow_runs(), &[workflow_run(), second_run]);
        assert_eq!(state.workflow_run_total_count(), Some(250));
        assert_eq!(state.next_workflow_run_page(), Some(3));
    }
}
