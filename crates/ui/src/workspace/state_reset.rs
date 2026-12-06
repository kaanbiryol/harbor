use std::sync::Arc;

use gpui::{Context, ListOffset, ScrollStrategy, Window};

use crate::{actions::PanelTab, workspace::AppView};

impl AppView {
    pub(super) fn reset_diff_selection(&mut self) {
        self.selection_state.reset_diff_selection();
    }

    pub(super) fn select_diff_file_index(&mut self, file_index: usize) {
        self.selection_state.select_file_index(file_index);
    }

    pub(super) fn clear_detail_loaded_state(&mut self) {
        self.selected.detail.reset_for_selection();
        self.review_state.reset_reviews_load();
    }

    pub(super) fn clear_detail_errors(&mut self) {
        self.selected.detail.clear_errors();
        self.review_state.clear_reviews_error();
    }

    pub(super) fn clear_action_errors(&mut self) {
        self.action_runtime.clear_errors();
    }

    pub(super) fn clear_review_submission_errors(&mut self) {
        self.review_state.clear_submission_errors();
    }

    pub(super) fn clear_review_data_state(&mut self) {
        self.review_state.clear_review_data();
        self.overview_state.clear_content();
    }

    pub(crate) fn clear_selected_pull_request_detail_state(&mut self) {
        self.sync_runtime.clear_selected_pull_request();
        self.selected.reset();
        self.clear_review_data_state();
        self.review_state.reset_reviews_load();
        self.review_state.clear_reviews_error();
        self.clear_review_submission_errors();
        self.review_action_comment.target = None;
        self.workflow_log_panel.close();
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

    pub(super) fn clear_authenticated_github_content(&mut self) {
        self.auth_generation = self.auth_generation.wrapping_add(1);
        self.cache_account = None;
        self.tasks.cancel_repository_task();
        self.pull_request_inbox.clear_cache();
        self.detail_cache.clear();
        self.changed_file_cache.clear();
        self.diff_display = Default::default();
        self.sync_runtime.clear();
        self.action_runtime = Default::default();
        self.pull_request_editor.metadata_options = Default::default();
        self.notification_state = Default::default();
        self.tasks.cancel_pull_request_list_task();
        self.clear_pull_request_search();
        self.tasks.cancel_selected_pull_request_tasks();
        self.tasks.cancel_repository_actions_tasks();
        self.repository_state.clear_visible_repositories();
        self.repository_actions_state.clear();
        self.repository_state.finish_loading();
        self.pull_request_inbox.reset_load();
        self.pull_request_inbox.clear_page_info();
        self.pull_requests.clear();
        self.reset_pull_request_filters();
        self.selection_state.reset_pull_request_index();
        self.clear_selected_pull_request_detail_state();
        self.overview_state.clear_cached_content();
        self.review_state.set_current_user_login(None);
        self.diff_list_items = Arc::from([]);
        self.active_tab = PanelTab::Overview;
        self.inbox_ui.switcher_selection = 0;
        self.inbox_ui
            .list_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
    }
}
