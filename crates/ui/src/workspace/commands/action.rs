use crate::gpui_component::WindowExt;
use gpui::{Context, Window};
use harbor_domain::MergeMethod;
use harbor_domain::SubmitPullRequestReviewEvent;

use crate::{
    actions::{
        ApprovePullRequest, DEFAULT_REQUEST_CHANGES_BODY, MergePullRequest,
        MergePullRequestWithMergeCommit, OpenApproveCommentDialog, OpenRequestChangesCommentDialog,
        PanelTab, PullRequestAction, PullRequestActionKind, RebasePullRequest, RequestChanges,
        ToggleMergeRequirementsBypass, WorkflowAction,
    },
    panels::{
        merge_blocker, merge_when_ready_blocker, merge_without_requirements_blocker,
        review_action_blocker,
    },
    workspace::{AppView, ReviewActionCommentTarget, async_updates::AppViewAsyncUpdateExt},
};

impl AppView {
    pub(in crate::workspace) fn workflow_action_request(
        &self,
        action: WorkflowAction,
    ) -> std::result::Result<WorkflowActionRequest, String> {
        let Some(pr) = self.selected_pull_request() else {
            return Err("Select a pull request before running a workflow action".into());
        };
        let repo = pr.repo.clone();

        match action {
            WorkflowAction::DispatchBuild => {
                let Some((run, workflow_id)) = self
                    .detail_state
                    .workflow_runs()
                    .iter()
                    .find_map(|run| Some((run, run.workflow_id?)))
                else {
                    return Err(
                        "No workflow id is available for the selected pull request head".into(),
                    );
                };

                Ok(WorkflowActionRequest::DispatchBuild {
                    owner: repo.owner,
                    repo: repo.name,
                    workflow_id,
                    git_ref: pr.head_ref.clone(),
                    workflow_name: run.label().to_string(),
                })
            }
            WorkflowAction::RerunFailedJobs => {
                let Some(run) = self
                    .detail_state
                    .workflow_runs()
                    .iter()
                    .find(|run| run.failed())
                    .or_else(|| self.detail_state.workflow_runs().first())
                else {
                    return Err(
                        "No workflow run is available for the selected pull request head".into(),
                    );
                };

                Ok(WorkflowActionRequest::RerunFailedJobs {
                    owner: repo.owner,
                    repo: repo.name,
                    run_id: run.id,
                    workflow_name: run.label().to_string(),
                })
            }
        }
    }

    pub(crate) fn run_workflow_action(&mut self, action: WorkflowAction, cx: &mut Context<Self>) {
        let auth_generation = self.auth_generation;
        self.active_tab = PanelTab::Actions;

        if self.action_runtime.workflow_action_running() {
            self.status = "A workflow action is already running".to_string();
            cx.notify();
            return;
        }

        let request = match self.workflow_action_request(action) {
            Ok(request) => request,
            Err(message) => {
                self.action_runtime
                    .set_workflow_action_error(message.clone());
                self.status = message;
                cx.notify();
                return;
            }
        };

        self.action_runtime.start_workflow_action(action);
        self.status = request.start_status();
        cx.notify();
        let github_api = self.github_api_for_request();

        cx.spawn(async move |this, cx| {
            let result = match &request {
                WorkflowActionRequest::DispatchBuild {
                    owner,
                    repo,
                    workflow_id,
                    git_ref,
                    ..
                } => {
                    github_api
                        .dispatch_workflow(owner, repo, *workflow_id, git_ref)
                        .await
                }
                WorkflowActionRequest::RerunFailedJobs {
                    owner,
                    repo,
                    run_id,
                    ..
                } => github_api.rerun_failed_jobs(owner, repo, *run_id).await,
            };

            this.update_in_session_or_log(
                cx,
                auth_generation,
                "failed to update workflow action state",
                move |view, cx| {
                    match result {
                        Ok(()) => {
                            view.action_runtime.finish_workflow_action_success();
                            view.refresh_selected_pull_request(cx);
                            view.status = request.success_status();
                        }
                        Err(error) => {
                            let message = format!("Failed to {}: {error}", request.failure_label());
                            view.action_runtime
                                .finish_workflow_action_failure(message.clone());
                            view.status = message;
                        }
                    }

                    cx.notify();
                },
            );
        })
        .detach();
    }

    pub(in crate::workspace) fn pull_request_action_request(
        &self,
        action: PullRequestAction,
    ) -> std::result::Result<PullRequestActionRequest, String> {
        let Some(pr) = self.selected_pull_request() else {
            return Err("Select a pull request before running a pull request action".into());
        };
        let repo = pr.repo.clone();

        match action {
            PullRequestAction::Comment { body } => {
                let body = body.trim().to_string();
                if body.is_empty() {
                    return Err("Enter a comment before posting".into());
                }

                Ok(PullRequestActionRequest::Comment {
                    owner: repo.owner,
                    repo: repo.name,
                    number: pr.number,
                    body,
                })
            }
            PullRequestAction::Approve { body } => {
                if let Some(blocker) = review_action_blocker(pr) {
                    return Err(blocker);
                }

                Ok(PullRequestActionRequest::Approve {
                    owner: repo.owner,
                    repo: repo.name,
                    number: pr.number,
                    body,
                })
            }
            PullRequestAction::RequestChanges { body } => {
                if let Some(blocker) = review_action_blocker(pr) {
                    return Err(blocker);
                }

                Ok(PullRequestActionRequest::RequestChanges {
                    owner: repo.owner,
                    repo: repo.name,
                    number: pr.number,
                    body: body.unwrap_or_else(|| DEFAULT_REQUEST_CHANGES_BODY.to_string()),
                })
            }
            PullRequestAction::Merge {
                method,
                bypass_requirements,
            } => {
                if pr.stack.is_some() {
                    return Err("Open the stack controls to merge stacked pull requests".into());
                }
                let blocker = if bypass_requirements {
                    merge_without_requirements_blocker(pr)
                } else {
                    match pr.merge_capabilities.queue_state {
                        harbor_domain::MergeQueueState::Unknown => {
                            Some("Loading merge queue settings from GitHub".to_string())
                        }
                        harbor_domain::MergeQueueState::Enabled
                        | harbor_domain::MergeQueueState::Queued => Some(format!(
                            "PR #{} must be merged through its merge queue",
                            pr.number
                        )),
                        harbor_domain::MergeQueueState::Disabled => merge_blocker(pr),
                    }
                };
                if let Some(blocker) = blocker {
                    return Err(blocker);
                }

                Ok(PullRequestActionRequest::Merge {
                    owner: repo.owner,
                    repo: repo.name,
                    number: pr.number,
                    head_sha: pr.head_sha.clone(),
                    method,
                })
            }
            PullRequestAction::MergeWhenReady => {
                if pr.stack.is_some() {
                    return Err("Open the stack controls to enqueue this stack".into());
                }
                if let Some(blocker) = merge_when_ready_blocker(pr) {
                    return Err(blocker);
                }

                Ok(PullRequestActionRequest::MergeWhenReady {
                    number: pr.number,
                    pull_request_node_id: pr.node_id.clone(),
                    head_sha: pr.head_sha.clone(),
                })
            }
        }
    }

    pub(crate) fn run_pull_request_action(
        &mut self,
        action: PullRequestAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let auth_generation = self.auth_generation;
        if self.review_state.has_pending_review() {
            match action {
                PullRequestAction::Approve { .. } => {
                    self.submit_pending_pull_request_review(
                        SubmitPullRequestReviewEvent::Approve,
                        window,
                        cx,
                    );
                    return;
                }
                PullRequestAction::RequestChanges { .. } => {
                    self.submit_pending_pull_request_review(
                        SubmitPullRequestReviewEvent::RequestChanges,
                        window,
                        cx,
                    );
                    return;
                }
                PullRequestAction::Comment { .. } => {}
                PullRequestAction::Merge { .. } | PullRequestAction::MergeWhenReady => {}
            }
        }

        if self.action_runtime.pull_request_action_running() {
            self.status = "A pull request action is already running".to_string();
            cx.notify();
            return;
        }

        let request = match self.pull_request_action_request(action) {
            Ok(request) => request,
            Err(message) => {
                self.action_runtime
                    .set_pull_request_action_error(message.clone());
                self.status = message;
                cx.notify();
                return;
            }
        };

        self.action_runtime
            .start_pull_request_action(request.kind());
        self.status = request.start_status();
        cx.notify();
        let github_api = self.github_api_for_request();

        cx.spawn(async move |this, cx| {
            let result = match &request {
                PullRequestActionRequest::Comment {
                    owner,
                    repo,
                    number,
                    body,
                } => {
                    github_api
                        .create_pull_request_comment(owner, repo, *number, body)
                        .await
                }
                PullRequestActionRequest::Approve {
                    owner,
                    repo,
                    number,
                    body,
                } => {
                    github_api
                        .approve_pull_request(owner, repo, *number, body.as_deref())
                        .await
                }
                PullRequestActionRequest::RequestChanges {
                    owner,
                    repo,
                    number,
                    body,
                } => {
                    github_api
                        .request_pull_request_changes(owner, repo, *number, body)
                        .await
                }
                PullRequestActionRequest::Merge {
                    owner,
                    repo,
                    number,
                    head_sha,
                    method,
                } => {
                    github_api
                        .merge_pull_request(owner, repo, *number, head_sha, *method)
                        .await
                }
                PullRequestActionRequest::MergeWhenReady {
                    pull_request_node_id,
                    head_sha,
                    ..
                } => {
                    github_api
                        .merge_pull_request_when_ready(pull_request_node_id, head_sha)
                        .await
                }
            };

            this.update_in_session_or_log(
                cx,
                auth_generation,
                "failed to update pull request action state",
                move |view, cx| {
                    match result {
                        Ok(()) => {
                            let status = request.success_status();
                            view.action_runtime.finish_pull_request_action();
                            if matches!(
                                &request,
                                PullRequestActionRequest::Merge { .. }
                                    | PullRequestActionRequest::MergeWhenReady { .. }
                            ) {
                                view.selected_pull_request_ui.merge_bypass_enabled = false;
                            }
                            if matches!(&request, PullRequestActionRequest::Comment { .. })
                                && view.selected_pull_request_number() == Some(request.number())
                            {
                                view.load_selected_review_data(cx);
                            } else {
                                view.reload_pull_request_inbox(cx);
                            }
                            view.status = status;
                        }
                        Err(error) => {
                            let message = format!("Failed to {}: {error}", request.failure_label());
                            view.action_runtime
                                .finish_pull_request_action_failure(message.clone());
                            view.status = message;
                        }
                    }

                    cx.notify();
                },
            );
        })
        .detach();
    }

    pub(in crate::workspace) fn approve_pr(
        &mut self,
        _: &ApprovePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(PullRequestAction::Approve { body: None }, window, cx);
    }

    pub(in crate::workspace) fn request_changes(
        &mut self,
        _: &RequestChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(PullRequestAction::RequestChanges { body: None }, window, cx);
    }

    pub(in crate::workspace) fn open_approve_comment_dialog(
        &mut self,
        _: &OpenApproveCommentDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_review_action_comment_dialog(ReviewActionCommentTarget::Approve, window, cx);
    }

    pub(in crate::workspace) fn open_request_changes_comment_dialog(
        &mut self,
        _: &OpenRequestChangesCommentDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_review_action_comment_dialog(
            ReviewActionCommentTarget::RequestChanges,
            window,
            cx,
        );
    }

    pub(crate) fn open_review_action_comment_dialog(
        &mut self,
        target: ReviewActionCommentTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.review_action_comment_target = Some(target);
        self.repository_state.repository_switcher_open = false;
        self.pull_request_inbox_search_open = false;
        self.pull_request_filter_popover_open = false;
        self.file_filter_popover_open = false;
        self.review_action_comment_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_placeholder(target.placeholder(), window, cx);
        });
        self.open_review_action_comment_dialog_window(window, cx);
        self.review_action_comment_input.update(cx, |input, cx| {
            input.focus(window, cx);
        });
        self.status = format!("Opened {}", target.title().to_lowercase());
        cx.notify();
    }

    pub(crate) fn close_review_action_comment_dialog(&mut self, cx: &mut Context<Self>) {
        self.review_action_comment_target = None;
        self.status = "Closed comment dialog".to_string();
        cx.notify();
    }

    pub(crate) fn submit_review_action_comment_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.review_action_comment_target else {
            self.status = "No review action comment to submit".to_string();
            cx.notify();
            return;
        };

        let body = self
            .review_action_comment_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if target.requires_body() && body.is_empty() {
            self.status = target.empty_body_status().to_string();
            cx.notify();
            return;
        }

        let body = (!body.is_empty()).then_some(body);
        let action = match target {
            ReviewActionCommentTarget::Approve => PullRequestAction::Approve { body },
            ReviewActionCommentTarget::RequestChanges => PullRequestAction::RequestChanges { body },
        };

        self.review_action_comment_target = None;
        self.review_action_comment_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        window.close_dialog(cx);
        self.run_pull_request_action(action, window, cx);
    }

    pub(crate) fn submit_overview_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = self
            .overview_comment_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if body.is_empty() {
            self.status = "Enter a comment before posting".to_string();
            cx.notify();
            return;
        }

        self.clear_overview_comment_input(window, cx);
        self.run_pull_request_action(PullRequestAction::Comment { body }, window, cx);
    }

    pub(in crate::workspace) fn merge_pr(
        &mut self,
        _: &MergePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(
            PullRequestAction::Merge {
                method: MergeMethod::Squash,
                bypass_requirements: self.selected_pull_request_ui.merge_bypass_enabled,
            },
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn merge_pr_with_merge_commit(
        &mut self,
        _: &MergePullRequestWithMergeCommit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(
            PullRequestAction::Merge {
                method: MergeMethod::Merge,
                bypass_requirements: self.selected_pull_request_ui.merge_bypass_enabled,
            },
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn rebase_pr(
        &mut self,
        _: &RebasePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(
            PullRequestAction::Merge {
                method: MergeMethod::Rebase,
                bypass_requirements: self.selected_pull_request_ui.merge_bypass_enabled,
            },
            window,
            cx,
        );
    }

    pub(in crate::workspace) fn toggle_merge_requirements_bypass(
        &mut self,
        _: &ToggleMergeRequirementsBypass,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.action_runtime.pull_request_action_running() {
            return;
        }

        let bypass_available = self
            .selected_pull_request()
            .is_some_and(|pr| pr.merge_capabilities.viewer_can_merge_as_admin);
        if !bypass_available {
            self.set_status(
                "You do not have permission to bypass merge requirements",
                cx,
            );
            return;
        }

        self.set_merge_bypass_enabled(!self.selected_pull_request_ui.merge_bypass_enabled, cx);
    }
}

#[derive(Clone, Debug)]
pub(in crate::workspace) enum WorkflowActionRequest {
    DispatchBuild {
        owner: String,
        repo: String,
        workflow_id: u64,
        git_ref: String,
        workflow_name: String,
    },
    RerunFailedJobs {
        owner: String,
        repo: String,
        run_id: u64,
        workflow_name: String,
    },
}

impl WorkflowActionRequest {
    pub(crate) fn start_status(&self) -> String {
        match self {
            Self::DispatchBuild {
                workflow_name,
                git_ref,
                ..
            } => format!("Dispatching {workflow_name} on {git_ref}"),
            Self::RerunFailedJobs { workflow_name, .. } => {
                format!("Requesting failed job rerun for {workflow_name}")
            }
        }
    }

    pub(crate) fn success_status(&self) -> String {
        match self {
            Self::DispatchBuild {
                workflow_name,
                git_ref,
                ..
            } => format!("Dispatched {workflow_name} on {git_ref}"),
            Self::RerunFailedJobs { workflow_name, .. } => {
                format!("Requested failed job rerun for {workflow_name}")
            }
        }
    }

    pub(crate) fn failure_label(&self) -> &'static str {
        match self {
            Self::DispatchBuild { .. } => "dispatch workflow",
            Self::RerunFailedJobs { .. } => "rerun failed jobs",
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::workspace) enum PullRequestActionRequest {
    Comment {
        owner: String,
        repo: String,
        number: u64,
        body: String,
    },
    Approve {
        owner: String,
        repo: String,
        number: u64,
        body: Option<String>,
    },
    RequestChanges {
        owner: String,
        repo: String,
        number: u64,
        body: String,
    },
    Merge {
        owner: String,
        repo: String,
        number: u64,
        head_sha: String,
        method: MergeMethod,
    },
    MergeWhenReady {
        number: u64,
        pull_request_node_id: String,
        head_sha: String,
    },
}

impl PullRequestActionRequest {
    pub(crate) fn kind(&self) -> PullRequestActionKind {
        match self {
            Self::Comment { .. } => PullRequestActionKind::Comment,
            Self::Approve { .. } | Self::RequestChanges { .. } => PullRequestActionKind::Review,
            Self::Merge { .. } | Self::MergeWhenReady { .. } => PullRequestActionKind::Merge,
        }
    }

    pub(crate) fn number(&self) -> u64 {
        match self {
            Self::Comment { number, .. }
            | Self::Approve { number, .. }
            | Self::RequestChanges { number, .. }
            | Self::Merge { number, .. }
            | Self::MergeWhenReady { number, .. } => *number,
        }
    }

    pub(crate) fn start_status(&self) -> String {
        match self {
            Self::Comment { .. } => format!("Posting comment on PR #{}", self.number()),
            Self::Approve { .. } => format!("Approving PR #{}", self.number()),
            Self::RequestChanges { .. } => {
                format!("Requesting changes on PR #{}", self.number())
            }
            Self::Merge { .. } => format!("Merging PR #{}", self.number()),
            Self::MergeWhenReady { .. } => {
                format!("Setting PR #{} to merge when ready", self.number())
            }
        }
    }

    pub(crate) fn success_status(&self) -> String {
        match self {
            Self::Comment { .. } => format!("Posted comment on PR #{}", self.number()),
            Self::Approve { .. } => format!("Approved PR #{}", self.number()),
            Self::RequestChanges { .. } => {
                format!("Requested changes on PR #{}", self.number())
            }
            Self::Merge { .. } => format!("Merged PR #{}", self.number()),
            Self::MergeWhenReady { .. } => {
                format!("PR #{} will merge when ready", self.number())
            }
        }
    }

    pub(crate) fn failure_label(&self) -> &'static str {
        match self {
            Self::Comment { .. } => "post pull request comment",
            Self::Approve { .. } => "approve pull request",
            Self::RequestChanges { .. } => "request changes",
            Self::Merge { .. } => "merge pull request",
            Self::MergeWhenReady { .. } => "set pull request to merge when ready",
        }
    }
}
