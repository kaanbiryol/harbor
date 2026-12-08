use gpui::{Entity, UniformListScrollHandle};

use crate::gpui_component::input::InputState;
use crate::workspace::{PullRequestFilters, state::PullRequestSearchState};

/// Controls around the pull request inbox list: search, filters, the switcher and the
/// list scroll position.
pub(crate) struct InboxUiState {
    pub(crate) list_scroll: UniformListScrollHandle,
    pub(crate) search_open: bool,
    pub(crate) sidebar_visible: bool,
    pub(crate) search: PullRequestSearchState,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) search_scroll: UniformListScrollHandle,
    pub(crate) switcher_selection: usize,
    pub(crate) filter_popover_open: bool,
    pub(crate) filter_query_input: Entity<InputState>,
    pub(crate) filters: PullRequestFilters,
    pub(crate) prefetch_counts: bool,
}
