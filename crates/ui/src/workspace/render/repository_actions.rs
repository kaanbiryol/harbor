mod runs;
mod sidebar;

use gpui::{Entity, IntoElement, StyleRefinement, div, prelude::*, px};

use crate::{
    icons::Octicon,
    visual::color,
    widgets::{region::WorkspaceRegion, render_empty_state},
    workspace::AppView,
};

pub(super) use runs::render_repository_workflow_runs;
pub(super) use sidebar::render_workflow_sidebar;

impl AppView {
    pub(super) fn render_repository_actions(
        &self,
        workflows: Entity<WorkspaceRegion<AppView>>,
        workflow_runs: Entity<WorkspaceRegion<AppView>>,
    ) -> impl IntoElement {
        let panel = div()
            .debug_selector(|| "repository-actions".to_string())
            .size_full()
            .flex()
            .min_h_0()
            .min_w_0()
            .gap_2()
            .p_3()
            .text_sm()
            .bg(color::panel_background())
            .overflow_hidden();

        if self.repository_actions.repository().is_none() {
            return panel.child(render_empty_state(
                Octicon::Play,
                "No repository selected",
                "Choose a repository to see its GitHub Actions workflows and runs.",
            ));
        }

        panel
            .child(workflows.cached(StyleRefinement::default().w(px(280.)).flex_none().h_full()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(workflow_runs.cached(StyleRefinement::default().size_full())),
            )
    }
}
