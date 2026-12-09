use gpui::Context;

use crate::{
    pull_request_detail::{PullRequestDetailEvent, PullRequestDetailView},
    workspace::AppView,
};

/// Popovers and menus that replace one another: opening one closes the rest, including
/// the detail view's own [`DetailOverlay`](crate::pull_request_detail::DetailOverlay)s.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Overlay {
    RepositorySwitcher,
    InboxFilters,
    CommandPalette,
}

impl AppView {
    pub(crate) fn is_overlay_open(&self, overlay: Overlay) -> bool {
        self.active_overlay == Some(overlay)
    }

    /// Opens `overlay` after closing every other transient surface.
    pub(crate) fn open_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        self.close_transient_ui(cx);
        self.active_overlay = Some(overlay);
    }

    pub(crate) fn close_overlay(&mut self, overlay: Overlay) {
        if self.is_overlay_open(overlay) {
            self.active_overlay = None;
        }
    }

    pub(crate) fn set_overlay_open(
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
    pub(crate) fn toggle_overlay(&mut self, overlay: Overlay, cx: &mut Context<Self>) -> bool {
        let open = !self.is_overlay_open(overlay);
        self.set_overlay_open(overlay, open, cx);
        open
    }

    /// Closes popovers, pull request search and the review action dialog.
    pub(crate) fn close_transient_ui(&mut self, cx: &mut Context<Self>) {
        self.close_workspace_transient_ui();
        self.detail
            .update(cx, |detail, cx| detail.close_transient_ui(cx));
    }

    /// Closes what the workspace itself shows, for when the detail view opened a popover.
    pub(super) fn close_workspace_transient_ui(&mut self) {
        self.active_overlay = None;
        self.inbox_ui.search_open = false;
    }
}

impl PullRequestDetailView {
    pub(crate) fn has_transient_ui(&self) -> bool {
        self.overlay.is_some() || self.review_action_comment.target.is_some()
    }

    pub(crate) fn close_transient_ui(&mut self, cx: &mut Context<Self>) {
        if self.has_transient_ui() {
            self.overlay = None;
            self.review_action_comment.target = None;
            cx.notify();
        }
    }

    /// Tells the workspace to close its popovers, since only one may be open at a time.
    pub(crate) fn close_workspace_transient_ui(&mut self, cx: &mut Context<Self>) {
        cx.emit(PullRequestDetailEvent::TransientUiOpened);
    }
}
