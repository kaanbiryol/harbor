use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui::UniformListScrollHandle;
use harbor_domain::{
    CheckRun, DiffFile, FileViewedState, PullRequestCommit, StackMergeOutcome, WorkflowJob,
    WorkflowRun,
};

use crate::{diff::ParsedDiff, load_status::LoadStatus};

pub(crate) struct PullRequestDetailUiState {
    pub(crate) stack: Option<Arc<harbor_domain::PullRequestStack>>,
    pub(crate) stack_load: LoadStatus,
    pub(crate) stack_merge_outcome: Option<StackMergeOutcome>,
    pub(crate) stack_scroll: UniformListScrollHandle,
    files: Arc<Vec<DiffFile>>,
    diffs: Arc<Vec<Option<ParsedDiff>>>,
    check_runs: Arc<Vec<CheckRun>>,
    commits: Arc<Vec<PullRequestCommit>>,
    workflow_runs: Arc<Vec<WorkflowRun>>,
    workflow_jobs: Arc<Vec<WorkflowJob>>,
    details_available: bool,
    pub(crate) details_load: LoadStatus,
    pub(crate) files_load: LoadStatus,
    pub(crate) viewed_states_load: LoadStatus,
    /// Files marked while their viewed states load, which the answer may be too old for.
    marked_during_viewed_states_load: HashSet<String>,
    pub(crate) checks_load: LoadStatus,
    pub(crate) commits_load: LoadStatus,
    pub(crate) workflows_load: LoadStatus,
    pub(crate) log_chunk: Option<Arc<harbor_logs::LogChunk>>,
}

/// Each section's load status as a detail snapshot keeps it, so a section that failed is
/// restored as failed and not as loaded and empty.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PullRequestDetailLoadedState {
    pub(crate) details: LoadStatus,
    pub(crate) files: LoadStatus,
    pub(crate) viewed_states: LoadStatus,
    pub(crate) checks: LoadStatus,
    pub(crate) commits: LoadStatus,
    pub(crate) workflows: LoadStatus,
    pub(crate) reviews: LoadStatus,
}

impl Default for PullRequestDetailUiState {
    fn default() -> Self {
        Self::new()
    }
}

impl PullRequestDetailUiState {
    pub(crate) fn new() -> Self {
        Self {
            stack: None,
            stack_load: LoadStatus::Idle,
            stack_merge_outcome: None,
            stack_scroll: UniformListScrollHandle::new(),
            files: Arc::new(Vec::new()),
            diffs: Arc::new(Vec::new()),
            check_runs: Arc::new(Vec::new()),
            commits: Arc::new(Vec::new()),
            workflow_runs: Arc::new(Vec::new()),
            workflow_jobs: Arc::new(Vec::new()),
            details_available: false,
            details_load: LoadStatus::Idle,
            files_load: LoadStatus::Idle,
            viewed_states_load: LoadStatus::Idle,
            marked_during_viewed_states_load: HashSet::new(),
            checks_load: LoadStatus::Idle,
            commits_load: LoadStatus::Idle,
            workflows_load: LoadStatus::Idle,
            log_chunk: None,
        }
    }

    pub(crate) fn reset_for_selection(&mut self) {
        self.stack = None;
        self.stack_load.reset();
        self.stack_merge_outcome = None;
        self.details_available = false;
        self.details_load.reset();
        self.files_load.reset();
        self.viewed_states_load.reset();
        self.checks_load.reset();
        self.commits_load.reset();
        self.workflows_load.reset();
    }

    pub(crate) fn restore_loaded_sections(&mut self, sections: PullRequestDetailLoadedState) {
        self.details_available = sections.details.is_finished();
        self.details_load = sections.details;
        self.files_load = sections.files;
        self.viewed_states_load = sections.viewed_states;
        self.checks_load = sections.checks;
        self.commits_load = sections.commits;
        self.workflows_load = sections.workflows;
    }

    /// Returns the replaced files and diffs.
    pub(crate) fn replace_diff_files(
        &mut self,
        files: Vec<DiffFile>,
        diffs: Vec<Option<ParsedDiff>>,
    ) -> (Arc<Vec<DiffFile>>, Arc<Vec<Option<ParsedDiff>>>) {
        (
            std::mem::replace(&mut self.files, Arc::new(files)),
            std::mem::replace(&mut self.diffs, Arc::new(diffs)),
        )
    }

    pub(crate) fn restore_diff_files(
        &mut self,
        files: Arc<Vec<DiffFile>>,
        diffs: Arc<Vec<Option<ParsedDiff>>>,
    ) {
        self.files = files;
        self.diffs = diffs;
    }

    pub(crate) fn files(&self) -> &[DiffFile] {
        self.files.as_slice()
    }

    pub(crate) fn shared_files(&self) -> Arc<Vec<DiffFile>> {
        self.files.clone()
    }

    pub(crate) fn start_viewed_states_load(&mut self) {
        self.viewed_states_load.start();
        self.marked_during_viewed_states_load.clear();
    }

    pub(crate) fn set_file_viewed_state(&mut self, path: &str, viewed_state: FileViewedState) {
        if let Some(file) = Arc::make_mut(&mut self.files)
            .iter_mut()
            .find(|file| file.path == path)
        {
            file.viewed_state = viewed_state;
        }
        if self.viewed_states_load.is_loading() {
            self.marked_during_viewed_states_load
                .insert(path.to_string());
        }
    }

    /// Sets the viewed states from `viewed_states`, by path, except for files marked since
    /// they were asked for.
    pub(crate) fn set_file_viewed_states(
        &mut self,
        viewed_states: &HashMap<String, FileViewedState>,
    ) {
        for file in Arc::make_mut(&mut self.files) {
            if self.marked_during_viewed_states_load.contains(&file.path) {
                continue;
            }
            file.viewed_state = viewed_states
                .get(&file.path)
                .copied()
                .unwrap_or(FileViewedState::Unviewed);
        }
    }

    /// Gives `files` the viewed states of the shown files with the same paths.
    pub(crate) fn copy_viewed_states_to(&self, files: &mut [DiffFile]) {
        if self.files.is_empty() {
            return;
        }
        let shown_states = self
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.viewed_state))
            .collect::<HashMap<_, _>>();
        for file in files {
            if let Some(viewed_state) = shown_states.get(file.path.as_str()) {
                file.viewed_state = *viewed_state;
            }
        }
    }

    pub(crate) fn diffs(&self) -> &[Option<ParsedDiff>] {
        self.diffs.as_slice()
    }

    pub(crate) fn shared_diffs(&self) -> Arc<Vec<Option<ParsedDiff>>> {
        self.diffs.clone()
    }

    pub(crate) fn clear_diff_files(&mut self) {
        self.files = Arc::new(Vec::new());
        self.diffs = Arc::new(Vec::new());
    }

    pub(crate) fn replace_parsed_diff(&mut self, file_index: usize, diff: ParsedDiff) -> bool {
        let Some(slot) = Arc::make_mut(&mut self.diffs).get_mut(file_index) else {
            return false;
        };

        *slot = Some(diff);
        true
    }

    pub(crate) fn replace_check_runs(&mut self, check_runs: Vec<CheckRun>) {
        self.check_runs = Arc::new(check_runs);
    }

    pub(crate) fn restore_check_runs(&mut self, check_runs: Arc<Vec<CheckRun>>) {
        self.check_runs = check_runs;
    }

    pub(crate) fn check_runs(&self) -> &[CheckRun] {
        self.check_runs.as_slice()
    }

    pub(crate) fn shared_check_runs(&self) -> Arc<Vec<CheckRun>> {
        self.check_runs.clone()
    }

    pub(crate) fn replace_commits(&mut self, commits: Vec<PullRequestCommit>) {
        self.commits = Arc::new(commits);
    }

    pub(crate) fn restore_commits(&mut self, commits: Arc<Vec<PullRequestCommit>>) {
        self.commits = commits;
    }
    pub(crate) fn commits(&self) -> &[PullRequestCommit] {
        self.commits.as_slice()
    }

    pub(crate) fn shared_commits(&self) -> Arc<Vec<PullRequestCommit>> {
        self.commits.clone()
    }
    pub(crate) fn clear_commits(&mut self) {
        self.commits = Arc::new(Vec::new());
    }

    pub(crate) fn replace_workflow_runs(&mut self, workflow_runs: Vec<WorkflowRun>) {
        self.workflow_runs = Arc::new(workflow_runs);
    }

    pub(crate) fn restore_workflow_runs(&mut self, workflow_runs: Arc<Vec<WorkflowRun>>) {
        self.workflow_runs = workflow_runs;
    }

    pub(crate) fn workflow_runs(&self) -> &[WorkflowRun] {
        self.workflow_runs.as_slice()
    }

    pub(crate) fn shared_workflow_runs(&self) -> Arc<Vec<WorkflowRun>> {
        self.workflow_runs.clone()
    }

    pub(crate) fn restore_workflow_jobs(&mut self, workflow_jobs: Arc<Vec<WorkflowJob>>) {
        self.workflow_jobs = workflow_jobs;
    }

    pub(crate) fn shared_workflow_jobs(&self) -> Arc<Vec<WorkflowJob>> {
        self.workflow_jobs.clone()
    }

    pub(crate) fn loaded_sections(&self, reviews: LoadStatus) -> PullRequestDetailLoadedState {
        PullRequestDetailLoadedState {
            details: self.details_load.clone(),
            files: self.files_load.clone(),
            // A read that failed or is dropped on leaving starts again on return.
            viewed_states: if self.viewed_states_load.is_loaded() {
                LoadStatus::Loaded
            } else {
                LoadStatus::Idle
            },
            checks: self.checks_load.clone(),
            commits: self.commits_load.clone(),
            workflows: self.workflows_load.clone(),
            reviews,
        }
    }

    pub(crate) fn is_any_loading(&self) -> bool {
        self.details_load.is_loading()
            || self.files_load.is_loading()
            || self.checks_load.is_loading()
            || self.commits_load.is_loading()
            || self.workflows_load.is_loading()
    }

    pub(crate) fn has_cache_blocking_error(&self) -> bool {
        self.details_load.error().is_some() || self.files_load.error().is_some()
    }

    pub(crate) fn apply_details_success(&mut self) {
        self.details_available = true;
        self.details_load.succeed();
    }

    pub(crate) fn mark_details_available(&mut self) {
        self.details_available = true;
    }

    pub(crate) fn details_ready(&self) -> bool {
        self.details_available || self.details_load.is_finished()
    }
}
