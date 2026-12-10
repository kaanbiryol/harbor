//! Every way the detail view drops state, from the narrowest to the widest:
//!
//! 1. `clear_detail_loaded_state` marks every section as not loaded, so it loads again.
//! 2. `reset_for_inbox_reload` also drops reviews, changed-file state and overview content,
//!    but keeps the reader's place: active commit, diff position, scrolls and the log panel.
//! 3. `reset_selection_scoped_state` drops everything scoped to the selected pull request.
//! 4. `clear_selected_pull_request_detail_state` also drops overview content and scrolls.
//! 5. `clear` also drops the pull request itself.
//! 6. `clear_account_content` also drops everything loaded for the signed-in account.

use gpui::{Context, ListOffset, ScrollStrategy, Window};

use super::{DetailOverlay, PullRequestDetailEvent, PullRequestDetailView, view::DetailAccount};
use crate::actions::PanelTab;

impl PullRequestDetailView {
    pub(crate) fn clear_detail_loaded_state(&mut self) {
        self.selected.detail.reset_for_selection();
        self.close_overlay(DetailOverlay::Stack);
        self.selected.reviews.reset_reviews_load();
    }

    /// Drops loaded detail and errors while the inbox reloads from scratch.
    pub(crate) fn reset_for_inbox_reload(&mut self, cx: &mut Context<Self>) {
        // The cancelled loads would otherwise stay marked in flight and stop their syncs.
        cx.emit(PullRequestDetailEvent::SelectionReset);
        self.tasks.cancel_selected_pull_request_tasks();
        self.clear_detail_loaded_state();
        self.selected.reviews = Default::default();
        self.selected.changed_files.reset();
        self.overview_state.clear_content();
        self.review_state.reset_for_selection();
        self.sync_diff_list_items(cx);
    }

    /// Clears everything scoped to the selected pull request. Fresh loads and cache
    /// restores both go through here so neither inherits the previous selection's state.
    pub(super) fn reset_selection_scoped_state(&mut self, cx: &mut Context<Self>) {
        cx.emit(PullRequestDetailEvent::SelectionReset);
        self.tasks.cancel_selected_pull_request_tasks();
        self.selected.reset();
        self.close_overlay(DetailOverlay::Stack);
        self.review_state.reset_for_selection();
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

    /// A new head of the open pull request drops what was loaded for the old head. An open
    /// description edit of that pull request stays: the description does not belong to a head.
    pub(crate) fn clear_for_new_head(&mut self, cx: &mut Context<Self>) {
        let description_edit = self.selected.description_edit.take();
        self.clear_selected_pull_request_detail_state(cx);
        self.selected.description_edit = description_edit.filter(|edit| {
            self.selected_pull_request()
                .is_some_and(|pull_request| pull_request.reference() == edit.pull_request)
        });
    }

    /// Drops the open pull request and everything loaded for it.
    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_pull_request(None);
        self.clear_selected_pull_request_detail_state(cx);
        self.sync_diff_list_items(cx);
        cx.notify();
    }

    /// Forgets everything loaded for the signed-in account.
    pub(crate) fn clear_account_content(&mut self, cx: &mut Context<Self>) {
        self.tasks.cancel_all();
        self.account = DetailAccount::default();
        self.diff_display = Default::default();
        self.action_runtime = Default::default();
        self.review_state.reset_for_account();
        self.pull_request_editor.metadata_options = Default::default();
        self.repository_actions_state.clear();
        self.set_pull_request(None);
        self.clear_selected_pull_request_detail_state(cx);
        self.overview_state.clear_cached_content();
        self.clear_diff_list_items();
        self.active_tab = PanelTab::Overview;
        cx.notify();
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
