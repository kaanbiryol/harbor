use crate::gpui_component::{tab::TabBar, tooltip::Tooltip};
use gpui::{Context, IntoElement, div, prelude::*};
use harbor_domain::PullRequest;

use crate::{
    actions::{KEY_CONTEXT, PanelTab},
    pull_request_detail::{
        PullRequestDetailView,
        panels::{
            ActionsPanelRenderInput, CheckPanelRenderInput, CommitsPanelRenderInput,
            DiffPanelRenderInput, ReviewRowFrameState, render_actions_panel, render_checks_panel,
            render_commits_panel, render_diff_panel,
        },
    },
    visual::{Tone, color},
    widgets::{navigation_tab, render_tab_count},
};

use crate::widgets::render_check_indicator;

impl PullRequestDetailView {
    pub(super) fn render_panel_tabs(
        &self,
        show_counts: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().clone();
        let unresolved_threads = self
            .selected_pull_request()
            .map(|pull_request| pull_request.unresolved_threads)
            .unwrap_or_default();
        let check_indicator = self
            .selected_pull_request()
            .and_then(|pull_request| pull_request.checks_summary.outcome());
        let commit_count = self
            .selected
            .detail
            .commits_load
            .is_loaded()
            .then(|| self.selected.detail.commits().len());
        let file_count = self.selected.detail.files().len();
        let active_index = PanelTab::ALL
            .iter()
            .position(|tab| *tab == self.active_tab)
            .unwrap_or_default();
        // Trailing counts and icons take only their own width, so every tab keeps equal padding
        // on both sides. While the overview loads they take that space invisibly, so the tabs
        // do not shift when they appear.
        let count_slot = |selector: &'static str, count: Option<usize>, tone: Tone| {
            count.map(|count| {
                div()
                    .flex_none()
                    .when(show_counts, |slot| {
                        slot.debug_selector(move || selector.to_string())
                    })
                    .when(!show_counts, |slot| slot.opacity(0.))
                    .child(render_tab_count(count, tone))
                    .into_any_element()
            })
        };
        let tabs = PanelTab::ALL.into_iter().map(|tab| {
            let trailing = match tab {
                PanelTab::Overview => count_slot(
                    "overview-tab-unresolved-count",
                    (unresolved_threads > 0).then_some(unresolved_threads),
                    Tone::Warning,
                ),
                PanelTab::Diff => count_slot(
                    "diff-tab-file-count",
                    (file_count > 0).then_some(file_count),
                    Tone::Neutral,
                ),
                PanelTab::Commits => count_slot("commits-tab-count", commit_count, Tone::Neutral),
                PanelTab::Checks => check_indicator.map(|indicator| {
                    div()
                        .flex_none()
                        .when(!show_counts, |slot| slot.opacity(0.))
                        .child(render_check_indicator(indicator))
                        .into_any_element()
                }),
                PanelTab::Actions | PanelTab::Logs => None,
            };
            navigation_tab(tab.label(), tab == self.active_tab, trailing)
                .debug_selector(move || format!("pull-request-panel-tab-{}", tab.label()))
                .tooltip(move |window, cx| {
                    Tooltip::new(tab.label())
                        .action(tab.select_action().as_ref(), Some(KEY_CONTEXT))
                        .build(window, cx)
                })
        });

        div()
            .debug_selector(|| "pull-request-panel-tabs".to_string())
            .flex_none()
            .flex()
            .items_center()
            .px_5()
            .pt_1()
            .pb_3()
            .child(
                TabBar::new("pull-request-panel-tab-bar")
                    .segmented()
                    .selected_index(active_index)
                    .children(tabs)
                    .on_click(move |index, _, cx| {
                        let Some(tab) = PanelTab::ALL.get(*index).copied() else {
                            return;
                        };
                        view.update(cx, |view, cx| {
                            view.select_panel_tab(tab, cx);
                        });
                    }),
            )
    }

    pub(in crate::pull_request_detail) fn render_panel(
        &mut self,
        pr: Option<&PullRequest>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .debug_selector(|| "pull-request-panel".to_string())
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .bg(color::panel_background())
            .overflow_hidden()
            .child(
                div()
                    .id("panel-content-scroll")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .min_w_0()
                    .map(|element| match self.active_tab {
                        PanelTab::Diff => element,
                        PanelTab::Logs => element.p_2(),
                        // The overview pads its own columns so its sidebar can run edge to edge.
                        PanelTab::Overview => element,
                        _ => element.p_3(),
                    })
                    .text_sm()
                    .child(match self.active_tab {
                        PanelTab::Overview => self
                            .render_pull_request_overview_panel(pr, cx)
                            .into_any_element(),
                        PanelTab::Diff => {
                            let visible_file_indices = self.visible_file_indices(cx);
                            render_diff_panel(
                                DiffPanelRenderInput {
                                    preferences: &self.context.preferences,
                                    display: &self.diff_display,
                                    pull_request: pr,
                                    files: self.selected.detail.files(),
                                    visible_file_indices: &visible_file_indices,
                                    reviewed_file_paths: &self
                                        .selected
                                        .changed_files
                                        .reviewed_file_paths,
                                    review_thread_index: self
                                        .selected
                                        .reviews
                                        .review_thread_index(),
                                    active_file_index: self.active_file_index(),
                                    commit_sha: self.selected.active_commit_sha.as_deref(),
                                    load: &self.selected.detail.files_load,
                                    list_state: self.diff_list_state.clone(),
                                    list_items: self.diff_list_items.clone(),
                                    row_frame: ReviewRowFrameState::new(self, cx),
                                },
                                cx,
                            )
                            .into_any_element()
                        }
                        PanelTab::Checks => render_checks_panel(
                            CheckPanelRenderInput {
                                summary: pr.map(|pr| pr.checks_summary).unwrap_or_default(),
                                check_runs: self.selected.detail.shared_check_runs(),
                                expanded_groups: self.expanded_check_groups(),
                                active_filter: self.checks_filter(),
                                load: &self.selected.detail.checks_load,
                                list_state: self.panel_list_state.checks.clone(),
                            },
                            cx,
                        )
                        .into_any_element(),
                        PanelTab::Commits => render_commits_panel(
                            CommitsPanelRenderInput {
                                commits: self.selected.detail.shared_commits(),
                                load: &self.selected.detail.commits_load,
                                list_state: self.panel_list_state.commits.clone(),
                            },
                            cx,
                        )
                        .into_any_element(),
                        PanelTab::Actions => render_actions_panel(
                            ActionsPanelRenderInput {
                                repository: self.context.configured_repo.as_ref(),
                                pr,
                                repository_workflows: self.repository_actions_state.workflows(),
                                selected_repository_workflow_id: self
                                    .repository_actions_state
                                    .selected_workflow_id(),
                                repository_workflow_runs: self
                                    .repository_actions_state
                                    .workflow_runs(),
                                repository_workflow_run_total_count: self
                                    .repository_actions_state
                                    .workflow_run_total_count(),
                                repository_workflow_runs_has_next_page: self
                                    .repository_actions_state
                                    .next_workflow_run_page()
                                    .is_some(),
                                repository_workflows_load: &self
                                    .repository_actions_state
                                    .workflows_load,
                                repository_runs_load: &self.repository_actions_state.runs_load,
                                repository_more_runs_load: &self
                                    .repository_actions_state
                                    .more_runs_load,
                                selected_pr_workflow_runs: self.selected.detail.workflow_runs(),
                                selected_pr_workflows_load: &self.selected.detail.workflows_load,
                                running_action: self.action_runtime.workflow_action_kind(),
                                workflow_list_state: self.panel_list_state.action_workflows.clone(),
                                run_list_state: self.panel_list_state.action_runs.clone(),
                            },
                            cx,
                        )
                        .into_any_element(),
                        PanelTab::Logs => div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .children(self.ensure_workflow_log_view(cx))
                            .into_any_element(),
                    }),
            )
    }
}
