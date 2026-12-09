use gpui::{Context, Window};

use crate::{
    actions::*,
    pull_request_detail::{DetailOverlay, PullRequestDetailView},
};

impl PullRequestDetailView {
    pub(crate) fn cycle_panel_tab(
        &mut self,
        _: &CyclePanelTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(self.active_tab.next(), cx);
    }

    pub(crate) fn select_overview_panel(
        &mut self,
        _: &SelectOverviewPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Overview, cx);
    }

    pub(crate) fn select_diff_panel(
        &mut self,
        _: &SelectDiffPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Diff, cx);
    }

    pub(crate) fn select_checks_panel(
        &mut self,
        _: &SelectChecksPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Checks, cx);
    }

    pub(crate) fn select_commits_panel(
        &mut self,
        _: &SelectCommitsPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Commits, cx);
    }

    pub(crate) fn select_actions_panel(
        &mut self,
        _: &SelectActionsPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Actions, cx);
    }

    pub(crate) fn select_logs_panel(
        &mut self,
        _: &SelectLogsPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_tab(PanelTab::Logs, cx);
    }

    pub(crate) fn select_panel_tab(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        if self.active_tab == tab {
            return;
        }

        self.active_tab = tab;
        self.load_active_panel_data_if_needed(cx);
        self.set_status(format!("Switched to {} panel", tab.label()), cx);
    }

    pub(crate) fn filter_current_list(
        &mut self,
        _: &FilterCurrentList,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_open = self.toggle_overlay(DetailOverlay::FileFilters, cx);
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
