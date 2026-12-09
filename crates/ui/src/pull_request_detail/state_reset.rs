use gpui::{Context, ListOffset, ScrollStrategy, Window};

use super::{DetailOverlay, PullRequestDetailEvent, PullRequestDetailView};

impl PullRequestDetailView {
    pub(crate) fn clear_detail_loaded_state(&mut self) {
        self.selected.detail.reset_for_selection();
        self.close_overlay(DetailOverlay::Stack);
        self.selected.reviews.reset_reviews_load();
    }

    /// Clears everything scoped to the selected pull request. Fresh loads and cache
    /// restores both go through here so neither inherits the previous selection's state.
    pub(super) fn reset_selection_scoped_state(&mut self, cx: &mut Context<Self>) {
        cx.emit(PullRequestDetailEvent::SelectionReset);
        self.tasks.cancel_selected_pull_request_tasks();
        self.selected.reset();
        self.close_overlay(DetailOverlay::Stack);
        self.review_state.reset_for_selection();
        self.action_runtime.clear_errors();
        self.review_action_comment.target = None;
        self.workflow_log_panel.close();
    }

    /// The selection reset, plus the overview content and scroll positions that a cache
    /// restore keeps.
    pub(crate) fn clear_selected_pull_request_detail_state(&mut self, cx: &mut Context<Self>) {
        self.reset_selection_scoped_state(cx);
        self.overview_state.clear_content();
        self.reset_detail_scrolls();
    }

    pub(in crate::pull_request_detail) fn clear_overview_comment_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overview_comment_input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub(super) fn reset_detail_scrolls(&mut self) {
        self.file_list_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.reset_diff_list_scroll();
        self.overview_state
            .list_state
            .scroll_to(ListOffset::default());
        self.panel_list_state
            .checks
            .scroll_to(ListOffset::default());
        self.panel_list_state
            .action_workflows
            .scroll_to(ListOffset::default());
        self.panel_list_state
            .action_runs
            .scroll_to(ListOffset::default());
    }
}
