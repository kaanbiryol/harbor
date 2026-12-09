use crate::workspace::Overlay;
use gpui::{Context, Window};
use harbor_domain::RepoId;

use crate::actions::*;
use crate::workspace::{AppView, inbox::PullRequestSearchScope};

impl AppView {
    pub(in crate::workspace) fn cycle_panel_tab(
        &mut self,
        _: &CyclePanelTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(self.active_tab.next(), cx);
    }

    pub(in crate::workspace) fn select_overview_panel(
        &mut self,
        _: &SelectOverviewPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Overview, cx);
    }

    pub(in crate::workspace) fn select_diff_panel(
        &mut self,
        _: &SelectDiffPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Diff, cx);
    }

    pub(in crate::workspace) fn select_checks_panel(
        &mut self,
        _: &SelectChecksPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Checks, cx);
    }

    pub(in crate::workspace) fn select_commits_panel(
        &mut self,
        _: &SelectCommitsPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Commits, cx);
    }

    pub(in crate::workspace) fn select_actions_panel(
        &mut self,
        _: &SelectActionsPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Actions, cx);
    }

    pub(in crate::workspace) fn select_logs_panel(
        &mut self,
        _: &SelectLogsPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Logs, cx);
    }

    pub(in crate::workspace) fn toggle_pull_request_inbox(
        &mut self,
        _: &TogglePullRequestInbox,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pull_request_inbox.toggle_visible();
        self.close_transient_ui();
        cx.notify();
    }

    pub(in crate::workspace) fn toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inbox_ui.sidebar_visible = !self.inbox_ui.sidebar_visible;
        cx.notify();
    }

    pub(crate) fn select_panel_tab(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        if self.active_tab == tab {
            return;
        }

        self.active_tab = tab;
        self.status = format!("Switched to {} panel", tab.label());
        self.load_active_panel_data_if_needed(cx);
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

        let is_open = self.toggle_overlay(Overlay::RepositorySwitcher);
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

        self.close_transient_ui();
        self.inbox_ui.search_open = true;
        self.clear_pull_request_search();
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

        let transient_ui_open = self.active_overlay.is_some()
            || self.inbox_ui.search_open
            || self.review_action_comment.target.is_some();
        // Escape inside a text field (a comment draft, a search box) belongs to that field.
        let workspace_has_focus = self.focus_handle.is_focused(window);
        if !transient_ui_open
            && workspace_has_focus
            && !self.pull_request_inbox.is_visible()
            && self.selected_pull_request().is_some()
        {
            self.pull_request_inbox.set_visible(true);
            self.scroll_selected_pull_request_into_view(gpui::ScrollStrategy::Center);
            cx.notify();
            return;
        }

        self.settings.open = false;
        self.close_transient_ui();
        self.set_status("Closed transient UI".to_string(), cx);
    }

    pub(crate) fn select_repository_from_switcher(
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

    pub(in crate::workspace) fn filter_current_list(
        &mut self,
        _: &FilterCurrentList,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_open = self.toggle_overlay(Overlay::FileFilters);
        self.set_status(
            if is_open {
                "Opened changed-file filters".to_string()
            } else {
                "Closed changed-file filters".to_string()
            },
            cx,
        );
    }
}
