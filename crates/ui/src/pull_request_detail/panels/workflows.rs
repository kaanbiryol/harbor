use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
};
use crate::list_sync::sync_virtual_list_item_count;
use gpui::{Context, IntoElement, ListState, div, prelude::*};
use harbor_domain::{
    PullRequest, RepoId, Workflow, WorkflowRun, dispatchable_workflow_run,
    failed_or_first_workflow_run,
};

use crate::icons::Octicon;
use crate::pull_request_detail::WorkflowAction;
use crate::visual::color;
use crate::{load_status::LoadStatus, pull_request_detail::PullRequestDetailView};

use crate::widgets::{render_empty_state, render_error_panel_card, render_loading_skeleton_rows};

mod runs;
mod sidebar;

use runs::{RepositoryWorkflowRunsRenderInput, render_repository_workflow_runs};
use sidebar::render_workflow_sidebar;

pub(crate) struct ActionsPanelRenderInput<'a> {
    pub(crate) repository: Option<&'a RepoId>,
    pub(crate) pr: Option<&'a PullRequest>,
    pub(crate) repository_workflows: &'a [Workflow],
    pub(crate) selected_repository_workflow_id: Option<u64>,
    pub(crate) repository_workflow_runs: &'a [WorkflowRun],
    pub(crate) repository_workflow_run_total_count: Option<usize>,
    pub(crate) repository_workflow_runs_has_next_page: bool,
    pub(crate) repository_workflows_load: &'a LoadStatus,
    pub(crate) repository_runs_load: &'a LoadStatus,
    pub(crate) repository_more_runs_load: &'a LoadStatus,
    pub(crate) selected_pr_workflow_runs: &'a [WorkflowRun],
    pub(crate) selected_pr_workflows_load: &'a LoadStatus,
    pub(crate) running_action: Option<WorkflowAction>,
    pub(crate) workflow_list_state: ListState,
    pub(crate) run_list_state: ListState,
}

pub(crate) fn render_actions_panel(
    input: ActionsPanelRenderInput<'_>,
    cx: &mut Context<PullRequestDetailView>,
) -> impl IntoElement {
    let ActionsPanelRenderInput {
        repository,
        pr,
        repository_workflows,
        selected_repository_workflow_id,
        repository_workflow_runs,
        repository_workflow_run_total_count,
        repository_workflow_runs_has_next_page,
        repository_workflows_load,
        repository_runs_load,
        repository_more_runs_load,
        selected_pr_workflow_runs,
        selected_pr_workflows_load,
        running_action,
        workflow_list_state,
        run_list_state,
    } = input;

    sync_virtual_list_item_count(&workflow_list_state, repository_workflows.len() + 1);
    sync_virtual_list_item_count(&run_list_state, repository_workflow_runs.len());

    div()
        .id("actions-panel")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_2()
        .when(repository.is_none(), |element| {
            element.child(
                render_empty_state(
                    Octicon::Gear,
                    "No repository selected",
                    "Choose a repository before loading GitHub Actions workflows and runs.",
                )
                .debug_selector(|| "actions-empty-state".to_string()),
            )
        })
        .when_some(repository, |element, repository| {
            element
                .child(render_selected_pull_request_workflow_actions(
                    pr,
                    selected_pr_workflow_runs,
                    selected_pr_workflows_load,
                    running_action,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .gap_2()
                        .child(render_workflow_sidebar(
                            repository_workflows,
                            repository_workflows_load,
                            workflow_list_state,
                            cx,
                        ))
                        .child(render_repository_workflow_runs(
                            RepositoryWorkflowRunsRenderInput {
                                repository,
                                workflows: repository_workflows,
                                selected_workflow_id: selected_repository_workflow_id,
                                workflow_runs: repository_workflow_runs,
                                total_count: repository_workflow_run_total_count,
                                has_next_page: repository_workflow_runs_has_next_page,
                                load: repository_runs_load,
                                more_load: repository_more_runs_load,
                                list_state: run_list_state,
                            },
                            cx,
                        )),
                )
        })
}

fn render_selected_pull_request_workflow_actions(
    pr: Option<&PullRequest>,
    workflow_runs: &[WorkflowRun],
    load: &LoadStatus,
    running_action: Option<WorkflowAction>,
    cx: &mut Context<PullRequestDetailView>,
) -> impl IntoElement {
    let is_loading = load.is_loading();
    let error = load.error();
    let rerun_target = failed_or_first_workflow_run(workflow_runs);
    let dispatch_target = dispatchable_workflow_run(workflow_runs).map(|(run, _)| run);
    let can_rerun = pr.is_some()
        && !is_loading
        && error.is_none()
        && rerun_target.is_some()
        && running_action.is_none();
    let can_dispatch = pr.is_some_and(|pr| !pr.is_cross_repository)
        && !is_loading
        && error.is_none()
        && dispatch_target.is_some()
        && running_action.is_none();

    div()
        .w_full()
        .min_w_0()
        .pb_3()
        .border_b_1()
        .border_color(color::border_subtle())
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .font_medium()
                                .truncate()
                                .child(selected_pull_request_actions_title(pr)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color::text_muted())
                                .truncate()
                                .child(selected_pull_request_actions_subtitle(
                                    pr,
                                    dispatch_target,
                                    rerun_target,
                                )),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("trigger-build")
                                .icon(Octicon::Sync)
                                .label("Trigger build")
                                .small()
                                .outline()
                                .loading(running_action == Some(WorkflowAction::DispatchBuild))
                                .disabled(!can_dispatch)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.run_workflow_action(WorkflowAction::DispatchBuild, cx);
                                })),
                        )
                        .child(
                            Button::new("rerun-failed-jobs")
                                .icon(Octicon::Sync)
                                .label("Rerun failed")
                                .small()
                                .ghost()
                                .loading(running_action == Some(WorkflowAction::RerunFailedJobs))
                                .disabled(!can_rerun)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.run_workflow_action(WorkflowAction::RerunFailedJobs, cx);
                                })),
                        ),
                ),
        )
        .when(is_loading && workflow_runs.is_empty(), |element| {
            element.child(render_loading_skeleton_rows(
                "selected-pr-workflow-actions-loading-skeleton",
                1,
                36.0,
            ))
        })
        .when_some(error.map(str::to_string), |element, error| {
            element.child(render_error_panel_card(error))
        })
}

fn selected_pull_request_actions_title(pr: Option<&PullRequest>) -> String {
    pr.map(|pr| format!("Pull request #{}", pr.number))
        .unwrap_or_else(|| "No pull request selected".to_string())
}

fn selected_pull_request_actions_subtitle(
    pr: Option<&PullRequest>,
    dispatch_target: Option<&WorkflowRun>,
    rerun_target: Option<&WorkflowRun>,
) -> String {
    let Some(pr) = pr else {
        return "Select a pull request to dispatch or rerun its workflows".to_string();
    };
    let Some(dispatch_target) = dispatch_target.or(rerun_target) else {
        return format!("No workflow runs on {}", pr.head_ref);
    };

    format!("{} on {}", dispatch_target.label(), pr.head_ref)
}
