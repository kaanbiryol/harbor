use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
};
use gpui::{Context, IntoElement, div, list, prelude::*};
use harbor_domain::RepoId;

use crate::icons::Octicon;
use crate::labels::count_label;
use crate::visual::color;
use crate::widgets::{
    render_empty_state, render_error_panel_card, render_inline_error,
    render_loading_panel_skeleton, workflow_run::render_workflow_run_row,
};
use crate::{
    list_sync::sync_virtual_list_item_count,
    workspace::{AppView, repository_actions::RepositoryActionsUiState},
};

pub(in crate::workspace::render) fn render_repository_workflow_runs(
    state: &RepositoryActionsUiState,
    cx: &mut Context<AppView>,
) -> impl IntoElement {
    let workflow_runs = state.workflow_runs();
    let total_count = state.workflow_run_total_count();
    let has_next_page = state.next_workflow_run_page().is_some();
    let list_state = state.run_list.clone();
    sync_virtual_list_item_count(&list_state, workflow_runs.len());
    let is_loading = state.runs_load.is_loading();
    let error = state.runs_load.error();
    let is_loading_more = state.more_runs_load.is_loading();
    let load_more_error = state.more_runs_load.error();
    let repository_name = state
        .repository()
        .map(RepoId::full_name)
        .unwrap_or_default();
    let selected_workflow = state.selected_workflow();
    let title = selected_workflow
        .map(|workflow| workflow.name.clone())
        .unwrap_or_else(|| "All workflow runs".to_string());
    let subtitle = selected_workflow
        .map(|workflow| format!("{} in {repository_name}", workflow.path))
        .unwrap_or(repository_name);
    let shows_footer = has_next_page || is_loading_more || load_more_error.is_some();
    let can_load_more = has_next_page && !is_loading && !is_loading_more && error.is_none();

    div()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .min_w_0()
        .child(
            div()
                .px_5()
                .py_3()
                .border_b_1()
                .border_color(color::border_subtle())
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
            element.child(div().px_5().py_3().child(render_error_panel_card(error)))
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
                                let Some(run) = view.repository_actions.workflow_runs().get(index)
                                else {
                                    return div().into_any_element();
                                };

                                render_workflow_run_row(run).into_any_element()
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
                                .px_5()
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
                                        element.child(render_inline_error(format!(
                                            "Load more failed: {error}"
                                        )))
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
        _ => count_label(loaded_count, "run", "runs"),
    }
}
