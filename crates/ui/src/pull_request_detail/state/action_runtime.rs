use crate::pull_request_detail::{PullRequestActionKind, WorkflowAction};

/// The actions in flight for the open pull request. A failure is reported once through
/// `report_error`, so nothing here outlives the request.
#[derive(Default)]
pub(crate) struct ActionRuntimeState {
    workflow_action: Option<WorkflowAction>,
    pull_request_action: Option<PullRequestActionKind>,
    pull_request_description_action_running: bool,
    pull_request_metadata_action_running: bool,
}

impl ActionRuntimeState {
    pub(crate) fn workflow_action_running(&self) -> bool {
        self.workflow_action.is_some()
    }

    pub(crate) fn workflow_action_kind(&self) -> Option<WorkflowAction> {
        self.workflow_action
    }

    pub(crate) fn start_workflow_action(&mut self, action: WorkflowAction) {
        self.workflow_action = Some(action);
    }

    pub(crate) fn finish_workflow_action(&mut self) {
        self.workflow_action = None;
    }

    pub(crate) fn pull_request_action_running(&self) -> bool {
        self.pull_request_action.is_some()
    }

    pub(crate) fn pull_request_action_kind(&self) -> Option<PullRequestActionKind> {
        self.pull_request_action
    }

    pub(crate) fn start_pull_request_action(&mut self, kind: PullRequestActionKind) {
        self.pull_request_action = Some(kind);
    }

    pub(crate) fn finish_pull_request_action(&mut self) {
        self.pull_request_action = None;
    }

    pub(crate) fn pull_request_description_action_running(&self) -> bool {
        self.pull_request_description_action_running
    }

    pub(crate) fn start_pull_request_description_action(&mut self) {
        self.pull_request_description_action_running = true;
    }

    pub(crate) fn finish_pull_request_description_action(&mut self) {
        self.pull_request_description_action_running = false;
    }

    pub(crate) fn pull_request_metadata_action_running(&self) -> bool {
        self.pull_request_metadata_action_running
    }

    pub(crate) fn start_pull_request_metadata_action(&mut self) {
        self.pull_request_metadata_action_running = true;
    }

    pub(crate) fn finish_pull_request_metadata_action(&mut self) {
        self.pull_request_metadata_action_running = false;
    }
}
