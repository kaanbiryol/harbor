use crate::workspace::{Overlay, SelectionChange};
use std::collections::HashMap;

use gpui::{App, Context, Entity, ScrollStrategy, Window};
use harbor_domain::{
    pull_request_filters::{
        PullRequestFilterChip, PullRequestFilterFacet, PullRequestFilterMenuRow,
        PullRequestFilterSections, filter_menu_option_row,
    },
    pull_request_signals::{PullRequestInboxGroup, pull_request_inbox_group},
    repository_switcher::next_switcher_index,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PullRequestInboxListRow {
    Group(PullRequestInboxGroup, usize),
    PullRequest(usize),
}

use crate::gpui_component::input::{InputEvent, InputState};
use crate::workspace::AppView;

impl AppView {
    pub(in crate::workspace) fn has_active_pull_request_filters(&self) -> bool {
        self.inbox_ui.filters.has_active_filter()
    }

    pub(in crate::workspace) fn pull_request_filter_count(&self) -> usize {
        self.inbox_ui.filters.active_count()
    }

    pub(in crate::workspace) fn active_pull_request_filter_chips(
        &self,
    ) -> Vec<PullRequestFilterChip> {
        self.inbox_ui.filters.active_chips()
    }

    pub(in crate::workspace) fn pull_request_filter_sections(&self) -> PullRequestFilterSections {
        let base_snapshot = self.current_pull_request_inbox_key().and_then(|mut key| {
            if key.filter_query.is_empty() {
                return None;
            }
            key.filter_query.clear();
            self.account.inbox_cache.snapshot(&key)
        });
        let (pull_requests, pagination) = base_snapshot.map_or(
            (
                self.pull_request_inbox.rows(),
                self.pull_request_inbox.pagination(),
            ),
            |snapshot| (&snapshot.pull_requests, &snapshot.pagination),
        );
        let visible = pagination.open_section_indices(self.pull_request_inbox_layout().sections);
        self.inbox_ui
            .filters
            .sections(
                pull_requests
                    .iter()
                    .enumerate()
                    .filter_map(|(index, pull_request)| {
                        visible
                            .as_ref()
                            .is_none_or(|visible| visible.contains(&index))
                            .then_some(pull_request)
                    }),
            )
    }

    /// Indices of the pull requests the list shows, in display order: grouped, and in
    /// load order within each group.
    pub(in crate::workspace) fn visible_pull_request_indices(&self) -> Vec<usize> {
        self.grouped_visible_pull_requests()
            .into_iter()
            .map(|(_, index)| index)
            .collect()
    }

    fn grouped_visible_pull_requests(&self) -> Vec<(PullRequestInboxGroup, usize)> {
        let viewer_login = self.account.login.as_deref();
        let open_sections = self.pull_request_inbox.pagination().has_open_sections();
        let mut rows: Vec<_> = self
            .pull_request_inbox
            .page_row_indices()
            .filter_map(|index| {
                self.pull_request_inbox
                    .rows()
                    .get(index)
                    .map(|pull_request| (index, pull_request))
            })
            .filter(|(_, pull_request)| self.inbox_ui.filters.matches(pull_request))
            .map(|(index, pull_request)| {
                let group = self
                    .pull_request_inbox
                    .pagination()
                    .open_group(index)
                    .map_or_else(
                        || pull_request_inbox_group(pull_request, viewer_login),
                        |section| section.group(),
                    );
                (group, index)
            })
            .collect();
        if open_sections {
            let order = self
                .pull_request_inbox_layout()
                .order
                .map(|section| section.group());
            rows.sort_by_key(|(group, _)| order.iter().position(|section| section == group));
        } else {
            rows.sort_by_key(|(group, _)| *group);
        }
        rows
    }

    pub(in crate::workspace) fn pull_request_inbox_list_rows(
        &self,
    ) -> Vec<PullRequestInboxListRow> {
        let grouped = self.grouped_visible_pull_requests();
        let mut rows = Vec::with_capacity(grouped.len() + 8);
        for (position, (group, index)) in grouped.iter().enumerate() {
            let starts_group = position == 0
                || grouped
                    .get(position - 1)
                    .is_some_and(|(previous, _)| previous != group);
            if starts_group {
                let count = grouped[position..]
                    .iter()
                    .take_while(|(next, _)| next == group)
                    .count();
                rows.push(PullRequestInboxListRow::Group(*group, count));
            }
            rows.push(PullRequestInboxListRow::PullRequest(*index));
        }
        rows
    }

    pub(in crate::workspace) fn selected_pull_request_list_position(&self) -> usize {
        let Some(selected) = self.selected_pull_request_index() else {
            return 0;
        };
        self.pull_request_inbox_list_rows()
            .iter()
            .position(|row| *row == PullRequestInboxListRow::PullRequest(selected))
            .unwrap_or(0)
    }

    pub(in crate::workspace) fn scroll_selected_pull_request_into_view(
        &self,
        strategy: ScrollStrategy,
    ) {
        self.inbox_ui
            .list_scroll
            .scroll_to_item(self.selected_pull_request_list_position(), strategy);
    }

    /// Label colors from the loaded pull requests, for the filter menu's label dots.
    pub(in crate::workspace) fn pull_request_label_colors(
        &self,
    ) -> HashMap<String, Option<String>> {
        self.pull_request_inbox
            .rows()
            .iter()
            .flat_map(|pull_request| &pull_request.labels)
            .map(|label| (label.name.clone(), label.color.clone()))
            .collect()
    }

    pub(in crate::workspace) fn on_pull_request_filter_query_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            self.reset_pull_request_filter_selection();
            cx.notify();
        }
    }

    pub(in crate::workspace) fn pull_request_filter_menu_rows(
        &self,
        cx: &App,
    ) -> Vec<PullRequestFilterMenuRow> {
        let query = self.inbox_ui.filter_query_input.read(cx).value();
        self.pull_request_filter_sections()
            .menu_rows(&query.trim().to_lowercase())
    }

    pub(in crate::workspace) fn reset_pull_request_filter_selection(&mut self) {
        self.inbox_ui.filter_selection = 0;
        self.inbox_ui
            .filter_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
    }

    pub(in crate::workspace) fn move_pull_request_filter_selection(
        &mut self,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        let rows = self.pull_request_filter_menu_rows(cx);
        let option_count = rows.iter().filter(|row| row.option().is_some()).count();
        self.inbox_ui.filter_selection =
            next_switcher_index(self.inbox_ui.filter_selection, option_count, delta);
        if let Some(row) = filter_menu_option_row(&rows, self.inbox_ui.filter_selection) {
            self.inbox_ui
                .filter_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn toggle_highlighted_pull_request_filter(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let rows = self.pull_request_filter_menu_rows(cx);
        let Some(option) = rows
            .iter()
            .filter_map(PullRequestFilterMenuRow::option)
            .nth(self.inbox_ui.filter_selection)
        else {
            return;
        };
        self.toggle_pull_request_filter(option.facet, option.value.clone(), cx);
    }

    pub(in crate::workspace) fn toggle_pull_request_filter(
        &mut self,
        facet: PullRequestFilterFacet,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.cache_current_pull_request_inbox_snapshot(cx);
        self.inbox_ui.filters.toggle(facet, value);
        self.after_pull_request_filter_change(cx);
    }

    pub(in crate::workspace) fn remove_pull_request_filter(
        &mut self,
        facet: PullRequestFilterFacet,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        self.cache_current_pull_request_inbox_snapshot(cx);
        self.inbox_ui.filters.remove(facet, value);
        self.after_pull_request_filter_change(cx);
    }

    pub(in crate::workspace) fn clear_pull_request_filters(&mut self, cx: &mut Context<Self>) {
        self.cache_current_pull_request_inbox_snapshot(cx);
        self.inbox_ui.filters.clear();
        self.after_pull_request_filter_change(cx);
    }

    pub(in crate::workspace) fn reset_pull_request_filters(&mut self) {
        self.inbox_ui.filters.clear();
        self.close_overlay(Overlay::InboxFilters);
    }

    fn after_pull_request_filter_change(&mut self, cx: &mut Context<Self>) {
        self.refresh_changed_pull_request_inbox(cx);
        self.schedule_pull_request_search(cx);
        cx.notify();
    }

    pub(super) fn refresh_changed_pull_request_inbox(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.current_pull_request_inbox_key() {
            self.pull_request_inbox.clear_rows();
            self.clear_selected_pull_request_detail_state(cx);
            self.change_selection(SelectionChange::Keep(None), cx);
            self.inbox_ui
                .list_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
            self.spawn_pull_request_inbox_refresh(key, cx);
        }
    }
}
