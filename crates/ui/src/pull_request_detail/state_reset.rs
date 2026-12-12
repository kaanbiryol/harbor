//! Every way the detail view drops state:
//!
//! 1. `reset_for_inbox_reload` drops loaded detail, reviews, changed-file state and overview
//!    content while the inbox reloads, but keeps the reader's place: active commit, diff
//!    position, scrolls and the log panel.
//! 2. `reset_selection_scoped_state` drops everything scoped to the selected pull request
//!    except overview content and scrolls, which a cache restore reuses.
//! 3. `clear_selected_pull_request_detail_state` also drops overview content and scrolls.
//! 4. `clear` also drops the pull request itself.
//! 5. `clear_account_content` also drops everything loaded for the signed-in account.
//!
//! Drafts that name what they edit survive rungs 1-4: the description edit (its pull request),
//! a thread reply or comment edit (its thread or comment) and the review dialog (its pull
//! request and head). They show only next to what they name. Description, reply and comment
//! edit results match by that name rather than by `is_still_selected`, and the review dialog
//! checks its pull request when submitted. Only `clear_account_content` drops them, though
//! choosing another file or commit closes the review composer, replies and edits included.

use gpui::{Context, ListOffset, ScrollStrategy, Window};

use super::{DetailOverlay, PullRequestDetailEvent, PullRequestDetailView, view::DetailAccount};
use crate::actions::PanelTab;

impl PullRequestDetailView {
    /// Drops loaded detail and errors while another inbox loads from scratch.
    pub(crate) fn reset_for_inbox_reload(&mut self, cx: &mut Context<Self>) {
        // The cancelled loads would otherwise stay marked in flight and stop their syncs.
        cx.emit(PullRequestDetailEvent::SelectionReset);
        self.tasks.cancel_selected_pull_request_tasks();
        self.selected.detail.reset_for_selection();
        self.close_overlay(DetailOverlay::Stack);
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
        self.workflow_log_panel.close();
    }

    /// The selection reset, plus the overview content and scroll positions that a cache
    /// restore keeps.
    pub(crate) fn clear_selected_pull_request_detail_state(&mut self, cx: &mut Context<Self>) {
        self.reset_selection_scoped_state(cx);
        self.overview_state.clear_content();
        self.reset_detail_scrolls();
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
        self.pull_request_editor.description_edit = None;
        self.dismiss_review_action_comment_dialog(cx);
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
        self.overview_comment_owner.clear();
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
