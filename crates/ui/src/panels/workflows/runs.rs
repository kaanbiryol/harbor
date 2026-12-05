use crate::gpui_component::{
    Disableable, Icon, Sizable, StyledExt,
    button::{Button, ButtonVariants},
};
use chrono::Duration;
use gpui::{Context, IntoElement, ListState, div, list, prelude::*, px};
use harbor_domain::{
    RepoId, Workflow, WorkflowConclusion, WorkflowRun, WorkflowStatus, workflow_outcome_label,
};

use crate::date_time::{natural_time_label, short_duration_label};
use crate::icons::Octicon;
use crate::visual::{Tone, color, tone_colors};
use crate::workspace::AppView;

use super::super::{
    ci_status_icon, render_empty_state, render_error_panel_card, render_loading_panel_skeleton,
};

pub(super) struct RepositoryWorkflowRunsRenderInput<'a> {
    pub(super) repository: &'a RepoId,
    pub(super) workflows: &'a [Workflow],
    pub(super) selected_workflow_id: Option<u64>,
    pub(super) workflow_runs: &'a [WorkflowRun],
    pub(super) total_count: Option<usize>,
    pub(super) has_next_page: bool,
    pub(super) is_loading: bool,
    pub(super) is_loading_more: bool,
    pub(super) error: Option<&'a str>,
    pub(super) load_more_error: Option<&'a str>,
    pub(super) list_state: ListState,
}

pub(super) fn render_repository_workflow_runs(
    input: RepositoryWorkflowRunsRenderInput<'_>,
    cx: &mut Context<AppView>,
) -> impl IntoElement {
    let RepositoryWorkflowRunsRenderInput {
        repository,
        workflows,
        selected_workflow_id,
        workflow_runs,
        total_count,
        has_next_page,
        is_loading,
        is_loading_more,
        error,
        load_more_error,
        list_state,
    } = input;
    let selected_workflow = selected_workflow_id
        .and_then(|workflow_id| workflows.iter().find(|workflow| workflow.id == workflow_id));
    let title = selected_workflow
        .map(|workflow| workflow.name.clone())
        .unwrap_or_else(|| "All workflow runs".to_string());
    let subtitle = selected_workflow
        .map(|workflow| format!("{} in {}", workflow.path, repository.full_name()))
        .unwrap_or_else(|| repository.full_name());
    let shows_footer = has_next_page || is_loading_more || load_more_error.is_some();
    let can_load_more = has_next_page && !is_loading && !is_loading_more && error.is_none();

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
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
                        .child(div().font_medium().truncate().child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(color::text_muted())
                                .truncate()
                                .child(subtitle),
                        ),
                )
                .when(!shows_footer, |element| {
                    element.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(workflow_run_count_label(workflow_runs.len(), total_count)),
                    )
                }),
        )
        .when(is_loading && workflow_runs.is_empty(), |element| {
            element.child(render_loading_panel_skeleton(
                "workflow-runs-loading-skeleton",
                8,
                56.0,
            ))
        })
        .when_some(error.map(str::to_string), |element, error| {
            element.child(render_error_panel_card(error))
        })
        .when(
            !is_loading && error.is_none() && workflow_runs.is_empty(),
            |element| {
                element.child(
                    render_empty_state(
                        Octicon::Clock,
                        "No workflow runs found",
                        "Runs for the selected workflow will appear here.",
                    )
                    .debug_selector(|| "workflow-runs-empty-state".to_string()),
                )
            },
        )
        .when(!workflow_runs.is_empty(), |element| {
            element.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        list(
                            list_state,
                            cx.processor(|view, index: usize, _window, _cx| {
                                let Some(run) =
                                    view.repository_actions_state.workflow_runs().get(index)
                                else {
                                    return div().into_any_element();
                                };

                                render_repository_workflow_run(run).into_any_element()
                            }),
                        )
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .min_w_0(),
                    )
                    .when(shows_footer, |element| {
                        element.child(
                            div()
                                .flex_none()
                                .border_t_1()
                                .border_color(color::border_subtle())
                                .px_3()
                                .py_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div().text_xs().text_color(color::text_muted()).child(
                                                workflow_run_count_label(
                                                    workflow_runs.len(),
                                                    total_count,
                                                ),
                                            ),
                                        )
                                        .child(
                                            Button::new("load-more-workflow-runs")
                                                .ghost()
                                                .small()
                                                .compact()
                                                .icon(Octicon::ChevronDown)
                                                .label("Load more")
                                                .tooltip("Load more workflow runs")
                                                .loading(is_loading_more)
                                                .disabled(!can_load_more)
                                                .on_click(cx.listener(|view, _, _, cx| {
                                                    view.load_more_repository_workflow_runs(cx);
                                                })),
                                        ),
                                )
                                .when_some(
                                    load_more_error.map(str::to_string),
                                    |element, error| {
                                        element.child(
                                            div()
                                                .text_xs()
                                                .text_color(color::danger())
                                                .child(format!("Load more failed: {error}")),
                                        )
                                    },
                                ),
                        )
                    }),
            )
        })
}

fn workflow_run_count_label(loaded_count: usize, total_count: Option<usize>) -> String {
    match total_count {
        Some(total_count) if total_count != loaded_count => {
            format!("{loaded_count} of {total_count} runs")
        }
        _ => format!("{loaded_count} runs"),
    }
}

fn render_repository_workflow_run(run: &WorkflowRun) -> impl IntoElement {
    let (_, tone) = workflow_conclusion_tone(run.conclusion, run.status);
    let colors = tone_colors(tone);

    div()
        .w_full()
        .min_w_0()
        .border_b_1()
        .border_color(color::border_subtle())
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .child(
            Icon::new(ci_status_icon(run.conclusion, run.status))
                .small()
                .text_color(colors.text),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(color::text_primary())
                        .child(run.name.clone()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(repository_run_metadata(run)),
                ),
        )
        .child(render_branch_label(run))
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .items_end()
                .gap_1()
                .text_xs()
                .text_color(color::text_muted())
                .child(natural_time_label(run.created_at))
                .when_some(run_duration_label(run), |this, label| this.child(label)),
        )
}

fn render_branch_label(run: &WorkflowRun) -> impl IntoElement {
    div()
        .flex_none()
        .max_w(px(220.0))
        .truncate()
        .text_xs()
        .text_color(color::text_muted())
        .child(if run.head_branch.is_empty() {
            "unknown branch".to_string()
        } else {
            run.head_branch.clone()
        })
}

fn repository_run_metadata(run: &WorkflowRun) -> String {
    let workflow = run.workflow_name.as_deref().unwrap_or("workflow");
    let number = run
        .run_number
        .map(|number| format!(" #{number}"))
        .unwrap_or_default();
    let actor = run
        .actor_login
        .as_ref()
        .map(|actor| format!(" by {actor}"))
        .unwrap_or_default();
    let attempt = run
        .run_attempt
        .filter(|attempt| *attempt > 1)
        .map(|attempt| format!(" attempt {attempt}"))
        .unwrap_or_default();

    format!("{workflow}{number}: {}{actor}{attempt}", run.event)
}

// GitHub keeps bumping `updated_at` after a run finishes (for example when its
// logs expire), so a span longer than GitHub's 35-day workflow run limit is not
// a real duration.
fn run_duration_label(run: &WorkflowRun) -> Option<String> {
    if run.status != WorkflowStatus::Completed {
        return None;
    }

    let start = run.run_started_at.unwrap_or(run.created_at);
    let duration = run.updated_at.signed_duration_since(start);
    (duration >= Duration::zero() && duration <= Duration::days(35))
        .then(|| short_duration_label(duration))
}

pub(crate) fn workflow_conclusion_tone(
    conclusion: Option<WorkflowConclusion>,
    status: WorkflowStatus,
) -> (&'static str, Tone) {
    let tone = match (status, conclusion) {
        (WorkflowStatus::Completed, Some(WorkflowConclusion::Success)) => Tone::Success,
        (WorkflowStatus::Completed, Some(WorkflowConclusion::Skipped)) => Tone::Neutral,
        (
            WorkflowStatus::Completed,
            Some(WorkflowConclusion::Cancelled | WorkflowConclusion::ActionRequired),
        ) => Tone::Warning,
        (
            WorkflowStatus::Completed,
            Some(WorkflowConclusion::TimedOut | WorkflowConclusion::Failure) | None,
        ) => Tone::Danger,
        (WorkflowStatus::InProgress, _) => Tone::Info,
        (WorkflowStatus::Queued, _) => Tone::Warning,
    };
    (workflow_outcome_label(status, conclusion), tone)
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone, Utc};
    use harbor_domain::{WorkflowConclusion, WorkflowRun, WorkflowStatus};

    use super::{repository_run_metadata, run_duration_label};

    fn run() -> WorkflowRun {
        let created_at = Utc
            .with_ymd_and_hms(2026, 7, 8, 10, 0, 0)
            .single()
            .expect("valid test time");
        WorkflowRun {
            id: 42,
            workflow_id: Some(9),
            name: "build".to_string(),
            workflow_name: Some("CI".to_string()),
            status: WorkflowStatus::Completed,
            conclusion: Some(WorkflowConclusion::Success),
            head_branch: "main".to_string(),
            head_sha: "abc123".to_string(),
            event: "push".to_string(),
            url: "https://api.github.com/repos/acme/app/actions/runs/42".to_string(),
            html_url: "https://github.com/acme/app/actions/runs/42".to_string(),
            created_at,
            updated_at: created_at + Duration::seconds(75),
            run_number: Some(12),
            run_attempt: Some(2),
            actor_login: Some("octocat".to_string()),
            run_started_at: Some(created_at + Duration::seconds(15)),
        }
    }

    #[test]
    fn formats_repository_run_metadata() {
        assert_eq!(
            repository_run_metadata(&run()),
            "CI #12: push by octocat attempt 2"
        );
    }

    #[test]
    fn formats_run_duration_from_start_time() {
        assert_eq!(run_duration_label(&run()).as_deref(), Some("1m"));
    }

    #[test]
    fn hides_duration_when_updated_long_after_completion() {
        let mut run = run();
        run.updated_at = run.created_at + Duration::days(206);
        assert_eq!(run_duration_label(&run), None);
    }

    #[test]
    fn hides_duration_for_unfinished_runs() {
        let mut run = run();
        run.status = WorkflowStatus::InProgress;
        assert_eq!(run_duration_label(&run), None);
    }
}
