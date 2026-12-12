use crate::gpui_component::{Root, WindowExt};
use gpui::{Context, Window};
use harbor_domain::SubmitPullRequestReviewEvent;
use harbor_domain::{
    MergeMethod, PullRequest, PullRequestRef, PullRequestState,
    pull_request_signals::{
        MergeBlocker, merge_blocker, merge_when_ready_blocker, merge_without_requirements_blocker,
        review_action_blocker,
    },
};

use crate::{
    actions::{
        ApprovePullRequest, DEFAULT_REQUEST_CHANGES_BODY, MergePullRequest,
        MergePullRequestWithMergeCommit, OpenApproveCommentDialog, OpenRequestChangesCommentDialog,
        PullRequestAction, PullRequestActionKind, RebasePullRequest, RequestChanges,
        ToggleMergeRequirementsBypass,
    },
    pull_request_detail::{
        OpenReviewActionCommentDialog, PullRequestDetailCacheKey, PullRequestDetailView,
        PullRequestPatch, ReviewActionCommentTarget,
    },
};

impl PullRequestDetailView {
    pub(crate) fn pull_request_action_request(
        &self,
        action: PullRequestAction,
    ) -> Result<PullRequestActionRequest, String> {
        let Some(pr) = self.selected_pull_request() else {
            return Err("Select a pull request before running a pull request action".into());
        };
        let pull_request = pr.reference();

        match action {
            PullRequestAction::SetDraft { is_draft } => {
                if pr.state != PullRequestState::Open {
                    return Err(format!(
                        "PR #{} must be open to change its draft status",
                        pr.number
                    ));
                }
                if pr.is_draft == is_draft {
                    let stage = if is_draft {
                        "a draft"
                    } else {
                        "ready for review"
                    };
                    return Err(format!("PR #{} is already {stage}", pr.number));
                }
                if pr.node_id.is_empty() {
                    return Err(format!("PR #{} is missing its GitHub ID", pr.number));
                }

                Ok(PullRequestActionRequest::SetDraft {
                    pull_request,
                    pull_request_node_id: pr.node_id.clone(),
                    is_draft,
                    stack_number: pr.stack.as_ref().map(|stack| stack.number),
                })
            }
            PullRequestAction::Comment { body } => {
                let body = body.trim().to_string();
                if body.is_empty() {
                    return Err("Enter a comment before posting".into());
                }

                Ok(PullRequestActionRequest::Comment { pull_request, body })
            }
            PullRequestAction::Approve { body } => {
                if let Some(blocker) = review_action_blocker(pr) {
                    return Err(blocker);
                }

                Ok(PullRequestActionRequest::Approve {
                    pull_request,
                    head_sha: pr.head_sha.clone(),
                    body,
                })
            }
            PullRequestAction::RequestChanges { body } => {
                if let Some(blocker) = review_action_blocker(pr) {
                    return Err(blocker);
                }

                Ok(PullRequestActionRequest::RequestChanges { pull_request, body })
            }
            PullRequestAction::Merge {
                method,
                bypass_requirements,
            } => {
                if pr.stack.is_some() {
                    return Err("Use the stack merge action in the pull request header".into());
                }
                let blocker = if bypass_requirements {
                    merge_without_requirements_blocker(pr)
                } else {
                    match pr.merge_capabilities.queue_state {
                        harbor_domain::MergeQueueState::Unknown => {
                            Some(MergeBlocker::QueueSettingsLoading)
                        }
                        harbor_domain::MergeQueueState::Enabled
                        | harbor_domain::MergeQueueState::Queued => {
                            Some(MergeBlocker::RequiresMergeQueue)
                        }
                        harbor_domain::MergeQueueState::Disabled => merge_blocker(pr),
                    }
                };
                if let Some(blocker) = blocker {
                    return Err(blocker.message(pr.number));
                }

                Ok(PullRequestActionRequest::Merge {
                    pull_request,
                    head_sha: pr.head_sha.clone(),
                    method,
                })
            }
            PullRequestAction::MergeWhenReady => {
                if pr.stack.is_some() {
                    return Err("Use the stack merge action in the pull request header".into());
                }
                if let Some(blocker) = merge_when_ready_blocker(pr) {
                    return Err(blocker.message(pr.number));
                }

                Ok(PullRequestActionRequest::MergeWhenReady {
                    pull_request,
                    pull_request_node_id: pr.node_id.clone(),
                    head_sha: pr.head_sha.clone(),
                })
            }
        }
    }

    /// Returns whether the action started; a refused one says why.
    pub(in crate::pull_request_detail) fn run_pull_request_action(
        &mut self,
        action: PullRequestAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.selected.reviews.has_pending_review() {
            match action {
                PullRequestAction::Approve { body } => {
                    return self.submit_pending_pull_request_review(
                        SubmitPullRequestReviewEvent::Approve,
                        body,
                        window,
                        cx,
                    );
                }
                PullRequestAction::RequestChanges { body } => {
                    return self.submit_pending_pull_request_review(
                        SubmitPullRequestReviewEvent::RequestChanges,
                        body,
                        window,
                        cx,
                    );
                }
                PullRequestAction::Comment { .. }
                | PullRequestAction::Merge { .. }
                | PullRequestAction::MergeWhenReady
                | PullRequestAction::SetDraft { .. } => {}
            }
        }

        if self.action_runtime.pull_request_action_running() {
            self.set_status("A pull request action is already running".to_string(), cx);
            return false;
        }

        let request = match self.pull_request_action_request(action) {
            Ok(request) => request,
            Err(message) => {
                self.report_error(message, cx);
                return false;
            }
        };

        // `pull_request_action_request` already required a selected pull request.
        let Some(detail_key) = self.selected_pull_request_detail_key() else {
            return false;
        };
        self.action_runtime
            .start_pull_request_action(request.kind());
        self.set_status(request.start_status(), cx);
        let github_api = self.github_api_for_request();

        let sent_from = detail_key.clone();
        self.spawn_in_window_for_pull_request(
            detail_key,
            "failed to update pull request action state",
            async move {
                let result = match &request {
                    PullRequestActionRequest::SetDraft {
                        pull_request_node_id,
                        is_draft,
                        ..
                    } => {
                        github_api
                            .set_pull_request_draft(pull_request_node_id, *is_draft)
                            .await
                    }
                    PullRequestActionRequest::Comment { pull_request, body } => {
                        github_api
                            .create_pull_request_comment(pull_request, body)
                            .await
                    }
                    PullRequestActionRequest::Approve {
                        pull_request,
                        head_sha,
                        body,
                    } => {
                        github_api
                            .approve_pull_request(pull_request, head_sha, body.as_deref())
                            .await
                    }
                    PullRequestActionRequest::RequestChanges { pull_request, body } => {
                        github_api
                            .request_pull_request_changes(
                                pull_request,
                                body.as_deref().unwrap_or(DEFAULT_REQUEST_CHANGES_BODY),
                            )
                            .await
                    }
                    PullRequestActionRequest::Merge {
                        pull_request,
                        head_sha,
                        method,
                    } => {
                        github_api
                            .merge_pull_request(pull_request, head_sha, *method)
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
                (request, result)
            },
            move |view, (request, result), is_still_selected, window, cx| match result {
                Ok(()) => {
                    let status = request.success_status();
                    view.action_runtime.finish_pull_request_action();
                    if let PullRequestActionRequest::SetDraft {
                        pull_request,
                        is_draft,
                        stack_number,
                        ..
                    } = &request
                    {
                        view.update_pull_request(
                            pull_request.clone(),
                            PullRequestPatch::DraftStatus(*is_draft),
                            cx,
                        );
                        if view.selected.detail.details_load.is_loading()
                            && view.selected_pull_request().is_some_and(|selected| {
                                selected.repo == pull_request.repo
                                    && selected.number == pull_request.number
                            })
                        {
                            view.refresh_selected_pull_request_metadata_only(cx);
                        }
                        if let Some(stack_number) = stack_number
                            && view.selected_pull_request().is_some_and(|selected| {
                                selected.repo == pull_request.repo
                                    && selected
                                        .stack
                                        .as_ref()
                                        .is_some_and(|stack| stack.number == *stack_number)
                            })
                        {
                            view.selected.detail.stack_load.reset();
                            view.load_selected_pull_request_stack(cx);
                        }
                    }
                    // Auto-merge state comes only with inbox and search rows, so a pull
                    // request opened from elsewhere would still offer to merge when ready.
                    if let PullRequestActionRequest::MergeWhenReady {
                        pull_request,
                        head_sha,
                        ..
                    } = &request
                    {
                        view.update_pull_request(
                            pull_request.clone(),
                            PullRequestPatch::AutoMergeEnabled {
                                head_sha: head_sha.clone(),
                            },
                            cx,
                        );
                    }
                    if is_still_selected
                        && matches!(
                            &request,
                            PullRequestActionRequest::Merge { .. }
                                | PullRequestActionRequest::MergeWhenReady { .. }
                        )
                    {
                        view.selected.merge_bypass_enabled = false;
                    }
                    match &request {
                        PullRequestActionRequest::Comment { .. } if is_still_selected => {
                            view.load_selected_review_data(cx);
                        }
                        PullRequestActionRequest::Approve { .. }
                        | PullRequestActionRequest::RequestChanges { .. }
                            if is_still_selected =>
                        {
                            view.reload_after_review(cx);
                        }
                        // A merged pull request leaves the open inbox, so only its own reload
                        // shows it merged.
                        PullRequestActionRequest::Merge { .. } if is_still_selected => {
                            view.refresh_selected_pull_request_metadata_only(cx);
                            view.reload_pull_request_inbox(cx);
                        }
                        _ => view.reload_pull_request_inbox(cx),
                    }
                    view.set_status(status, cx);
                }
                Err(error) => {
                    let message = format!("Failed to {}: {error}", request.failure_label());
                    view.action_runtime.finish_pull_request_action();
                    view.restore_unposted_text(&request, sent_from, window, cx);
                    view.report_error(message, cx);
                }
            },
            window,
            cx,
        )
        .detach();
        true
    }

    /// Puts text that failed to post back where it was typed, while its pull request is open
    /// and nothing has taken that place since.
    /// `sent_from` is the pull request and head the request was sent from.
    fn restore_unposted_text(
        &mut self,
        request: &PullRequestActionRequest,
        sent_from: PullRequestDetailCacheKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request {
            PullRequestActionRequest::Comment { pull_request, body } => {
                if self.is_open_pull_request(pull_request)
                    && self
                        .overview_comment_input
                        .read(cx)
                        .value()
                        .trim()
                        .is_empty()
                {
                    self.overview_comment_input.update(cx, |input, cx| {
                        input.set_value(body.clone(), window, cx);
                    });
                    self.overview_comment_owner
                        .edited(body, Some(pull_request.clone()));
                }
            }
            PullRequestActionRequest::Approve {
                body: Some(body), ..
            } => self.reopen_review_action_comment_dialog(
                ReviewActionCommentTarget::Approve,
                sent_from,
                body.clone(),
                window,
                cx,
            ),
            PullRequestActionRequest::RequestChanges {
                body: Some(body), ..
            } => self.reopen_review_action_comment_dialog(
                ReviewActionCommentTarget::RequestChanges,
                sent_from,
                body.clone(),
                window,
                cx,
            ),
            _ => {}
        }
    }

    /// Reopens the review dialog with text that failed to post, for the pull request and head
    /// it named, while that pull request is open and no popover of the detail view or dialog
    /// is open. Like any review dialog, it closes the workspace's popovers.
    pub(in crate::pull_request_detail) fn reopen_review_action_comment_dialog(
        &mut self,
        target: ReviewActionCommentTarget,
        opened_for: PullRequestDetailCacheKey,
        body: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_transient_ui()
            || window.has_active_dialog(cx)
            || !self.is_open_pull_request(opened_for.pull_request())
        {
            return;
        }
        self.open_review_action_comment_dialog(target, window, cx);
        // A retry over commits pushed meanwhile then asks first, as the failed approval would.
        if let Some(open) = self.review_action_comment.open.as_mut() {
            open.pull_request = opened_for;
        }
        self.review_action_comment
            .input
            .update(cx, |input, cx| input.set_value(body, window, cx));
    }

    pub(crate) fn approve_pr(
        &mut self,
        _: &ApprovePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(PullRequestAction::Approve { body: None }, window, cx);
    }

    pub(crate) fn request_changes(
        &mut self,
        _: &RequestChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(PullRequestAction::RequestChanges { body: None }, window, cx);
    }

    pub(crate) fn open_approve_comment_dialog(
        &mut self,
        _: &OpenApproveCommentDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_review_action_comment_dialog(ReviewActionCommentTarget::Approve, window, cx);
    }

    pub(crate) fn open_request_changes_comment_dialog(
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

    pub(in crate::pull_request_detail) fn open_review_action_comment_dialog(
        &mut self,
        target: ReviewActionCommentTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pull_request) = self.selected_pull_request_detail_key() else {
            self.report_error("Select a pull request before reviewing".to_string(), cx);
            return;
        };
        self.close_transient_ui(cx);
        self.close_workspace_transient_ui(cx);
        self.review_action_comment.open = Some(OpenReviewActionCommentDialog {
            target,
            pull_request,
        });
        self.review_action_comment.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_placeholder(target.placeholder(), window, cx);
        });
        self.open_review_action_comment_dialog_window(window, cx);
        self.review_action_comment.input.update(cx, |input, cx| {
            input.focus(window, cx);
        });
        self.set_status(format!("Opened {}", target.title().to_lowercase()), cx);
    }

    pub(in crate::pull_request_detail) fn close_review_action_comment_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.review_action_comment.open = None;
        self.set_status("Closed comment dialog".to_string(), cx);
    }

    /// Closes the review dialog where no `Window` is at hand, such as a background sign-out.
    /// The dialog lives in the window's dialog layer, so clearing its state alone would leave
    /// an empty dialog on screen. Nothing can open above the modal dialog, so it is the top one.
    pub(in crate::pull_request_detail) fn dismiss_review_action_comment_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.review_action_comment.open.take().is_none() {
            return;
        }
        let window = self.review_action_comment.window;
        // Deferred because the window is leased while one of its handlers runs.
        cx.defer(move |cx| {
            let closed = window.update(cx, |_, window, cx| {
                if window.root::<Root>().flatten().is_some() {
                    window.close_dialog(cx);
                }
            });
            if let Err(error) = closed {
                tracing::debug!(%error, "review dialog window closed before its dialog");
            }
        });
    }

    pub(in crate::pull_request_detail) fn submit_review_action_comment_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(OpenReviewActionCommentDialog {
            target,
            pull_request: opened_for,
        }) = self.review_action_comment.open.clone()
        else {
            self.set_status("No review action comment to submit".to_string(), cx);
            return;
        };
        let number = opened_for.pull_request().number;
        if !self.is_open_pull_request(opened_for.pull_request()) {
            self.review_action_comment.open = None;
            window.close_dialog(cx);
            self.report_error(
                format!("Did not submit: PR #{number} is no longer open"),
                cx,
            );
            return;
        }
        // The approval names the head, so approve commits pushed meanwhile only when asked again.
        if target == ReviewActionCommentTarget::Approve
            && !self.selected_pull_request_matches(&opened_for)
        {
            if let (Some(current), Some(open)) = (
                self.selected_pull_request_detail_key(),
                self.review_action_comment.open.as_mut(),
            ) {
                open.pull_request = current;
            }
            self.report_error(
                format!(
                    "Did not approve: PR #{number} has new commits since you opened this dialog. Approve again to approve them."
                ),
                cx,
            );
            return;
        }
        let body = self
            .review_action_comment
            .input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if target.requires_body() && body.is_empty() {
            self.set_status(
                "Add a comment before approving with comment".to_string(),
                cx,
            );
            return;
        }

        let body = (!body.is_empty()).then_some(body);
        let action = match target {
            ReviewActionCommentTarget::Approve => PullRequestAction::Approve { body },
            ReviewActionCommentTarget::RequestChanges => PullRequestAction::RequestChanges { body },
        };

        // A refused action keeps the dialog and its text for a retry.
        if self.run_pull_request_action(action, window, cx) {
            self.review_action_comment.open = None;
            self.review_action_comment.input.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
            window.close_dialog(cx);
        }
    }

    pub(in crate::pull_request_detail) fn submit_overview_comment(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = self
            .overview_comment_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if body.is_empty() {
            self.set_status("Enter a comment before posting".to_string(), cx);
            return;
        }
        if let Some(open) = self.selected_pull_request().map(PullRequest::reference)
            && let Err(typed_on) = self.overview_comment_owner.claim(&open)
        {
            self.set_status(
                format!(
                    "This comment was written on {}#{}. Post again to comment on {}#{}.",
                    typed_on.repo.full_name(),
                    typed_on.number,
                    open.repo.full_name(),
                    open.number
                ),
                cx,
            );
            return;
        }

        // A refused comment keeps its text for a retry.
        if self.run_pull_request_action(PullRequestAction::Comment { body }, window, cx) {
            self.clear_overview_comment_input(window, cx);
        }
    }

    pub(crate) fn merge_pr(
        &mut self,
        _: &MergePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(
            PullRequestAction::Merge {
                method: MergeMethod::Squash,
                bypass_requirements: self.selected.merge_bypass_enabled,
            },
            window,
            cx,
        );
    }

    pub(crate) fn merge_pr_with_merge_commit(
        &mut self,
        _: &MergePullRequestWithMergeCommit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(
            PullRequestAction::Merge {
                method: MergeMethod::Merge,
                bypass_requirements: self.selected.merge_bypass_enabled,
            },
            window,
            cx,
        );
    }

    pub(crate) fn rebase_pr(
        &mut self,
        _: &RebasePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_pull_request_action(
            PullRequestAction::Merge {
                method: MergeMethod::Rebase,
                bypass_requirements: self.selected.merge_bypass_enabled,
            },
            window,
            cx,
        );
    }

    pub(crate) fn toggle_merge_requirements_bypass(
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

        self.set_merge_bypass_enabled(!self.selected.merge_bypass_enabled, cx);
    }
}

#[derive(Clone, Debug)]
pub(crate) enum PullRequestActionRequest {
    SetDraft {
        pull_request: PullRequestRef,
        pull_request_node_id: String,
        is_draft: bool,
        stack_number: Option<u64>,
    },
    Comment {
        pull_request: PullRequestRef,
        body: String,
    },
    Approve {
        pull_request: PullRequestRef,
        head_sha: String,
        body: Option<String>,
    },
    RequestChanges {
        pull_request: PullRequestRef,
        /// Text typed in the review dialog; without it GitHub gets the default body.
        body: Option<String>,
    },
    Merge {
        pull_request: PullRequestRef,
        head_sha: String,
        method: MergeMethod,
    },
    MergeWhenReady {
        pull_request: PullRequestRef,
        pull_request_node_id: String,
        head_sha: String,
    },
}

impl PullRequestActionRequest {
    pub(crate) fn kind(&self) -> PullRequestActionKind {
        match self {
            Self::SetDraft { .. } => PullRequestActionKind::SetDraft,
            Self::Comment { .. } => PullRequestActionKind::Comment,
            Self::Approve { .. } | Self::RequestChanges { .. } => PullRequestActionKind::Review,
            Self::Merge { .. } | Self::MergeWhenReady { .. } => PullRequestActionKind::Merge,
        }
    }

    pub(crate) fn number(&self) -> u64 {
        match self {
            Self::SetDraft { pull_request, .. }
            | Self::Comment { pull_request, .. }
            | Self::Approve { pull_request, .. }
            | Self::RequestChanges { pull_request, .. }
            | Self::Merge { pull_request, .. }
            | Self::MergeWhenReady { pull_request, .. } => pull_request.number,
        }
    }

    pub(crate) fn start_status(&self) -> String {
        match self {
            Self::SetDraft { is_draft: true, .. } => {
                format!("Converting PR #{} to draft", self.number())
            }
            Self::SetDraft { .. } => {
                format!("Marking PR #{} ready for review", self.number())
            }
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
            Self::SetDraft { is_draft: true, .. } => {
                format!("PR #{} is now a draft", self.number())
            }
            Self::SetDraft { .. } => format!("PR #{} is ready for review", self.number()),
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
            Self::SetDraft { is_draft: true, .. } => "convert pull request to draft",
            Self::SetDraft { .. } => "mark pull request as ready for review",
            Self::Comment { .. } => "post pull request comment",
            Self::Approve { .. } => "approve pull request",
            Self::RequestChanges { .. } => "request changes",
            Self::Merge { .. } => "merge pull request",
            Self::MergeWhenReady { .. } => "set pull request to merge when ready",
        }
    }
}
