use harbor_domain::PullRequest;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PullRequestSelectionState {
    // Owned rather than an inbox row index, so refreshing or paging the inbox never changes
    // which pull request is open, and pull requests outside the inbox need no fake rows.
    pull_request: Option<PullRequest>,
    file_index: usize,
    hunk_index: usize,
}

impl PullRequestSelectionState {
    pub(crate) fn pull_request(&self) -> Option<&PullRequest> {
        self.pull_request.as_ref()
    }

    pub(crate) fn pull_request_mut(&mut self) -> Option<&mut PullRequest> {
        self.pull_request.as_mut()
    }

    pub(crate) fn file_index(&self) -> usize {
        self.file_index
    }

    pub(crate) fn hunk_index(&self) -> usize {
        self.hunk_index
    }

    pub(crate) fn set_pull_request(&mut self, pull_request: Option<PullRequest>) {
        self.pull_request = pull_request;
    }

    pub(crate) fn clear_pull_request(&mut self) {
        self.pull_request = None;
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
