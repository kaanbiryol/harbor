mod header;
mod merge_confirm_dialog;
mod panel;
mod pending_review;
mod review_action_comment_dialog;
mod stacks;

pub(crate) use header::HeaderCopyFeedback;
#[cfg(test)]
pub(crate) use header::HeaderCopyTarget;
pub(in crate::pull_request_detail) use header::header_chip;

use gpui::{
    Context, Entity, IntoElement, Pixels, Render, StyleRefinement, Window, div, prelude::*, px,
};

use super::PullRequestDetailView;
use crate::{
    actions::PanelTab,
    gpui_component::resizable::{h_resizable, resizable_panel},
    visual::layout,
    widgets::region::WorkspaceRegion,
};

pub(crate) struct DetailRegions {
    pub(super) changed_files: Entity<WorkspaceRegion<PullRequestDetailView>>,
    pub(super) panel: Entity<WorkspaceRegion<PullRequestDetailView>>,
}

impl DetailRegions {
    pub(super) fn new(cx: &mut Context<PullRequestDetailView>) -> Self {
        let detail = cx.entity();
        Self {
            changed_files: cx.new(|cx| {
                WorkspaceRegion::new(
                    &detail,
                    |view, cx| view.render_changed_files_sidebar(cx).into_any_element(),
                    cx,
                )
            }),
            panel: cx.new(|cx| {
                WorkspaceRegion::new(
                    &detail,
                    |view, cx| {
                        let pull_request = view.selected_pull_request().cloned();
                        view.render_panel(pull_request.as_ref(), cx)
                            .into_any_element()
                    },
                    cx,
                )
            }),
        }
    }
}

impl Render for PullRequestDetailView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let regions = self.regions.get_or_insert_with(|| DetailRegions::new(cx));
        let changed_files_region = regions.changed_files.clone();
        let panel_region = regions.panel.clone();

        let panel_style = StyleRefinement::default().flex_1().min_h_0().min_w_0();
        if self.active_tab == PanelTab::Overview {
            self.prepare_pull_request_overview(cx);
        }
        let mut pull_request_workspace = div().flex_1().flex().flex_col().min_h_0().min_w_0();

        let selected_pr = self.selected_pull_request();
        if let Some(pr) = selected_pr {
            pull_request_workspace =
                pull_request_workspace.child(self.render_pull_request_details_header(pr, cx));
        }

        let panel_workspace = if self.active_tab == PanelTab::Diff && selected_pr.is_some() {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(
                    h_resizable("changed-files-diff-resizable")
                        .child(
                            resizable_panel()
                                .size(px(layout::PULL_REQUEST_DETAILS_WIDTH))
                                .size_range(px(layout::PULL_REQUEST_DETAILS_MIN_WIDTH)..Pixels::MAX)
                                .flex_none()
                                .child(
                                    changed_files_region
                                        .cached(StyleRefinement::default().size_full()),
                                ),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(layout::PULL_REQUEST_DIFF_MIN_WIDTH)..Pixels::MAX)
                                .child(panel_region.cached(panel_style)),
                        ),
                )
                .into_any_element()
        } else {
            panel_region.cached(panel_style).into_any_element()
        };
        pull_request_workspace = pull_request_workspace.child(panel_workspace);

        div()
            .flex()
            .flex_1()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(pull_request_workspace)
    }
}
