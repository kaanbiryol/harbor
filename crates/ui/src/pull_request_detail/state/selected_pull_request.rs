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
    pub(crate) description_editing: bool,
    pub(crate) merge_bypass_enabled: bool,
    file_index: usize,
    hunk_index: usize,
}

impl SelectedPullRequestState {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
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
