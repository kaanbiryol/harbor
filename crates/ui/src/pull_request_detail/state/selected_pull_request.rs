use harbor_domain::PullRequestRef;

use super::{ChecksUiState, PullRequestDetailUiState};
use crate::pull_request_detail::{ReviewData, changed_files::ChangedFilesUiState};

/// State that belongs to the selected pull request only. It is replaced wholesale whenever
/// another pull request is selected or a cached detail snapshot is restored, so per-PR
/// fields added here cannot leak into the next selection.
#[derive(Default)]
pub(crate) struct SelectedPullRequestState {
    pub(crate) detail: PullRequestDetailUiState,
    pub(crate) changed_files: ChangedFilesUiState,
    pub(crate) checks: ChecksUiState,
    pub(crate) reviews: ReviewData,
    pub(crate) active_commit_sha: Option<String>,
    pub(crate) description_edit: Option<DescriptionEdit>,
    pub(crate) merge_bypass_enabled: bool,
    file_index: usize,
    hunk_index: usize,
}

/// An open description edit of one pull request.
#[derive(Clone, Debug)]
pub(crate) struct DescriptionEdit {
    pub(crate) pull_request: PullRequestRef,
    /// The GitHub description a save from the editor may replace.
    pub(crate) base: Option<String>,
}

/// The sections that are loading or finished.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct StartedSections {
    pub(crate) checks: bool,
    pub(crate) commits: bool,
    pub(crate) workflows: bool,
    pub(crate) reviews: bool,
}

/// The sections with nothing loaded yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct UnfilledSections {
    pub(crate) metadata: bool,
    pub(crate) files: bool,
    pub(crate) check_runs: bool,
    pub(crate) workflow_runs: bool,
    pub(crate) reviews: bool,
}

impl SelectedPullRequestState {
    pub(crate) fn description_editing(&self) -> bool {
        self.description_edit.is_some()
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// A new head commit drops what these sections loaded, so they are the ones to load
    /// again.
    pub(crate) fn started_sections(&self) -> StartedSections {
        StartedSections {
            checks: !self.detail.checks_load.should_load(),
            commits: !self.detail.commits_load.should_load(),
            workflows: !self.detail.workflows_load.should_load(),
            reviews: !self.reviews.should_load_reviews(),
        }
    }

    /// Only these sections take a stored copy, so the store never replaces data that
    /// arrived first.
    pub(crate) fn unfilled_sections(&self) -> UnfilledSections {
        UnfilledSections {
            metadata: !self.detail.details_load.is_loaded(),
            files: self.detail.files().is_empty(),
            check_runs: self.detail.check_runs().is_empty(),
            workflow_runs: self.detail.workflow_runs().is_empty(),
            reviews: self.reviews.pull_request_reviews().is_empty()
                && self.reviews.pull_request_comments().is_empty()
                && self.reviews.review_threads().is_empty(),
        }
    }

    pub(crate) fn file_index(&self) -> usize {
        self.file_index
    }

    pub(crate) fn hunk_index(&self) -> usize {
        self.hunk_index
    }

    pub(crate) fn reset_diff_selection(&mut self) {
        self.file_index = 0;
        self.hunk_index = 0;
    }

    pub(crate) fn select_file_index(&mut self, file_index: usize) {
        self.file_index = file_index;
        self.hunk_index = 0;
    }

    pub(crate) fn set_diff_position(&mut self, file_index: usize, hunk_index: usize) {
        self.file_index = file_index;
        self.hunk_index = hunk_index;
    }

    pub(crate) fn restore_diff_position(
        &mut self,
        file_index: usize,
        hunk_index: usize,
        file_count: usize,
    ) {
        self.file_index = file_index.min(file_count.saturating_sub(1));
        self.hunk_index = hunk_index;
    }
}
