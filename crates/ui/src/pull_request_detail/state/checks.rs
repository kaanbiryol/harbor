use std::collections::HashSet;

use crate::pull_request_detail::panels::CheckRunFilter;

pub(crate) struct ChecksUiState {
    pub(crate) expanded_groups: HashSet<String>,
    pub(crate) filter: CheckRunFilter,
}

impl Default for ChecksUiState {
    fn default() -> Self {
        Self {
            expanded_groups: HashSet::new(),
            filter: CheckRunFilter::All,
        }
    }
}

impl ChecksUiState {
    /// Selecting the active filter again, or `All`, clears filtering. Returns the filter now
    /// applied.
    pub(crate) fn toggle_filter(&mut self, filter: CheckRunFilter) -> CheckRunFilter {
        self.filter = if filter == CheckRunFilter::All || self.filter == filter {
            CheckRunFilter::All
        } else {
            filter
        };
        self.filter
    }

    /// Returns whether the group is expanded after toggling.
    pub(crate) fn toggle_group(&mut self, group_name: &str) -> bool {
        if self.expanded_groups.remove(group_name) {
            false
        } else {
            self.expanded_groups.insert(group_name.to_string());
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_the_active_filter_again_clears_it() {
        let mut state = ChecksUiState::default();
        assert_eq!(
            state.toggle_filter(CheckRunFilter::Failed),
            CheckRunFilter::Failed
        );
        assert_eq!(
            state.toggle_filter(CheckRunFilter::Failed),
            CheckRunFilter::All
        );
    }

    #[test]
    fn groups_toggle_open_and_closed() {
        let mut state = ChecksUiState::default();
        assert!(state.toggle_group("build"));
        assert!(!state.toggle_group("build"));
        assert!(state.expanded_groups.is_empty());
    }
}
