use std::ops::Range;

use gpui::{Context, Window};
use harbor_domain::PullRequestRef;

use crate::{
    markdown::tasks::{set_task_checked, task_count},
    pull_request_detail::{
        DescriptionEdit, PullRequestDetailCacheKey, PullRequestDetailView, PullRequestPatch,
    },
};

impl PullRequestDetailView {
    /// The description edit of the open pull request, if one is open.
    fn open_description_edit(&self) -> Option<&DescriptionEdit> {
        let edit = self.pull_request_editor.description_edit.as_ref()?;
        self.is_open_pull_request(&edit.pull_request)
            .then_some(edit)
    }

    pub(crate) fn description_editing(&self) -> bool {
        self.open_description_edit().is_some()
    }

    #[cfg(test)]
    pub(crate) fn open_description_edit_for_test(&mut self) {
        self.pull_request_editor.description_edit =
            self.selected_pull_request().map(DescriptionEdit::new);
    }

    /// The description edit of `pull_request`, whichever pull request is open now.
    fn description_edit_of(
        &mut self,
        pull_request: &PullRequestRef,
    ) -> Option<&mut DescriptionEdit> {
        self.pull_request_editor
            .description_edit
            .as_mut()
            .filter(|edit| &edit.pull_request == pull_request)
    }

    pub(in crate::pull_request_detail) fn start_pull_request_description_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pull_request) = self.selected_pull_request() else {
            self.set_status(
                "Select a pull request before editing its description".to_string(),
                cx,
            );
            return;
        };
        if self
            .action_runtime
            .pull_request_description_action_running()
        {
            self.set_status("The pull request description is already being saved", cx);
            return;
        }
        let edit = DescriptionEdit::new(pull_request);
        let body = edit.base.clone().unwrap_or_default();

        self.pull_request_editor.description_edit = Some(edit);
        self.pull_request_editor
            .description_input
            .update(cx, |input, cx| {
                input.set_value(body, window, cx);
                input.focus(window, cx);
            });
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn cancel_pull_request_description_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .action_runtime
            .pull_request_description_action_running()
        {
            return;
        }

        self.pull_request_editor.description_edit = None;
        self.pull_request_editor
            .description_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn save_pull_request_description(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = self
            .pull_request_editor
            .description_input
            .read(cx)
            .value()
            .trim_end()
            .to_string();
        let Some(base) = self.open_description_edit().map(|edit| edit.base.clone()) else {
            return;
        };
        self.submit_pull_request_description(body, DescriptionChange::Editor { base }, window, cx);
    }

    /// Sets a description task list item to `checked`, showing the change
    /// before GitHub confirms it.
    pub(in crate::pull_request_detail) fn toggle_pull_request_description_task(
        &mut self,
        block_index: usize,
        marker_range: Range<usize>,
        checked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .action_runtime
            .pull_request_description_action_running()
        {
            self.set_status("The pull request description is already being saved", cx);
            return;
        }
        let Some(pull_request) = self.selected_pull_request() else {
            return;
        };
        let detail_key = PullRequestDetailCacheKey::for_pull_request(pull_request);
        let previous_body = pull_request.body.clone();
        // Tasks are counted on the rendered description but set in its text. Rendering leaves out
        // some HTML tags, which can turn other text into a task, so a count that differs would
        // set another task than the one clicked.
        if self.overview_state.description_task_total()
            != task_count(previous_body.as_deref().unwrap_or_default())
        {
            self.report_error(
                "This description's checkboxes do not match its text; edit the description to change them",
                cx,
            );
            return;
        }
        let Some(body) = self
            .overview_state
            .description_task_index(block_index, marker_range)
            .and_then(|task_index| {
                set_task_checked(
                    previous_body.as_deref().unwrap_or_default(),
                    task_index,
                    checked,
                )
            })
        else {
            self.report_error(
                "The description changed since it was shown; reload it and try again",
                cx,
            );
            return;
        };

        self.set_pull_request_body(&detail_key, Some(body.clone()), cx);
        self.submit_pull_request_description(
            body,
            DescriptionChange::TaskToggle {
                previous: previous_body,
            },
            window,
            cx,
        );
    }

    fn set_pull_request_body(
        &mut self,
        detail_key: &PullRequestDetailCacheKey,
        body: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.update_pull_request(
            detail_key.pull_request().clone(),
            PullRequestPatch::Body(body),
            cx,
        );
        self.overview_state
            .invalidate_description(detail_key.pull_request());
    }

    /// Saves `body` as the selected pull request's description, unless the description on GitHub
    /// is no longer the one `change` started from: the whole body is written, so a save over
    /// someone else's newer edit would drop it.
    fn submit_pull_request_description(
        &mut self,
        body: String,
        change: DescriptionChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .action_runtime
            .pull_request_description_action_running()
        {
            self.set_status(
                "The pull request description is already being saved".to_string(),
                cx,
            );
            return;
        }
        let Some(pull_request) = self.selected_pull_request() else {
            self.set_status(
                "Select a pull request before saving its description".to_string(),
                cx,
            );
            return;
        };
        let pull_request_ref = pull_request.reference();
        let pull_request_node_id = pull_request.node_id.clone();
        let pull_request_number = pull_request.number;
        let detail_key = PullRequestDetailCacheKey::for_pull_request(pull_request);

        self.action_runtime.start_pull_request_description_action();
        self.set_status(
            format!("Saving description for PR #{pull_request_number}"),
            cx,
        );
        let github_api = self.github_api_for_request();
        let base_body = match &change {
            DescriptionChange::Editor { base } => base.clone(),
            DescriptionChange::TaskToggle { previous } => previous.clone(),
        };

        self.spawn_in_window_for_pull_request(
            detail_key.clone(),
            "failed to update pull request description state",
            {
                let body = body.clone();
                async move {
                    let current = github_api.get_pull_request(&pull_request_ref).await?;
                    if current.body.as_deref().unwrap_or_default()
                        != base_body.as_deref().unwrap_or_default()
                    {
                        return Ok(DescriptionSave::ChangedOnGitHub(current.body));
                    }
                    github_api
                        .update_pull_request_body(&pull_request_node_id, &body)
                        .await?;
                    Ok::<_, harbor_github::GitHubError>(DescriptionSave::Saved)
                }
            },
            move |view, result, _, window, cx| {
                view.action_runtime.finish_pull_request_description_action();
                match result {
                    Ok(DescriptionSave::ChangedOnGitHub(current_body)) => {
                        let editing = matches!(change, DescriptionChange::Editor { .. });
                        view.set_pull_request_body(&detail_key, current_body.clone(), cx);
                        if editing {
                            view.update_parked_drafts(detail_key.pull_request(), |drafts| {
                                if let Some(draft) = &mut drafts.description {
                                    draft.base.clone_from(&current_body);
                                }
                            });
                            if let Some(edit) = view.description_edit_of(detail_key.pull_request())
                            {
                                edit.base = current_body;
                            }
                        }
                        view.report_error(
                            if editing {
                                format!(
                                    "Did not save: PR #{pull_request_number}'s description changed on GitHub since you started editing. Save again to replace it."
                                )
                            } else {
                                format!(
                                    "Did not save: PR #{pull_request_number}'s description changed on GitHub. It now shows the latest version."
                                )
                            },
                            cx,
                        );
                    }
                    Ok(DescriptionSave::Saved) => {
                        // A task toggle already shows `body`.
                        if let DescriptionChange::Editor { .. } = change {
                            view.set_pull_request_body(
                                &detail_key,
                                (!body.is_empty()).then_some(body),
                                cx,
                            );
                            view.update_parked_drafts(detail_key.pull_request(), |drafts| {
                                drafts.description = None;
                            });
                            // The editor may hold another pull request's draft by now.
                            if view.description_edit_of(detail_key.pull_request()).is_some() {
                                view.pull_request_editor.description_edit = None;
                                view.pull_request_editor.description_input.update(
                                    cx,
                                    |input, cx| {
                                        input.set_value("", window, cx);
                                    },
                                );
                            }
                        }
                        view.set_status(
                            format!("Saved description for PR #{pull_request_number}"),
                            cx,
                        );
                    }
                    Err(error) => {
                        if let DescriptionChange::TaskToggle { previous } = change {
                            view.set_pull_request_body(&detail_key, previous, cx);
                        }
                        view.report_error(
                            format!(
                                "Failed to save PR #{pull_request_number} description: {error}"
                            ),
                            cx,
                        );
                    }
                }
            },
            window,
            cx,
        )
        .detach();
    }
}

enum DescriptionChange {
    /// A save from the editor; GitHub must still have `base`.
    Editor { base: Option<String> },
    /// A task toggle already shown; GitHub must still have `previous`, which is shown again if
    /// the save fails.
    TaskToggle { previous: Option<String> },
}

enum DescriptionSave {
    Saved,
    ChangedOnGitHub(Option<String>),
}
