mod panel;

pub(crate) use panel::WorkflowLogPanelState;

use gpui::{AppContext, Context, Entity};

use super::PullRequestDetailView;
use crate::{
    actions::PanelTab,
    workflow_logs::{WorkflowLogUpdate, WorkflowLogView},
};

impl PullRequestDetailView {
    pub(crate) fn ensure_workflow_log_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Entity<WorkflowLogView>> {
        let key = self.selected_pull_request_detail_key()?;
        let runs = self.selected.detail.shared_workflow_runs();
        let runs_loading = self.selected.detail.workflows_load.is_loading()
            || self.selected.detail.workflows_load.should_load();
        if let Some(logs) = &self.workflow_log_panel.view {
            logs.update(cx, |logs, cx| {
                logs.code_font_size = self.context.preferences.code_font_size;
                logs.set_runs(runs, cx);
                logs.set_runs_loading(runs_loading, cx);
            });
            return Some(logs.clone());
        }
        let repository = self.selected_pull_request()?.repo.clone();
        let github_api = self.github_api_for_request();
        let input = self.workflow_log_panel.search_input.clone();
        let font_size = self.context.preferences.code_font_size;
        let jobs = self.selected.detail.shared_workflow_jobs();
        let chunk = self.selected.detail.log_chunk.clone();
        let logs = cx.new(|cx| {
            let mut logs = WorkflowLogView::new(github_api, repository, input, font_size, cx);
            logs.set_runs(runs, cx);
            logs.runs_loading = runs_loading;
            logs.jobs = jobs;
            logs.state.restore_chunk(chunk);
            logs.filter_workflow_logs(cx);
            logs
        });
        let auth_generation = self.context.auth_generation;
        self.workflow_log_panel.subscription = Some(cx.subscribe(
            &logs,
            move |view, _, update: &WorkflowLogUpdate, cx| {
                if view.context.auth_generation != auth_generation
                    || !view.selected_pull_request_matches(&key)
                {
                    return;
                }
                view.selected.detail.log_chunk = update.chunk.clone();
                view.selected
                    .detail
                    .restore_workflow_jobs(update.jobs.clone());
                match &update.error {
                    Some(error) => view.report_error(error.clone(), cx),
                    None => view.set_status(update.status.clone(), cx),
                }
                view.cache_current_pull_request_detail_snapshot(cx);
                cx.notify();
            },
        ));
        self.workflow_log_panel.view = Some(logs.clone());
        Some(logs)
    }

    pub(crate) fn open_check_logs(&mut self, run_id: u64, job: String, cx: &mut Context<Self>) {
        self.workflow_log_panel.pending_check = Some((run_id, job));
        self.select_panel_tab(PanelTab::Logs, cx);
    }

    pub(crate) fn load_selected_workflow_logs(&mut self, cx: &mut Context<Self>) {
        self.active_tab = PanelTab::Logs;
        if let Some(logs) = self.ensure_workflow_log_view(cx) {
            logs.update(cx, |logs, cx| logs.load_selected_workflow_logs(cx));
        }
    }

    pub(crate) fn load_workflow_log_navigation(&mut self, cx: &mut Context<Self>) {
        if let Some(logs) = self.ensure_workflow_log_view(cx) {
            if self.workflow_log_panel.pending_check.is_some()
                && self.selected.detail.workflows_load.is_loading()
            {
                return;
            }
            let pending = self.workflow_log_panel.pending_check.take();
            logs.update(cx, |logs, cx| {
                if let Some((run_id, job)) = pending {
                    if logs.runs.iter().any(|run| run.id == run_id) {
                        logs.select_workflow_log_section(run_id, Some((job, None)), cx);
                        logs.load_workflow_log_navigation(cx);
                    } else {
                        logs.state.clear_content();
                        logs.state
                            .apply_log_failure("The workflow run for this check is unavailable.");
                        cx.notify();
                    }
                } else {
                    logs.load_if_needed(cx);
                }
            });
        }
    }
}
