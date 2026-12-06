/// View state that belongs to the selected pull request only. It must be reset whenever
/// another pull request is selected or a cached detail snapshot is restored.
#[derive(Default)]
pub(crate) struct SelectedPullRequestUiState {
    pub(crate) active_commit_sha: Option<String>,
    pub(crate) description_editing: bool,
    pub(crate) merge_bypass_enabled: bool,
}

impl SelectedPullRequestUiState {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}
