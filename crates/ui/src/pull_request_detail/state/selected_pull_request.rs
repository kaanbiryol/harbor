use super::{ChecksUiState, PullRequestDetailUiState};
use crate::pull_request_detail::changed_files::ChangedFilesUiState;

/// State that belongs to the selected pull request only. It is replaced wholesale whenever
/// another pull request is selected or a cached detail snapshot is restored, so per-PR
/// fields added here cannot leak into the next selection.
#[derive(Default)]
pub(crate) struct SelectedPullRequestState {
    pub(crate) detail: PullRequestDetailUiState,
    pub(crate) changed_files: ChangedFilesUiState,
    pub(crate) checks: ChecksUiState,
    pub(crate) active_commit_sha: Option<String>,
    pub(crate) description_editing: bool,
    pub(crate) merge_bypass_enabled: bool,
}

impl SelectedPullRequestState {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}
