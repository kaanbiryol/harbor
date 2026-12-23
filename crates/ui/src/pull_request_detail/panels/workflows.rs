use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
};
use crate::list_sync::sync_virtual_list_item_count;
use gpui::{Context, IntoElement, ListState, div, list, prelude::*};
use harbor_domain::{
    PullRequest, WorkflowRun, dispatchable_workflow_run, failed_or_first_workflow_run,
};

use crate::icons::Octicon;
use crate::pull_request_detail::WorkflowAction;
use crate::visual::color;
use crate::{load_status::LoadStatus, pull_request_detail::PullRequestDetailView};

use crate::widgets::{
    render_empty_state, render_error_panel_card, render_loading_panel_skeleton,
    workflow_run::render_workflow_run_row,
};

pub(crate) struct ActionsPanelRenderInput<'a> {
    pub(crate) pr: Option<&'a PullRequest>,
    pub(crate) workflow_runs: &'a [WorkflowRun],
    pub(crate) load: &'a LoadStatus,
    pub(crate) running_action: Option<WorkflowAction>,
    pub(crate) list_state: ListState,
}

/// The workflow runs of the pull request's head commit, and the actions on them.
pub(crate) fn render_actions_panel(
    input: ActionsPanelRenderInput<'_>,
    cx: &mut Context<PullRequestDetailView>,
) -> impl IntoElement {
    let ActionsPanelRenderInput {
        pr,
        workflow_runs,
        load,
        running_action,
        list_state,
    } = input;

    sync_virtual_list_item_count(&list_state, workflow_runs.len());

    div()
        .id("actions-panel")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(render_selected_pull_request_workflow_actions(
            pr,
            workflow_runs,
            load,
            running_action,
            cx,
        ))
        .when(load.is_loading() && workflow_runs.is_empty(), |element| {
            element.child(render_loading_panel_skeleton(
                "pull-request-workflow-runs-loading-skeleton",
                8,
                56.0,
            ))
        })
        .when(load.is_loaded() && workflow_runs.is_empty(), |element| {
            element.child(
                render_empty_state(
                    Octicon::Play,
                    "No workflow runs found",
                    "Runs for this pull request's latest commit will appear here.",
                )
                .debug_selector(|| "pull-request-workflow-runs-empty-state".to_string()),
            )
        })
        .when(!workflow_runs.is_empty(), |element| {
            element.child(
                list(
                    list_state,
                    cx.processor(|view, index: usize, _window, _cx| {
                        view.selected.detail.workflow_runs().get(index).map_or_else(
                            || div().into_any_element(),
                            |run| render_workflow_run_row(run).into_any_element(),
                        )
                    }),
                )
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0(),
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
        && rerun_target.is_some_and(WorkflowRun::failed)
        && running_action.is_none();
    let can_dispatch = pr.is_some_and(|pr| !pr.is_cross_repository)
        && !is_loading
        && error.is_none()
        && dispatch_target.is_some()
        && running_action.is_none();

    div()
        .w_full()
        .min_w_0()
        .px_5()
        .py_3()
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
                                .icon(Octicon::Play)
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
