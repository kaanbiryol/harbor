use gpui::{Context, ScrollStrategy};
use harbor_domain::pull_request_filters::{
    PullRequestFilterChip, PullRequestFilterFacet, PullRequestFilterSections,
};

use crate::workspace::AppView;

impl AppView {
    pub(crate) fn has_active_pull_request_filters(&self) -> bool {
        self.inbox_ui.filters.has_active_filter()
    }

    pub(crate) fn pull_request_filter_count(&self) -> usize {
        self.inbox_ui.filters.active_count()
    }

    pub(crate) fn active_pull_request_filter_chips(&self) -> Vec<PullRequestFilterChip> {
        self.inbox_ui.filters.active_chips()
    }

    pub(crate) fn pull_request_filter_sections(&self) -> PullRequestFilterSections {
        let base_snapshot = self.current_pull_request_inbox_key().and_then(|mut key| {
            if key.filter_query.is_empty() {
                return None;
            }
            key.filter_query.clear();
            self.account.inbox_cache.snapshot(&key)
        });
        self.inbox_ui.filters.sections(
            base_snapshot.map_or(&self.pull_request_inbox.pull_requests, |snapshot| {
                &snapshot.pull_requests
            }),
        )
    }

    pub(crate) fn visible_pull_request_indices(&self) -> Vec<usize> {
        self.pull_request_inbox
            .pull_requests
            .iter()
            .enumerate()
            .filter(|(_, pull_request)| self.inbox_ui.filters.matches(pull_request))
            .map(|(index, _)| index)
            .collect()
    }

    pub(crate) fn selected_pull_request_list_position(&self) -> usize {
        if !self.inbox_ui.filters.has_active_filter() {
            return self.selected_pull_request_index();
        }

        self.visible_pull_request_indices()
            .iter()
            .position(|index| *index == self.selected_pull_request_index())
            .unwrap_or(0)
    }

    pub(crate) fn scroll_selected_pull_request_into_view(&self, strategy: ScrollStrategy) {
        self.inbox_ui
            .list_scroll
            .scroll_to_item(self.selected_pull_request_list_position(), strategy);
    }

    pub(crate) fn toggle_pull_request_filter(
        &mut self,
        facet: PullRequestFilterFacet,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.cache_current_pull_request_inbox_snapshot();
        self.inbox_ui.filters.toggle(facet, value);
        self.after_pull_request_filter_change(cx);
    }

    pub(crate) fn remove_pull_request_filter(
        &mut self,
        facet: PullRequestFilterFacet,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        self.cache_current_pull_request_inbox_snapshot();
        self.inbox_ui.filters.remove(facet, value);
        self.after_pull_request_filter_change(cx);
    }

    pub(crate) fn clear_pull_request_filters(&mut self, cx: &mut Context<Self>) {
        self.cache_current_pull_request_inbox_snapshot();
        self.inbox_ui.filters.clear();
        self.after_pull_request_filter_change(cx);
    }

    pub(crate) fn reset_pull_request_filters(&mut self) {
        self.inbox_ui.filters.clear();
        self.inbox_ui.filter_popover_open = false;
    }

    fn after_pull_request_filter_change(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.current_pull_request_inbox_key() {
            self.tasks.cancel_selected_pull_request_tasks();
            self.pull_request_inbox.clear_rows();
            self.clear_selected_pull_request_detail_state();
            self.selection_state.reset_pull_request_index();
            self.inbox_ui
                .list_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
            self.spawn_pull_request_inbox_refresh(
                key.repository().clone(),
                key.mode(),
                key,
                false,
                cx,
            );
        }
        if !self.current_pull_request_search_query(cx).is_empty() {
            self.schedule_pull_request_search(cx);
        }
        cx.notify();
    }
}
