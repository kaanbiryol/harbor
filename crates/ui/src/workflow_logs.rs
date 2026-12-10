use std::sync::Arc;

use gpui::{Context, Entity, EventEmitter, IntoElement, Render, Window};
use harbor_domain::{
    RepoId, WorkflowJob, WorkflowRun, WorkflowStatus, failed_or_first_workflow_run,
};
use harbor_github::GitHubWorkflowApi;
use harbor_logs::LogChunk;

use crate::gpui_component::input::{InputEvent, InputState};

mod loading;
mod navigation;
mod render;
mod state;
pub(crate) use state::WorkflowLogState;

pub(crate) struct WorkflowLogView {
    github_api: Arc<dyn GitHubWorkflowApi>,
    repository: RepoId,
    pub(crate) runs: Arc<Vec<WorkflowRun>>,
    pub(crate) runs_loading: bool,
    pub(crate) jobs: Arc<Vec<WorkflowJob>>,
    pub(crate) state: WorkflowLogState,
    pub(crate) code_font_size: f32,
    status: String,
}

pub(crate) struct WorkflowLogUpdate {
    pub(crate) chunk: Option<Arc<LogChunk>>,
    pub(crate) jobs: Arc<Vec<WorkflowJob>>,
    pub(crate) status: String,
    /// Set when this update reports a failure, so the workspace can raise it as a toast.
    pub(crate) error: Option<String>,
}

impl EventEmitter<WorkflowLogUpdate> for WorkflowLogView {}

impl WorkflowLogView {
    pub(crate) fn new(
        github_api: Arc<dyn GitHubWorkflowApi>,
        repository: RepoId,
        search_input: Entity<InputState>,
        code_font_size: f32,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut state = WorkflowLogState::new();
        state.search_subscription = Some(cx.subscribe(&search_input, |view, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                view.filter_workflow_logs(cx);
            }
        }));
        state.search_input = Some(search_input);
        Self {
            github_api,
            repository,
            state,
            code_font_size,
            runs: Arc::new(Vec::new()),
            runs_loading: false,
            jobs: Arc::new(Vec::new()),
            status: String::new(),
        }
    }

    pub(crate) fn set_runs(&mut self, runs: Arc<Vec<WorkflowRun>>, cx: &mut Context<Self>) {
        if Arc::ptr_eq(&self.runs, &runs) {
            return;
        }
        // The jobs of a run that had finished and was not run again do not change.
        let previous_runs = &self.runs;
        self.state.navigation_task = None;
        self.state.navigation_jobs.retain(|run_id, jobs| {
            jobs.is_ok()
                && finished_attempt(previous_runs, *run_id)
                    .is_some_and(|attempt| finished_attempt(&runs, *run_id) == Some(attempt))
        });
        // Logs of a run that is gone or was run again no longer apply; a run that is still
        // there stays selected.
        let selected_run_gone = self
            .state
            .selected_run
            .is_some_and(|id| !runs.iter().any(|run| run.id == id));
        let logs_outdated = self
            .state
            .chunk()
            .is_some_and(|chunk| !runs.iter().any(|run| logs_belong_to(chunk, run)));
        if selected_run_gone || logs_outdated {
            let selected_run = self.state.selected_run.filter(|_| !selected_run_gone);
            self.state.clear_content();
            self.state.selected_run = selected_run;
            self.jobs = Arc::new(Vec::new());
        }
        self.runs = runs;
        cx.notify();
    }

    /// Shows the logs cached with the pull request, unless their run was run again since.
    pub(crate) fn restore_logs(
        &mut self,
        chunk: Option<Arc<LogChunk>>,
        jobs: Arc<Vec<WorkflowJob>>,
    ) {
        let chunk = chunk.filter(|chunk| self.runs.iter().any(|run| logs_belong_to(chunk, run)));
        if chunk.is_some() {
            self.jobs = jobs;
        }
        self.state.restore_chunk(chunk);
    }

    pub(crate) fn set_runs_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        if self.runs_loading != loading {
            self.runs_loading = loading;
            cx.notify();
        }
    }

    pub(crate) fn selected_workflow_run_for_logs(&self) -> Option<&WorkflowRun> {
        self.runs
            .iter()
            .find(|run| Some(run.id) == self.state.selected_run)
            .or_else(|| failed_or_first_workflow_run(&self.runs))
    }

    pub(crate) fn load_if_needed(&mut self, cx: &mut Context<Self>) {
        if !self.state.is_loading() && self.state.chunk().is_none() && self.state.error().is_none()
        {
            self.load_selected_workflow_logs(cx);
        }
        self.load_workflow_log_navigation(cx);
    }

    fn publish(&self, cx: &mut Context<Self>) {
        self.emit_update(None, cx);
    }

    fn publish_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.status = message.clone();
        self.emit_update(Some(message), cx);
    }

    fn emit_update(&self, error: Option<String>, cx: &mut Context<Self>) {
        cx.emit(WorkflowLogUpdate {
            chunk: self.state.shared_chunk(),
            jobs: self.jobs.clone(),
            status: self.status.clone(),
            error,
        });
    }
}

fn logs_belong_to(chunk: &LogChunk, run: &WorkflowRun) -> bool {
    chunk.run_id == run.id && chunk.run_attempt == run.run_attempt
}

fn finished_attempt(runs: &[WorkflowRun], run_id: u64) -> Option<Option<u64>> {
    runs.iter()
        .find(|run| run.id == run_id && run.status == WorkflowStatus::Completed)
        .map(|run| run.run_attempt)
}

impl Render for WorkflowLogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render::render_logs_panel(self, cx)
    }
}
