mod account;
mod changed_files;
mod checks;
mod detail;
mod error_log;
mod inbox;
mod inbox_ui;
mod notification;
mod overview;
mod panel_lists;
mod pull_request_editor;
mod pull_request_search;
mod repository;
mod repository_actions;
mod selected_pull_request;
mod selection;
mod sync_runtime;
mod tasks;
mod workflow_log_panel;
pub(crate) use account::AccountState;
pub(crate) use changed_files::ChangedFilesUiState;
pub(crate) use checks::ChecksUiState;
pub(crate) use detail::{PullRequestDetailLoadedState, PullRequestDetailUiState};
pub(crate) use error_log::ErrorLog;
pub(crate) use inbox::{
    PullRequestInboxPagination, PullRequestInboxState, PullRequestRowEnrichmentKey,
};
pub(crate) use inbox_ui::{InboxUiState, PullRequestSearchScope};
pub(crate) use notification::{InvolvedPullRequests, NotificationState};
pub(crate) use overview::{OverviewMarkdownState, OverviewUiState};
pub(crate) use panel_lists::PanelListState;
pub(crate) use pull_request_editor::PullRequestEditorState;
pub(crate) use pull_request_search::PullRequestSearchState;
pub(crate) use repository::RepositoryUiState;
pub(crate) use repository_actions::RepositoryActionsUiState;
pub(crate) use selected_pull_request::SelectedPullRequestState;
pub(crate) use selection::PullRequestSelectionState;
pub(crate) use sync_runtime::SyncRuntimeState;
pub(crate) use tasks::{RepositoryActionsTaskKind, SelectedPullRequestTaskKind, WorkspaceTasks};
pub(crate) use workflow_log_panel::WorkflowLogPanelState;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_request_detail_state_tracks_section_load_transitions() {
        let mut state = PullRequestDetailUiState::new();

        assert!(state.details_load.should_load());
        assert!(!state.details_ready());
        state.details_load.start();
        assert!(state.details_load.is_loading());
        assert!(!state.details_ready());
        assert!(!state.details_load.should_load());

        state.details_load.fail("metadata failed");
        assert_eq!(state.details_load.error(), Some("metadata failed"));
        assert!(state.details_ready());
        assert!(!state.details_load.should_load());

        state.reset_for_selection();
        assert!(!state.details_ready());
        assert!(state.details_load.should_load());

        state.details_load.start();
        state.mark_details_available();
        assert!(state.details_ready());

        state.restore_loaded_sections(PullRequestDetailLoadedState {
            details: true,
            files: false,
            checks: true,
            commits: true,
            workflows: false,
            reviews: true,
        });
        assert!(state.details_load.is_loaded());
        assert!(state.commits_load.is_finished());
        assert!(!state.checks_load.should_load());
        assert_eq!(
            state.loaded_sections(true),
            PullRequestDetailLoadedState {
                details: true,
                files: false,
                checks: true,
                commits: true,
                workflows: false,
                reviews: true,
            }
        );
    }

    #[test]
    fn pull_request_selection_state_restores_indexes_with_bounds() {
        let mut state = PullRequestSelectionState::default();

        state.restore_pull_request_index(4, 2);
        assert_eq!(state.pull_request_index(), 1);

        state.set_diff_position(2, 3);
        assert_eq!(state.file_index(), 2);
        assert_eq!(state.hunk_index(), 3);

        state.restore_diff_position(5, 8, 3);
        assert_eq!(state.file_index(), 2);
        assert_eq!(state.hunk_index(), 8);

        state.select_file_index(1);
        assert_eq!(state.file_index(), 1);
        assert_eq!(state.hunk_index(), 0);

        state.reset_pull_request_index();
        state.reset_diff_selection();
        assert_eq!(state, PullRequestSelectionState::default());
    }
}
