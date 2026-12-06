use gpui::{Entity, Subscription};

use crate::gpui_component::input::InputState;
use crate::workflow_logs::WorkflowLogView;

pub(crate) struct WorkflowLogPanelState {
    pub(crate) view: Option<Entity<WorkflowLogView>>,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) subscription: Option<Subscription>,
}

impl WorkflowLogPanelState {
    pub(crate) fn new(search_input: Entity<InputState>) -> Self {
        Self {
            view: None,
            search_input,
            subscription: None,
        }
    }

    pub(crate) fn close(&mut self) {
        self.view = None;
        self.subscription = None;
    }
}
