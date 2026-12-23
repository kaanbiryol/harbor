use gpui::Context;

use crate::workspace::AppView;

/// Popovers and menus that replace one another: opening one closes the rest, including
/// the detail view's own [`DetailOverlay`](crate::pull_request_detail::DetailOverlay)s.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Overlay {
    RepositorySwitcher,
    InboxFilters,
    CommandPalette,
    PullRequestSearch,
    InProgress,
}

impl AppView {
    pub(in crate::workspace) fn is_overlay_open(&self, overlay: Overlay) -> bool {
        self.active_overlay == Some(overlay)
    }

    /// Opens `overlay` after closing every other transient surface.
    pub(in crate::workspace) fn open_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        self.close_transient_ui(cx);
        self.active_overlay = Some(overlay);
    }

    pub(in crate::workspace) fn close_overlay(&mut self, overlay: Overlay) {
        if self.is_overlay_open(overlay) {
            self.close_workspace_transient_ui();
        }
    }

    pub(in crate::workspace) fn set_overlay_open(
        &mut self,
        overlay: Overlay,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.open_overlay(overlay, cx);
        } else {
            self.close_overlay(overlay);
        }
    }

    /// Returns whether `overlay` is open after toggling.
    pub(in crate::workspace) fn toggle_overlay(
        &mut self,
        overlay: Overlay,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = !self.is_overlay_open(overlay);
        self.set_overlay_open(overlay, open, cx);
        open
    }

    /// Closes popovers, pull request search and the review action dialog.
    pub(in crate::workspace) fn close_transient_ui(&mut self, cx: &mut Context<Self>) {
        self.close_workspace_transient_ui();
        self.detail
            .update(cx, |detail, cx| detail.close_transient_ui(cx));
    }

    /// Closes what the workspace itself shows, for when the detail view opened a popover.
    pub(super) fn close_workspace_transient_ui(&mut self) {
        // However search closes, its results and the request in flight go with it.
        if self.active_overlay.take() == Some(Overlay::PullRequestSearch) {
            self.clear_pull_request_search();
        }
    }
}
