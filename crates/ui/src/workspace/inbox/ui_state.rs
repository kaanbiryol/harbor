use gpui::{Entity, UniformListScrollHandle};

use crate::gpui_component::input::InputState;
use crate::workspace::{PullRequestFilters, PullRequestInboxMode, inbox::PullRequestSearchState};

pub(crate) fn inbox_mode_label(mode: PullRequestInboxMode) -> &'static str {
    match mode {
        PullRequestInboxMode::Open => "All open",
        PullRequestInboxMode::NeedsReview => "Review requests",
        PullRequestInboxMode::Authored => "My pull requests",
        PullRequestInboxMode::FailingChecks => "Failing checks",
        PullRequestInboxMode::ReadyToMerge => "Ready to merge",
        PullRequestInboxMode::Drafts => "Drafts",
        PullRequestInboxMode::Closed => "Closed",
    }
}

/// Names the mode's pull requests inside a status sentence, such as "Loading {}".
pub(crate) fn inbox_mode_status_label(mode: PullRequestInboxMode) -> &'static str {
    match mode {
        PullRequestInboxMode::Open => "open pull requests",
        PullRequestInboxMode::NeedsReview => "pull requests requesting your review",
        PullRequestInboxMode::Authored => "your open pull requests",
        PullRequestInboxMode::FailingChecks => "pull requests with failing checks",
        PullRequestInboxMode::ReadyToMerge => "pull requests ready to merge",
        PullRequestInboxMode::Drafts => "draft pull requests",
        PullRequestInboxMode::Closed => "closed pull requests",
    }
}

pub(crate) fn inbox_mode_empty_message(mode: PullRequestInboxMode) -> &'static str {
    match mode {
        PullRequestInboxMode::Open => "No open pull requests",
        PullRequestInboxMode::NeedsReview => "No pull requests require your review",
        PullRequestInboxMode::Authored => "You have no open pull requests",
        PullRequestInboxMode::FailingChecks => "No pull requests have failing checks",
        PullRequestInboxMode::ReadyToMerge => "No pull requests are ready to merge",
        PullRequestInboxMode::Drafts => "No draft pull requests",
        PullRequestInboxMode::Closed => "No closed pull requests",
    }
}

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
    /// Whether the repository sidebar is shrunk to a rail of repository tiles.
    pub(crate) sidebar_collapsed: bool,
    pub(crate) search: PullRequestSearchState,
    pub(crate) search_scope: PullRequestSearchScope,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) search_scroll: UniformListScrollHandle,
    pub(crate) switcher_selection: usize,
    pub(crate) filter_query_input: Entity<InputState>,
    pub(crate) filter_scroll: UniformListScrollHandle,
    /// The keyboard-highlighted option in the filter menu, counted among options only.
    pub(crate) filter_selection: usize,
    pub(crate) filters: PullRequestFilters,
    pub(crate) prefetch_counts: bool,
}
