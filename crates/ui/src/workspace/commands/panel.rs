use crate::workspace::Overlay;
use gpui::{Context, Window};
use harbor_domain::RepoId;

use crate::actions::*;
use crate::workspace::{AppView, inbox::PullRequestSearchScope};

impl AppView {
    pub(in crate::workspace) fn toggle_pull_request_inbox(
        &mut self,
        _: &TogglePullRequestInbox,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_repository_actions_open() {
            self.show_repository_actions(false, cx);
            return;
        }
        self.pull_request_inbox.toggle_visible();
        self.close_transient_ui(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inbox_ui.sidebar_collapsed = !self.inbox_ui.sidebar_collapsed;
        cx.notify();
    }

    pub(in crate::workspace) fn toggle_repository_switcher(
        &mut self,
        _: &ToggleRepositorySwitcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.github_auth_gate_visible() {
            self.close_overlay(Overlay::RepositorySwitcher);
            cx.notify();
            return;
        }

        let is_open = self.toggle_overlay(Overlay::RepositorySwitcher, cx);
        if is_open {
            // The switcher lives in the list sidebar, so it needs the list on screen.
            self.pull_request_inbox.set_visible(true);
            self.repository_state
                .repository_search_input
                .update(cx, |input, cx| {
                    input.set_value("", window, cx);
                    input.focus(window, cx);
                });
            self.reset_repository_switcher_selection(cx);
        }
        self.set_status(
            if is_open {
                "Repository switcher opened".to_string()
            } else {
                "Repository switcher closed".to_string()
            },
            cx,
        );
    }

    pub(in crate::workspace) fn open_pull_request_search(
        &mut self,
        _: &OpenPullRequestSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_repository().is_none() {
            self.set_status(
                "Select a repository before searching pull requests".to_string(),
                cx,
            );
            return;
        }

        self.open_overlay(Overlay::PullRequestSearch, cx);
        self.inbox_ui.search_scope = PullRequestSearchScope::default();
        self.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_placeholder(PullRequestSearchScope::default().placeholder(), window, cx);
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.reset_pull_request_switcher_selection(cx);
        self.set_status("Pull request search opened".to_string(), cx);
    }

    pub(in crate::workspace) fn close_panel(
        &mut self,
        _: &ClosePanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.open {
            self.close_settings(&CloseSettings, window, cx);
            return;
        }

        let transient_ui_open =
            self.active_overlay.is_some() || self.detail.read(cx).has_transient_ui();
        // Escape inside a text field (a comment draft, a search box) belongs to that field.
        let workspace_has_focus = self.focus_handle.is_focused(window);
        if !transient_ui_open
            && workspace_has_focus
            && !self.pull_request_inbox.is_visible()
            && self.has_selected_pull_request()
        {
            self.pull_request_inbox.set_visible(true);
            self.scroll_selected_pull_request_into_view(gpui::ScrollStrategy::Center);
            cx.notify();
            return;
        }
        if !transient_ui_open && workspace_has_focus && self.is_repository_actions_open() {
            self.show_repository_actions(false, cx);
            return;
        }

        self.settings.open = false;
        self.close_transient_ui(cx);
        self.set_status("Closed transient UI".to_string(), cx);
    }

    pub(in crate::workspace) fn select_repository_from_switcher(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        let selected_repository = repository.full_name();
        if self.repository_state.configured_repo() == Some(&repository) {
            self.set_status(format!("Selected repository {selected_repository}"), cx);
            return;
        }

        self.load_pull_requests(repository, cx);
    }
}
