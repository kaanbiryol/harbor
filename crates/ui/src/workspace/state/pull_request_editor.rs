use gpui::Entity;

use crate::gpui_component::input::{InputState, TextareaState};
use crate::workspace::pull_request_detail::metadata_actions::PullRequestMetadataOptionsState;

pub(crate) struct PullRequestEditorState {
    pub(crate) description_input: Entity<TextareaState>,
    pub(crate) reviewer_input: Entity<InputState>,
    pub(crate) assignee_input: Entity<InputState>,
    pub(crate) label_input: Entity<InputState>,
    pub(crate) metadata_options: PullRequestMetadataOptionsState,
}
