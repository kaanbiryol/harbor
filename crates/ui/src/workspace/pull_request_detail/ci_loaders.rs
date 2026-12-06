use gpui::Context;
use harbor_domain::{CheckRun, checks_summary_from_runs};
use harbor_sync::{
    SyncTarget, refresh_pull_request_check_runs, refresh_pull_request_workflow_runs,
};

use crate::{
    actions::PanelTab,
    workspace::{
        AppView, SelectedPullRequestTaskKind, pull_request_detail::SelectedPullRequestLoad,
    },
};

impl AppView {
    pub(in crate::workspace) fn apply_check_runs(&mut self, check_runs: Vec<CheckRun>) {
        let summary = checks_summary_from_runs(&check_runs);
        self.selected.detail.replace_check_runs(check_runs);
        if let Some(selected) = self.selected_pull_request_mut() {
            selected.checks_summary = summary;
        }
    }

    pub(in crate::workspace) fn spawn_pull_request_checks_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.should_load_checks() {
            return;
        }

        self.selected.detail.start_checks_load();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let detail_key = load.detail_key();
        let SelectedPullRequestLoad {
            repo,
            number,
            head_sha,
            ..
        } = load;
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Checks,
            detail_key,
            "failed to update pull request checks state",
            async move {
                refresh_pull_request_check_runs(
                    github_api.as_ref(),
                    store.as_ref(),
                    &repo,
                    number,
                    &head_sha,
                )
                .await
            },
            move |view, refresh, _| {
                view.report_cache_error(refresh.cache_error);
                match refresh.result {
                    Ok(check_runs) => {
                        view.mark_sync_success(SyncTarget::SelectedPullRequestChecks);
                        let count = check_runs.len();
                        view.apply_check_runs(check_runs);
                        view.selected.detail.apply_checks_success();

                        view.status = format!("Loaded {count} check runs for PR #{number}");
                    }
                    Err(error) => {
                        view.mark_sync_failure(SyncTarget::SelectedPullRequestChecks);
                        view.selected.detail.clear_check_runs();
                        view.selected.detail.apply_checks_failure(error.to_string());
                        view.status = format!("Failed to load checks for PR #{number}");
                    }
                }
            },
            cx,
        );
    }

    pub(in crate::workspace) fn spawn_pull_request_workflows_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.should_load_workflows() {
            return;
        }

        self.selected.detail.start_workflows_load();
        let github_api = self.github_api_for_request();
        let store = self.cache_store();
        let detail_key = load.detail_key();
        let SelectedPullRequestLoad {
            repo,
            number,
            head_sha,
            ..
        } = load;
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Workflows,
            detail_key,
            "failed to update pull request workflow state",
            async move {
                refresh_pull_request_workflow_runs(
                    github_api.as_ref(),
                    store.as_ref(),
                    &repo,
                    number,
                    &head_sha,
                )
                .await
            },
            move |view, refresh, cx| {
                view.report_cache_error(refresh.cache_error);
                match refresh.result {
                    Ok(workflow_runs) => {
                        view.mark_sync_success(SyncTarget::SelectedPullRequestWorkflows);
                        let count = workflow_runs.len();
                        view.selected.detail.replace_workflow_runs(workflow_runs);
                        view.selected.detail.apply_workflows_success();
                        view.status = format!("Loaded {count} workflow runs for PR #{number}");

                        if view.active_tab == PanelTab::Logs
                            && !view.selected.detail.workflow_runs().is_empty()
                        {
                            view.load_selected_workflow_logs(cx);
                            view.load_workflow_log_navigation(cx);
                        }
                    }
                    Err(error) => {
                        view.mark_sync_failure(SyncTarget::SelectedPullRequestWorkflows);
                        view.selected.detail.clear_workflow_runs();
                        view.selected
                            .detail
                            .apply_workflows_failure(error.to_string());
                        view.status = format!("Failed to load workflow runs for PR #{number}");
                    }
                }
            },
            cx,
        );
    }
}
