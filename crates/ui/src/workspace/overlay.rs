use crate::workspace::AppView;

/// Popovers and menus that replace one another: opening one closes the rest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Overlay {
    RepositorySwitcher,
    InboxFilters,
    FileFilters,
    Stack,
    CommandPalette,
}

impl AppView {
    pub(crate) fn is_overlay_open(&self, overlay: Overlay) -> bool {
        self.active_overlay == Some(overlay)
    }

    /// Opens `overlay` after closing every other transient surface.
    pub(crate) fn open_overlay(&mut self, overlay: Overlay) {
        self.close_transient_ui();
        self.active_overlay = Some(overlay);
    }

    pub(crate) fn close_overlay(&mut self, overlay: Overlay) {
        if self.is_overlay_open(overlay) {
            self.active_overlay = None;
        }
    }

    pub(crate) fn set_overlay_open(&mut self, overlay: Overlay, open: bool) {
        if open {
            self.open_overlay(overlay);
        } else {
            self.close_overlay(overlay);
        }
    }

    /// Returns whether `overlay` is open after toggling.
    pub(crate) fn toggle_overlay(&mut self, overlay: Overlay) -> bool {
        let open = !self.is_overlay_open(overlay);
        self.set_overlay_open(overlay, open);
        open
    }

    /// Closes popovers, pull request search and the review action dialog.
    pub(crate) fn close_transient_ui(&mut self) {
        self.active_overlay = None;
        self.inbox_ui.search_open = false;
        self.review_action_comment.target = None;
    }
}
