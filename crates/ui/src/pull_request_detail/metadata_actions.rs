use crate::gpui_component::input::{InputEvent, InputState};
use gpui::{Context, Entity, Window};
use harbor_domain::{PullRequestMetadataOptions, PullRequestRef, RepoId};

use crate::pull_request_detail::{
    PullRequestDetailView, PullRequestMetadataField, PullRequestPatch,
};

#[derive(Default)]
pub(crate) struct PullRequestMetadataOptionsState {
    repository: Option<RepoId>,
    pub(crate) options: PullRequestMetadataOptions,
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn load_pull_request_metadata_options(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(pull_request) = self.selected_pull_request() else {
            return;
        };
        let repository = pull_request.repo.clone();
        if (self.pull_request_editor.metadata_options.loading
            && self
                .pull_request_editor
                .metadata_options
                .repository
                .as_ref()
                == Some(&repository))
            || (self
                .pull_request_editor
                .metadata_options
                .repository
                .as_ref()
                == Some(&repository)
                && self.pull_request_editor.metadata_options.error.is_none())
        {
            return;
        }

        if self
            .pull_request_editor
            .metadata_options
            .repository
            .as_ref()
            != Some(&repository)
        {
            self.pull_request_editor.metadata_options.options = Default::default();
        }
        self.pull_request_editor.metadata_options.loading = true;
        self.pull_request_editor.metadata_options.error = None;
        self.pull_request_editor.metadata_options.repository = Some(repository.clone());
        cx.notify();
        let github_api = self.github_api_for_request();

        self.spawn_in_session(
            "failed to update pull request metadata options",
            {
                let repository = repository.clone();
                async move {
                    github_api
                        .list_pull_request_metadata_options(&repository)
                        .await
                }
            },
            move |view, result, _| {
                if view
                    .pull_request_editor
                    .metadata_options
                    .repository
                    .as_ref()
                    != Some(&repository)
                {
                    return;
                }
                view.pull_request_editor.metadata_options.loading = false;
                match result {
                    Ok(options) => {
                        view.pull_request_editor.metadata_options.options = options;
                        view.pull_request_editor.metadata_options.error = None;
                    }
                    Err(error) => {
                        view.pull_request_editor.metadata_options.error =
                            Some(format!("Failed to load choices: {error}"));
                    }
                }
            },
            cx,
        )
        .detach();
    }

    pub(in crate::pull_request_detail) fn on_pull_request_metadata_input_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.pull_request_metadata_field_for_input(input);

        match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                if let Some(field) = field {
                    self.add_pull_request_metadata(field, window, cx);
                }
            }
            _ => {}
        }
    }

    pub(in crate::pull_request_detail) fn add_pull_request_metadata(
        &mut self,
        field: PullRequestMetadataField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.pull_request_metadata_request(field, cx) {
            Ok(request) => self.run_pull_request_metadata_request(request, window, cx),
            Err(message) => self.set_status(message, cx),
        }
    }

    pub(in crate::pull_request_detail) fn remove_pull_request_metadata(
        &mut self,
        field: PullRequestMetadataField,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pull_request) = self.selected_pull_request() else {
            return;
        };
        let request = PullRequestMetadataRequest {
            change: PullRequestMetadataChange::Remove,
            field,
            pull_request: pull_request.reference(),
            value,
        };
        self.run_pull_request_metadata_request(request, window, cx);
    }

    fn run_pull_request_metadata_request(
        &mut self,
        request: PullRequestMetadataRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.action_runtime.pull_request_metadata_action_running() {
            self.set_status(
                "A pull request metadata update is already running".to_string(),
                cx,
            );
            return;
        }
        // Building the request already required a selected pull request.
        let Some(detail_key) = self.selected_pull_request_detail_key() else {
            return;
        };
        self.action_runtime.start_pull_request_metadata_action();
        self.set_status(request.start_status(), cx);
        let github_api = self.github_api_for_request();

        self.spawn_in_window_for_pull_request(
            detail_key,
            "failed to update pull request metadata action state",
            {
                let request = request.clone();
                async move {
                    use PullRequestMetadataChange::{Add, Remove};
                    use PullRequestMetadataField::{Assignee, Label, Reviewer};

                    let (pull_request, value) = (&request.pull_request, &request.value);
                    match (request.change, request.field) {
                        (Add, Reviewer) => {
                            github_api
                                .request_pull_request_reviewer(pull_request, value)
                                .await
                        }
                        (Add, Assignee) => {
                            github_api
                                .add_pull_request_assignee(pull_request, value)
                                .await
                        }
                        (Add, Label) => {
                            github_api.add_pull_request_label(pull_request, value).await
                        }
                        (Remove, Reviewer) => {
                            github_api
                                .remove_pull_request_reviewer(pull_request, value)
                                .await
                        }
                        (Remove, Assignee) => {
                            github_api
                                .remove_pull_request_assignee(pull_request, value)
                                .await
                        }
                        (Remove, Label) => {
                            github_api
                                .remove_pull_request_label(pull_request, value)
                                .await
                        }
                    }
                }
            },
            move |view, result, is_still_selected, window, cx| {
                view.action_runtime.finish_pull_request_metadata_action();
                match result {
                    Ok(()) => {
                        view.apply_pull_request_metadata_change(&request, cx);
                        // The input now belongs to whichever pull request is open.
                        if is_still_selected {
                            view.pull_request_metadata_input(request.field)
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        }
                        view.set_status(request.success_status(), cx);
                    }
                    Err(error) => view.report_error(
                        format!("Failed to {}: {error}", request.failure_label()),
                        cx,
                    ),
                }
            },
            window,
            cx,
        )
        .detach();
    }

    fn pull_request_metadata_request(
        &self,
        field: PullRequestMetadataField,
        cx: &Context<Self>,
    ) -> Result<PullRequestMetadataRequest, String> {
        let Some(pull_request) = self.selected_pull_request() else {
            return Err("Select a pull request before editing metadata".to_string());
        };
        let input = self.pull_request_metadata_input(field);
        let value = normalize_metadata_value(field, input.read(cx).value().as_ref());
        if value.is_empty() {
            return Err(format!("Enter a {} to add", field.name()));
        }
        if pull_request_has_metadata_value(pull_request, field, &value) {
            return Err(format!("{} is already a {}", value, field.name()));
        }

        Ok(PullRequestMetadataRequest {
            change: PullRequestMetadataChange::Add,
            field,
            pull_request: pull_request.reference(),
            value,
        })
    }

    fn apply_pull_request_metadata_change(
        &mut self,
        request: &PullRequestMetadataRequest,
        cx: &mut Context<Self>,
    ) {
        let field = request.field;
        let value = request.value.clone();
        let patch = match request.change {
            PullRequestMetadataChange::Add => PullRequestPatch::AddMetadata { field, value },
            PullRequestMetadataChange::Remove => PullRequestPatch::RemoveMetadata { field, value },
        };
        self.update_pull_request(request.pull_request.clone(), patch, cx);
    }

    pub(in crate::pull_request_detail) fn pull_request_metadata_input(
        &self,
        field: PullRequestMetadataField,
    ) -> Entity<InputState> {
        match field {
            PullRequestMetadataField::Reviewer => self.pull_request_editor.reviewer_input.clone(),
            PullRequestMetadataField::Assignee => self.pull_request_editor.assignee_input.clone(),
            PullRequestMetadataField::Label => self.pull_request_editor.label_input.clone(),
        }
    }

    fn pull_request_metadata_field_for_input(
        &self,
        input: &Entity<InputState>,
    ) -> Option<PullRequestMetadataField> {
        [
            PullRequestMetadataField::Reviewer,
            PullRequestMetadataField::Assignee,
            PullRequestMetadataField::Label,
        ]
        .into_iter()
        .find(|field| self.pull_request_metadata_input(*field).entity_id() == input.entity_id())
    }
}

fn normalize_metadata_value(field: PullRequestMetadataField, value: &str) -> String {
    let value = value.trim();
    match field {
        PullRequestMetadataField::Reviewer | PullRequestMetadataField::Assignee => {
            value.trim_start_matches('@').trim().to_string()
        }
        PullRequestMetadataField::Label => value.to_string(),
    }
}

fn pull_request_has_metadata_value(
    pull_request: &harbor_domain::PullRequest,
    field: PullRequestMetadataField,
    value: &str,
) -> bool {
    match field {
        PullRequestMetadataField::Reviewer => pull_request
            .requested_reviewers
            .iter()
            .any(|reviewer| reviewer.login.eq_ignore_ascii_case(value)),
        PullRequestMetadataField::Assignee => pull_request
            .assignees
            .iter()
            .any(|assignee| assignee.login.eq_ignore_ascii_case(value)),
        PullRequestMetadataField::Label => pull_request
            .labels
            .iter()
            .any(|label| label.name.eq_ignore_ascii_case(value)),
    }
}

#[derive(Clone, Copy, Debug)]
enum PullRequestMetadataChange {
    Add,
    Remove,
}

#[derive(Clone, Debug)]
pub(in crate::pull_request_detail) struct PullRequestMetadataRequest {
    change: PullRequestMetadataChange,
    pub(crate) field: PullRequestMetadataField,
    pub(crate) pull_request: PullRequestRef,
    pub(crate) value: String,
}

impl PullRequestMetadataRequest {
    pub(crate) fn start_status(&self) -> String {
        let verb = match self.change {
            PullRequestMetadataChange::Add => "Adding",
            PullRequestMetadataChange::Remove => "Removing",
        };
        format!("{verb} {} {}", self.field.name(), self.value)
    }

    pub(crate) fn success_status(&self) -> String {
        let verb = match self.change {
            PullRequestMetadataChange::Add => "Added",
            PullRequestMetadataChange::Remove => "Removed",
        };
        format!("{verb} {} {}", self.field.name(), self.value)
    }

    pub(crate) fn failure_label(&self) -> String {
        let verb = match self.change {
            PullRequestMetadataChange::Add => "add",
            PullRequestMetadataChange::Remove => "remove",
        };
        format!("{verb} {} {}", self.field.name(), self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_metadata_value;
    use crate::pull_request_detail::PullRequestMetadataField;

    #[test]
    fn normalizes_metadata_input_values() {
        assert_eq!(
            normalize_metadata_value(PullRequestMetadataField::Reviewer, "  @octocat "),
            "octocat"
        );
        assert_eq!(
            normalize_metadata_value(PullRequestMetadataField::Label, " needs review "),
            "needs review"
        );
    }
}
