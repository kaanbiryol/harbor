use gpui::{Context, Window};
use harbor_domain::{PullRequest, pull_request_signals};

use crate::{
    actions::{OpenApproveCommentDialog, OpenRequestChangesCommentDialog},
    gpui_component::{Root, WindowExt},
    pull_request_detail::{
        OpenReviewActionCommentDialog, PullRequestAction, PullRequestDetailCacheKey,
        PullRequestDetailView, ReviewActionCommentTarget,
    },
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn review_action_blocker(
        &self,
        pull_request: &PullRequest,
    ) -> Option<String> {
        pull_request_signals::review_action_blocker(pull_request, self.context.login.as_deref())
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
        if let Some(blocker) = self
            .selected_pull_request()
            .and_then(|pull_request| self.review_action_blocker(pull_request))
        {
            self.set_status(blocker, cx);
            return;
        }
        self.close_transient_ui(cx);
        self.close_workspace_transient_ui(cx);
        self.review_action_comment.open = Some(OpenReviewActionCommentDialog {
            target,
            pull_request,
        });
        // The dialog submits a pending review, so it shows the summary already typed for one.
        let summary = if self.selected.reviews.has_pending_review() {
            self.review_state
                .review_composer_state
                .pending_review_body_input
                .read(cx)
                .value()
        } else {
            Default::default()
        };
        self.review_action_comment.input.update(cx, |input, cx| {
            input.set_value(summary, window, cx);
            input.set_placeholder(target.placeholder(), window, cx);
        });
        self.open_review_action_comment_dialog_window(window, cx);
        self.review_action_comment.input.update(cx, |input, cx| {
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn close_review_action_comment_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.review_action_comment.open = None;
        cx.notify();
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
        // Without a body a pending review sends the summary typed for it, which was cleared here.
        let body = (!body.is_empty() || self.selected.reviews.has_pending_review()).then_some(body);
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
}
