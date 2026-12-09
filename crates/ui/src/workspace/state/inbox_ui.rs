use gpui::{Entity, UniformListScrollHandle};

use crate::gpui_component::input::InputState;
use crate::workspace::{PullRequestFilters, state::PullRequestSearchState};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PullRequestSearchScope {
    #[default]
    Loaded,
    GitHub,
}

impl PullRequestSearchScope {
    pub(crate) fn placeholder(self) -> &'static str {
        match self {
            Self::Loaded => "Filter loaded pull requests…",
            Self::GitHub => "Search GitHub or paste a PR link…",
        }
    }
}

/// Controls around the pull request inbox list: search, filters, the switcher and the
/// list scroll position.
pub(crate) struct InboxUiState {
    pub(crate) list_scroll: UniformListScrollHandle,
    pub(crate) search_open: bool,
    pub(crate) sidebar_visible: bool,
    pub(crate) search: PullRequestSearchState,
    pub(crate) search_scope: PullRequestSearchScope,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) search_scroll: UniformListScrollHandle,
    pub(crate) switcher_selection: usize,
    pub(crate) filter_popover_open: bool,
    pub(crate) filter_query_input: Entity<InputState>,
    pub(crate) filters: PullRequestFilters,
    pub(crate) prefetch_counts: bool,
}

impl InboxUiState {
    pub(crate) fn github_search_active(&self) -> bool {
        self.search_open && self.search_scope == PullRequestSearchScope::GitHub
    }
}
