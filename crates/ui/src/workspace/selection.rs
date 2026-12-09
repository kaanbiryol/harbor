use std::sync::Arc;

use gpui::{App, Context, ScrollStrategy};
use harbor_domain::PullRequest;

use crate::{pull_request_detail::PullRequestDetailSnapshot, workspace::AppView};

/// How the detail view takes a new selection.
pub(in crate::workspace) enum SelectionChange {
    /// Point at the pull request and keep what is loaded, as a refreshed inbox row does.
    Keep(Option<PullRequest>),
    /// Show the pull request from the detail cache, or load it.
    Show(PullRequest),
    /// Show what an inbox snapshot remembered for its selection.
    Restore {
        pull_request: Option<PullRequest>,
        detail: Option<Arc<PullRequestDetailSnapshot>>,
    },
    /// Drop the selection and everything loaded for it.
    Clear,
    /// Drop the selection and everything loaded for the signed-in account.
    ClearAccount,
}

impl AppView {
    /// The one place the selection changes, so the workspace's record of it, the detail
    /// view's pull request and the selection's sync history never disagree.
    pub(in crate::workspace) fn change_selection(
        &mut self,
        change: SelectionChange,
        cx: &mut Context<Self>,
    ) {
        let pull_request = match &change {
            SelectionChange::Keep(pull_request) | SelectionChange::Restore { pull_request, .. } => {
                pull_request.as_ref()
            }
            SelectionChange::Show(pull_request) => Some(pull_request),
            SelectionChange::Clear | SelectionChange::ClearAccount => None,
        };
        self.selected_pull_request = pull_request.map(PullRequest::reference);
        self.sync_detail_context(cx);
        if !matches!(change, SelectionChange::Keep(_)) {
            self.sync_runtime.clear_selected_pull_request();
        }
        self.update_detail(cx, |detail, cx| match change {
            SelectionChange::Keep(pull_request) => detail.set_pull_request(pull_request),
            SelectionChange::Show(pull_request) => detail.show_pull_request(pull_request, cx),
            SelectionChange::Restore {
                pull_request,
                detail: snapshot,
            } => detail.restore_inbox_detail(pull_request, snapshot, cx),
            SelectionChange::Clear => detail.clear(cx),
            SelectionChange::ClearAccount => detail.clear_account_content(cx),
        });
    }

    pub(crate) fn selected_pull_request<'a>(&self, cx: &'a App) -> Option<&'a PullRequest> {
        self.detail.read(cx).selected_pull_request()
    }

    pub(in crate::workspace) fn has_selected_pull_request(&self) -> bool {
        self.selected_pull_request.is_some()
    }

    pub(in crate::workspace) fn is_selected_pull_request(
        &self,
        pull_request: &PullRequest,
    ) -> bool {
        self.selected_pull_request.as_ref().is_some_and(|selected| {
            selected.repo == pull_request.repo && selected.number == pull_request.number
        })
    }

    #[cfg(test)]
    pub(in crate::workspace) fn selected_pull_request_number(&self) -> Option<u64> {
        self.selected_pull_request
            .as_ref()
            .map(|selected| selected.number)
    }

    /// The inbox row of the selected pull request, if it is one of the loaded rows.
    pub(in crate::workspace) fn selected_pull_request_index(&self) -> Option<usize> {
        let selected = self.selected_pull_request.as_ref()?;
        self.pull_request_inbox
            .row_index(&selected.repo, selected.number)
    }

    /// Selects an inbox row without loading its details.
    pub(crate) fn select_pull_request_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let pull_request = self.pull_request_inbox.pull_requests.get(index).cloned();
        self.change_selection(SelectionChange::Keep(pull_request), cx);
    }

    /// Caches the open pull request's detail, and the inbox with it, before the selection
    /// moves away.
    pub(in crate::workspace) fn cache_selected_pull_request_detail(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if let Some(snapshot) = self.detail.update(cx, |detail, _| {
            detail.store_current_pull_request_detail_snapshot()
        }) {
            self.cache_current_pull_request_inbox_snapshot_with_detail(Some(snapshot), cx);
        }
    }

    /// Clears what the detail view loaded for the selection but keeps the selection.
    pub(crate) fn clear_selected_pull_request_detail_state(&mut self, cx: &mut Context<Self>) {
        self.sync_runtime.clear_selected_pull_request();
        self.update_detail(cx, |detail, cx| {
            detail.clear_selected_pull_request_detail_state(cx)
        });
    }

    pub(in crate::workspace) fn load_selected_pull_request(&mut self, cx: &mut Context<Self>) {
        self.update_detail(cx, |detail, cx| detail.load_selected_pull_request(cx));
    }

    /// Whether an opened pull request fills the window instead of the list.
    pub(in crate::workspace) fn is_pull_request_open(&self) -> bool {
        !self.pull_request_inbox.is_visible() && self.has_selected_pull_request()
    }

    /// Selects the pull request and swaps the list for its full-window detail view.
    pub(in crate::workspace) fn open_pull_request(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(pull_request) = self.pull_request_inbox.pull_requests.get(index).cloned() {
            self.open_pull_request_value(pull_request, cx);
        }
    }

    /// Opens a pull request whether or not it is one of the inbox rows.
    pub(in crate::workspace) fn open_pull_request_value(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selected_pull_request(&pull_request) {
            self.select_pull_request_value(pull_request, cx);
        } else {
            self.update_detail(cx, |detail, cx| detail.load_if_needed(cx));
        }
        if self.has_selected_pull_request() {
            self.pull_request_inbox.set_visible(false);
            cx.notify();
        }
    }

    pub(crate) fn select_pull_request(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(pull_request) = self.pull_request_inbox.pull_requests.get(index).cloned() else {
            self.set_status("No pull requests to select".to_string(), cx);
            return;
        };
        self.select_pull_request_value(pull_request, cx);
    }

    /// Selects a pull request whether or not it is one of the inbox rows.
    pub(in crate::workspace) fn select_pull_request_value(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        self.cache_selected_pull_request_detail(cx);
        self.change_selection(SelectionChange::Show(pull_request), cx);
        if let Some(page) = self
            .selected_pull_request_index()
            .and_then(|index| self.pull_request_inbox.pagination.page_containing(index))
        {
            self.pull_request_inbox.pagination.select_page(page);
        }
        self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);
        cx.notify();
    }

    /// Opens a member of the open pull request's stack, keeping the stack popover as it was.
    pub(in crate::workspace) fn select_stack_pull_request(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        let pull_request = match self
            .pull_request_inbox
            .row_mut(&pull_request.repo, pull_request.number)
        {
            Some(row) => {
                row.stack = pull_request.stack;
                row.clone()
            }
            None => pull_request,
        };
        let stack_view = self.detail.read(cx).stack_view();
        self.select_pull_request_value(pull_request, cx);
        self.detail.update(cx, |detail, cx| {
            detail.restore_stack_view(stack_view, cx);
        });
    }
}
