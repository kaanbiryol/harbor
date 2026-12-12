use gpui::{Entity, ListState};
use harbor_domain::{PullRequest, PullRequestRef};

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
    /// The open description edit. It outlives selection resets, so a new head or a reload of
    /// its pull request keeps the draft, and shows only while that pull request is open.
    pub(crate) description_edit: Option<DescriptionEdit>,
}

/// A description edit of one pull request.
#[derive(Clone, Debug)]
pub(crate) struct DescriptionEdit {
    pub(crate) pull_request: PullRequestRef,
    /// The GitHub description a save from the editor may replace.
    pub(crate) base: Option<String>,
}

impl DescriptionEdit {
    pub(crate) fn new(pull_request: &PullRequest) -> Self {
        Self {
            pull_request: pull_request.reference(),
            base: pull_request.body.clone(),
        }
    }
}

/// The pull request a free-text draft was typed on. The draft box stays put when another pull
/// request opens, so posting it there asks first.
#[derive(Clone, Debug, Default)]
pub(crate) struct DraftOwner(Option<PullRequestRef>);

impl DraftOwner {
    /// Follows an edit of the draft: the first text typed belongs to `open`.
    pub(crate) fn edited(&mut self, text: &str, open: Option<PullRequestRef>) {
        if text.trim().is_empty() {
            self.0 = None;
        } else if self.0.is_none() {
            self.0 = open;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    /// Lets the draft be posted on `open`. A draft typed on another pull request is refused
    /// once, naming that pull request, and then belongs to `open`.
    pub(crate) fn claim(&mut self, open: &PullRequestRef) -> Result<(), PullRequestRef> {
        match self.0.replace(open.clone()) {
            Some(typed_on) if typed_on != *open => Err(typed_on),
            _ => Ok(()),
        }
    }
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
    use harbor_domain::{CheckStatus, ReviewThreadState};

    use super::selected_pull_request::{StartedSections, UnfilledSections};
    use super::*;
    use crate::{
        load_status::LoadStatus,
        test_fixtures::{check_run, review_thread},
    };

    #[test]
    fn started_sections_are_the_ones_loading_or_finished() {
        let mut state = SelectedPullRequestState::default();
        assert_eq!(state.started_sections(), StartedSections::default());

        state.detail.checks_load.start();
        state.detail.commits_load.fail("offline");
        state.reviews.start_reviews_load();

        assert_eq!(
            state.started_sections(),
            StartedSections {
                checks: true,
                commits: true,
                workflows: false,
                reviews: true,
            }
        );
    }

    #[test]
    fn unfilled_sections_leave_out_what_is_already_loaded() {
        let mut state = SelectedPullRequestState::default();
        assert_eq!(
            state.unfilled_sections(),
            UnfilledSections {
                metadata: true,
                files: true,
                check_runs: true,
                workflow_runs: true,
                reviews: true,
            }
        );

        state.detail.details_load.succeed();
        state
            .detail
            .replace_check_runs(vec![check_run(CheckStatus::Completed, None)]);
        state
            .reviews
            .replace_loaded_review_threads(vec![review_thread(ReviewThreadState::Unresolved)]);

        assert_eq!(
            state.unfilled_sections(),
            UnfilledSections {
                metadata: false,
                files: true,
                check_runs: false,
                workflow_runs: true,
                reviews: false,
            }
        );
    }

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

        let sections = PullRequestDetailLoadedState {
            details: LoadStatus::Loaded,
            files: LoadStatus::Idle,
            checks: LoadStatus::Failed("checks failed".into()),
            commits: LoadStatus::Loaded,
            workflows: LoadStatus::Idle,
            reviews: LoadStatus::Loaded,
        };
        state.restore_loaded_sections(sections.clone());
        assert!(state.details_load.is_loaded());
        assert!(state.files_load.should_load());
        // A failed section comes back failed, not as loaded and empty.
        assert_eq!(state.checks_load.error(), Some("checks failed"));
        assert_eq!(state.loaded_sections(LoadStatus::Loaded), sections);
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
