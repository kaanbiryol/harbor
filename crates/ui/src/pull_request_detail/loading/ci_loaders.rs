use gpui::Context;
use harbor_domain::{CheckRun, checks_summary_from_runs};
use harbor_sync::{
    SyncTarget, refresh_pull_request_check_runs, refresh_pull_request_workflow_runs,
};

use crate::{
    actions::PanelTab,
    pull_request_detail::{
        PullRequestDetailView, PullRequestPatch, SelectedPullRequestTaskKind,
        loading::SelectedPullRequestLoad,
    },
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn apply_check_runs(
        &mut self,
        check_runs: Vec<CheckRun>,
        cx: &mut Context<Self>,
    ) {
        let summary = checks_summary_from_runs(&check_runs);
        self.selected.detail.replace_check_runs(check_runs);
        self.update_selected_pull_request(PullRequestPatch::ChecksSummary(summary), cx);
    }

    /// A workflow action changes only the runs and their checks.
    pub(in crate::pull_request_detail) fn reload_selected_checks_and_workflows(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(load) = self
            .selected_pull_request()
            .map(SelectedPullRequestLoad::from_pull_request)
        else {
            return;
        };
        self.selected.detail.checks_load.reset();
        self.selected.detail.workflows_load.reset();
        self.spawn_pull_request_checks_loader(load.clone(), cx);
        self.spawn_pull_request_workflows_loader(load, cx);
    }

    pub(in crate::pull_request_detail) fn spawn_pull_request_checks_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.checks_load.should_load() {
            return;
        }

        self.selected.detail.checks_load.start();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let detail_key = load.detail_key();
        let SelectedPullRequestLoad {
            pull_request,
            head_sha,
        } = load;
        let number = pull_request.number;
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Checks,
            detail_key,
            "failed to update pull request checks state",
            async move {
                refresh_pull_request_check_runs(
                    github_api.as_ref(),
                    store.as_ref(),
                    &pull_request,
                    &head_sha,
                )
                .await
            },
            move |view, refresh, cx| {
                view.report_cache_error(refresh.cache_error, cx);
                match refresh.result {
                    Ok(check_runs) => {
                        view.mark_sync_success(SyncTarget::SelectedPullRequestChecks, cx);
                        let count = check_runs.len();
                        view.apply_check_runs(check_runs, cx);
                        view.selected.detail.checks_load.succeed();

                        view.set_status(format!("Loaded {count} check runs for PR #{number}"), cx);
                    }
                    Err(error) => {
                        view.mark_sync_failure(SyncTarget::SelectedPullRequestChecks, cx);
                        // Checks already shown stay next to the error.
                        view.selected.detail.checks_load.fail(error.to_string());
                        view.set_status(format!("Failed to load checks for PR #{number}"), cx);
                    }
                }
            },
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn spawn_pull_request_workflows_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.workflows_load.should_load() {
            return;
        }

        self.selected.detail.workflows_load.start();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let detail_key = load.detail_key();
        let SelectedPullRequestLoad {
            pull_request,
            head_sha,
        } = load;
        let number = pull_request.number;
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Workflows,
            detail_key,
            "failed to update pull request workflow state",
            async move {
                refresh_pull_request_workflow_runs(
                    github_api.as_ref(),
                    store.as_ref(),
                    &pull_request,
                    &head_sha,
                )
                .await
            },
            move |view, refresh, cx| {
                view.report_cache_error(refresh.cache_error, cx);
                match refresh.result {
                    Ok(workflow_runs) => {
                        view.mark_sync_success(SyncTarget::SelectedPullRequestWorkflows, cx);
                        let count = workflow_runs.len();
                        view.selected.detail.replace_workflow_runs(workflow_runs);
                        view.selected.detail.workflows_load.succeed();
                        view.set_status(
                            format!("Loaded {count} workflow runs for PR #{number}"),
                            cx,
                        );

                        if view.active_tab == PanelTab::Logs
                            && (!view.selected.detail.workflow_runs().is_empty()
                                || view.workflow_log_panel.pending_check.is_some())
                        {
                            if view.workflow_log_panel.pending_check.is_none() {
                                view.refresh_selected_workflow_logs(cx);
                            }
                            view.load_workflow_log_navigation(cx);
                        }
                    }
                    Err(error) => {
                        view.mark_sync_failure(SyncTarget::SelectedPullRequestWorkflows, cx);
                        // Runs already shown stay next to the error.
                        view.selected.detail.workflows_load.fail(error.to_string());
                        if view.active_tab == PanelTab::Logs
                            && view.workflow_log_panel.pending_check.take().is_some()
                            && let Some(logs) = view.ensure_workflow_log_view(cx)
                        {
                            logs.update(cx, |logs, cx| {
                                logs.state.clear_content();
                                logs.state.apply_log_failure(error.to_string());
                                cx.notify();
                            });
                        }
                        view.set_status(
                            format!("Failed to load workflow runs for PR #{number}"),
                            cx,
                        );
                    }
                }
            },
            cx,
        );
    }
}
