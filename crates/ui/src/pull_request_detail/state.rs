use gpui::{Entity, ListState};

use crate::{
    gpui_component::input::{InputState, TextareaState},
    pull_request_detail::metadata_actions::PullRequestMetadataOptionsState,
};

mod action_runtime;
mod checks;
mod detail;
mod overview;
mod selected_pull_request;
mod tasks;
pub(crate) use action_runtime::ActionRuntimeState;
pub(crate) use checks::ChecksUiState;
pub(crate) use detail::{PullRequestDetailLoadedState, PullRequestDetailUiState};
pub(crate) use overview::model as overview_model;
pub(crate) use overview::{OverviewMarkdownState, OverviewUiState};
pub(crate) use selected_pull_request::SelectedPullRequestState;
pub(crate) use tasks::{DetailTasks, RepositoryActionsTaskKind, SelectedPullRequestTaskKind};

pub(crate) struct PullRequestEditorState {
    pub(crate) description_input: Entity<TextareaState>,
    pub(crate) reviewer_input: Entity<InputState>,
    pub(crate) assignee_input: Entity<InputState>,
    pub(crate) label_input: Entity<InputState>,
    pub(crate) metadata_options: PullRequestMetadataOptionsState,
}

pub(crate) struct PanelListState {
    pub(crate) commits: ListState,
    pub(crate) checks: ListState,
    pub(crate) action_workflows: ListState,
    pub(crate) action_runs: ListState,
}

impl PanelListState {
    pub(crate) fn new(
        commits: ListState,
        checks: ListState,
        action_workflows: ListState,
        action_runs: ListState,
    ) -> Self {
        Self {
            commits,
            checks,
            action_workflows,
            action_runs,
        }
    }
}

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
    fn selected_pull_request_state_restores_diff_position_with_bounds() {
        let mut state = SelectedPullRequestState::default();

        state.set_diff_position(2, 3);
        assert_eq!(state.file_index(), 2);
        assert_eq!(state.hunk_index(), 3);

        state.restore_diff_position(5, 8, 3);
        assert_eq!(state.file_index(), 2);
        assert_eq!(state.hunk_index(), 8);

        state.select_file_index(1);
        assert_eq!(state.file_index(), 1);
        assert_eq!(state.hunk_index(), 0);

        state.reset_diff_selection();
        assert_eq!((state.file_index(), state.hunk_index()), (0, 0));
    }
}
