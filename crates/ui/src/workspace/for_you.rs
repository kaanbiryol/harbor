mod state;

pub(crate) use state::{ForYouItem, ForYouRow, ForYouState, RepositorySignals};

use gpui::{Context, Entity, ScrollStrategy, Window};
use harbor_domain::{
    PullRequest, notifications::NotificationThreadAction,
    pull_request_signals::PullRequestInboxGroup,
};
use harbor_sync::SyncTarget;

use crate::{
    actions::{ConfirmMergePullRequest, OpenApproveCommentDialog},
    workspace::{AppView, MainView, notifications::NotificationInbox},
};

impl AppView {
    pub(in crate::workspace) fn refresh_for_you(&mut self, cx: &mut Context<Self>) {
        if !self.github_api.has_auth() {
            self.show_github_sign_in_required(cx);
            return;
        }

        if self.notification_checks_enabled() {
            self.notification_inbox
                .update(cx, |inbox, cx| inbox.refresh(cx));
        }
        self.account.for_you.load.start();
        self.mark_sync_attempt(SyncTarget::ForYou);
        let github_api = self.github_api_for_request();
        let task = self.spawn_in_session(
            "failed to update the viewer's pull requests",
            async move { github_api.list_viewer_pull_requests().await },
            |view, result, cx| {
                match result {
                    Ok(pull_requests) => {
                        view.account
                            .for_you
                            .install(pull_requests, &view.preferences.value.for_you);
                        view.account.for_you.load.succeed();
                        view.mark_sync_success(SyncTarget::ForYou);
                    }
                    Err(error) => {
                        view.account.for_you.load.fail(error.to_string());
                        view.mark_sync_failure(SyncTarget::ForYou);
                        if view.is_main_view_open(MainView::ForYou) {
                            view.set_status(
                                format!("Failed to load pull requests for you: {error}"),
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            },
            cx,
        );
        self.account.for_you.load_task = Some(task);
        cx.notify();
    }

    pub(in crate::workspace) fn sync_for_you_notifications(
        &mut self,
        inbox: Entity<NotificationInbox>,
        cx: &mut Context<Self>,
    ) {
        let threads = inbox.read(cx).threads().unwrap_or_default();
        if self
            .account
            .for_you
            .set_notifications(threads, &self.preferences.value.for_you)
        {
            cx.notify();
        }
    }

    /// Opens a row and marks its notification as read. A pull request switches to its repository
    /// first so commands and the inbox behind it belong to the pull request on screen.
    pub(in crate::workspace) fn open_for_you_row(&mut self, index: usize, cx: &mut Context<Self>) {
        self.account.for_you.select(index);
        let Some(row) = self.account.for_you.rows().get(index) else {
            return;
        };
        let thread_id = row.notification().map(|thread| thread.id.clone());
        let Some(pull_request) = row.pull_request().cloned() else {
            if let Some(thread_id) = thread_id {
                self.notification_inbox
                    .update(cx, |inbox, cx| inbox.open_thread(&thread_id, cx));
            }
            return;
        };
        if let Some(thread_id) = thread_id {
            self.notification_inbox.update(cx, |inbox, cx| {
                inbox.update_thread(thread_id, NotificationThreadAction::MarkRead, cx);
            });
        }
        self.switch_to_repository_of(&pull_request, cx);
        self.open_pull_request_value(PullRequest::clone(&pull_request), cx);
    }

    pub(in crate::workspace) fn switch_to_repository_of(
        &mut self,
        pull_request: &PullRequest,
        cx: &mut Context<Self>,
    ) {
        if self.repository_state.configured_repo() != Some(&pull_request.repo) {
            self.load_pull_requests(pull_request.repo.clone(), cx);
        }
    }

    pub(in crate::workspace) fn open_approve_comment_dialog(
        &mut self,
        action: &OpenApproveCommentDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_main_view_open(MainView::ForYou) {
            let own = self.account.for_you.selected_row().is_some_and(|row| {
                row.pull_request().is_some() && row.group != PullRequestInboxGroup::NeedsYourReview
            });
            if own {
                self.set_status("You can't approve your own pull request".to_string(), cx);
                return;
            }
            if !self.select_highlighted_for_you_pull_request(cx) {
                return;
            }
        }
        self.update_detail(cx, |detail, cx| {
            detail.open_approve_comment_dialog(action, window, cx);
        });
    }

    pub(in crate::workspace) fn confirm_merge_pull_request(
        &mut self,
        action: &ConfirmMergePullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_main_view_open(MainView::ForYou)
            && !self.select_highlighted_for_you_pull_request(cx)
        {
            return;
        }
        self.update_detail(cx, |detail, cx| {
            detail.confirm_merge_pull_request(action, window, cx);
        });
    }

    /// Points the detail view, which runs the actions on a pull request, at the highlighted
    /// row while the list stays on screen.
    fn select_highlighted_for_you_pull_request(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(pull_request) = self
            .account
            .for_you
            .selected_row()
            .and_then(|row| row.pull_request().cloned())
        else {
            self.set_status("Select a pull request first".to_string(), cx);
            return false;
        };
        self.switch_to_repository_of(&pull_request, cx);
        self.select_pull_request_value(PullRequest::clone(&pull_request), cx);
        true
    }

    /// Moves through the list, taking an open pull request along.
    pub(in crate::workspace) fn step_for_you(&mut self, delta: isize, cx: &mut Context<Self>) {
        let pull_request_open = self.is_pull_request_open();
        let index = if pull_request_open {
            self.account.for_you.pull_request_index_after_step(delta)
        } else {
            self.account.for_you.index_after_step(delta)
        };
        let Some(index) = index else {
            self.set_status("No pull requests to select".to_string(), cx);
            return;
        };
        if pull_request_open {
            self.open_for_you_row(index, cx);
        } else {
            self.account.for_you.select(index);
            cx.notify();
        }
        self.account
            .for_you
            .scroll_selected_into_view(ScrollStrategy::Center);
    }
}
