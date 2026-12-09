use crate::workspace::Overlay;
use gpui::{Context, ListOffset, ScrollStrategy, Window};

use crate::{
    actions::PanelTab,
    workspace::{AppView, state::AccountState},
};

impl AppView {
    pub(super) fn reset_diff_selection(&mut self) {
        self.selection_state.reset_diff_selection();
    }

    pub(super) fn select_diff_file_index(&mut self, file_index: usize) {
        self.selection_state.select_file_index(file_index);
    }

    pub(super) fn clear_detail_loaded_state(&mut self) {
        self.selected.detail.reset_for_selection();
        self.close_overlay(Overlay::Stack);
        self.review_state.reset_reviews_load();
    }

    pub(super) fn clear_detail_errors(&mut self) {
        self.selected.detail.clear_errors();
        self.review_state.clear_reviews_error();
    }

    pub(super) fn clear_review_data_state(&mut self) {
        self.review_state.clear_review_data();
        self.overview_state.clear_content();
    }

    /// Clears everything scoped to the selected pull request. Fresh loads and cache
    /// restores both go through here so neither inherits the previous selection's state.
    pub(super) fn reset_selection_scoped_state(&mut self) {
        self.tasks.cancel_selected_pull_request_tasks();
        self.sync_runtime.clear_selected_pull_request();
        self.selected.reset();
        self.close_overlay(Overlay::Stack);
        self.review_state.reset_for_selection();
        self.action_runtime.clear_errors();
        self.review_action_comment.target = None;
        self.workflow_log_panel.close();
    }

    pub(crate) fn clear_selected_pull_request_detail_state(&mut self) {
        self.reset_selection_scoped_state();
        self.clear_review_data_state();
        self.reset_diff_selection();
        self.reset_detail_scrolls();
    }

    pub(super) fn clear_overview_comment_input(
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
        self.reset_panel_list_scrolls();
    }

    pub(super) fn reset_panel_list_scrolls(&mut self) {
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

    pub(super) fn clear_authenticated_github_content(&mut self, cx: &mut Context<Self>) {
        self.auth_generation = self.auth_generation.wrapping_add(1);
        self.account = AccountState::default();
        self.notification_inbox
            .update(cx, |inbox, cx| inbox.reset(cx));
        self.tasks.cancel_account_tasks();
        self.diff_display = Default::default();
        self.sync_runtime.clear();
        self.action_runtime = Default::default();
        self.pull_request_editor.metadata_options = Default::default();
        self.clear_pull_request_search();
        self.repository_state.clear();
        self.repository_actions_state.clear();
        self.pull_request_inbox.reset_load();
        self.pull_request_inbox.clear_rows();
        self.reset_pull_request_filters();
        self.selection_state.clear_pull_request();
        self.clear_selected_pull_request_detail_state();
        self.overview_state.clear_cached_content();
        self.clear_diff_list_items();
        self.active_tab = PanelTab::Overview;
        self.inbox_ui.switcher_selection = 0;
        self.inbox_ui
            .list_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
    }
}
