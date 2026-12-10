use crate::pull_request_detail::DetailOverlay;
use std::sync::Arc;

use gpui::{Context, ScrollStrategy, UniformListScrollHandle};
use harbor_domain::{
    MergeQueueState, PullRequest, PullRequestStack, PullRequestState, StackMergeAction,
    StackMergeOutcome,
};

use crate::{
    actions::PullRequestActionKind,
    pull_request_detail::{
        PullRequestDetailEvent, PullRequestDetailView, PullRequestPatch,
        SelectedPullRequestTaskKind,
    },
};

/// A stack and its popover, carried from one member of the stack to the next.
pub(crate) struct StackView {
    stack: Option<Arc<PullRequestStack>>,
    merge_outcome: Option<StackMergeOutcome>,
    expanded: bool,
    scroll: UniformListScrollHandle,
}

impl PullRequestDetailView {
    pub(crate) fn load_selected_pull_request_stack(&mut self, cx: &mut Context<Self>) {
        let Some(pull_request) = self.selected_pull_request() else {
            return;
        };
        let Some(membership) = pull_request.stack.as_ref() else {
            self.selected.detail.stack = None;
            self.selected.detail.stack_load.reset();
            self.selected.detail.stack_merge_outcome = None;
            self.close_overlay(DetailOverlay::Stack);
            return;
        };
        let number = membership.number;
        if self.selected.detail.stack_load.is_loading() {
            return;
        }
        let Some(detail_key) = self.selected_pull_request_detail_key() else {
            return;
        };
        let repository = pull_request.repo.clone();
        let github_api = self.github_api_for_request();
        self.selected.detail.stack_load.start();
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Stack,
            detail_key,
            "failed to update pull request stack",
            async move { github_api.get_pull_request_stack(&repository, number).await },
            move |view, result, cx| {
                if view
                    .selected_pull_request()
                    .and_then(|pull_request| pull_request.stack.as_ref())
                    .map(|membership| membership.number)
                    != Some(number)
                {
                    view.selected.detail.stack_load.reset();
                    view.load_selected_pull_request_stack(cx);
                    return;
                }
                match result {
                    Ok(stack) => {
                        view.selected.detail.stack = Some(Arc::new(stack));
                        view.selected.detail.stack_load.succeed();
                        view.selected.detail.stack_merge_outcome = None;
                        if view.is_overlay_open(DetailOverlay::Stack) {
                            view.reveal_selected_stack_pull_request(ScrollStrategy::Nearest);
                        }
                    }
                    Err(error) => {
                        view.selected.detail.stack = None;
                        view.selected.detail.stack_load.fail(error.to_string());
                    }
                }
            },
            cx,
        );
    }

    pub(super) fn select_stack_pull_request(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        if self.selected_pull_request().is_some_and(|selected| {
            selected.repo == pull_request.repo && selected.number == pull_request.number
        }) {
            self.reveal_selected_stack_pull_request(ScrollStrategy::Nearest);
            cx.notify();
            return;
        }
        cx.emit(PullRequestDetailEvent::SelectStackPullRequest(Box::new(
            pull_request,
        )));
    }

    pub(crate) fn stack_view(&self) -> StackView {
        StackView {
            stack: self.selected.detail.stack.clone(),
            merge_outcome: self.selected.detail.stack_merge_outcome,
            expanded: self.is_overlay_open(DetailOverlay::Stack),
            scroll: self.selected.detail.stack_scroll.clone(),
        }
    }

    /// Carries the stack and its popover over to the newly selected member, which belongs to
    /// the same stack.
    pub(crate) fn restore_stack_view(&mut self, view: StackView, cx: &mut Context<Self>) {
        self.selected.detail.stack = view.stack;
        self.selected.detail.stack_merge_outcome = view.merge_outcome;
        if view.expanded {
            self.open_overlay(DetailOverlay::Stack, cx);
            self.selected.detail.stack_scroll = view.scroll;
            self.reveal_selected_stack_pull_request(ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn reveal_selected_stack_pull_request(
        &self,
        strategy: ScrollStrategy,
    ) {
        let Some(selected) = self.selected_pull_request() else {
            return;
        };
        let Some(stack) = self.selected.detail.stack.as_ref() else {
            return;
        };
        if let Some(index) = stack
            .pull_requests
            .iter()
            .rev()
            .position(|member| member.number == selected.number)
        {
            self.selected
                .detail
                .stack_scroll
                .scroll_to_item(index, strategy);
        }
    }

    pub(in crate::pull_request_detail) fn select_stack_member(
        &mut self,
        number: u64,
        cx: &mut Context<Self>,
    ) {
        if let Some(member) = self
            .selected
            .detail
            .stack
            .as_ref()
            .and_then(|stack| {
                stack
                    .pull_requests
                    .iter()
                    .find(|member| member.number == number)
            })
            .cloned()
        {
            self.select_stack_pull_request(member, cx);
        }
    }

    pub(crate) fn select_stack_down(
        &mut self,
        _: &crate::actions::SelectStackDown,
        _: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.select_adjacent_stack_pull_request(false, cx);
    }

    pub(crate) fn select_stack_up(
        &mut self,
        _: &crate::actions::SelectStackUp,
        _: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.select_adjacent_stack_pull_request(true, cx);
    }

    pub(in crate::pull_request_detail) fn select_adjacent_stack_pull_request(
        &mut self,
        up: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(selected) = self.selected_pull_request() else {
            return;
        };
        let Some(stack) = self.selected.detail.stack.as_ref() else {
            return;
        };
        let Some(position) = stack
            .pull_requests
            .iter()
            .position(|member| member.number == selected.number)
        else {
            return;
        };
        let adjacent = if up {
            position.checked_add(1)
        } else {
            position.checked_sub(1)
        };
        let Some(member) = adjacent
            .and_then(|index| stack.pull_requests.get(index))
            .cloned()
        else {
            return;
        };
        self.select_stack_pull_request(member, cx);
    }

    pub(super) fn stack_merge_outcome(&self) -> Option<StackMergeOutcome> {
        self.selected.detail.stack_merge_outcome.or_else(|| {
            let stack = self.selected.detail.stack.as_deref()?;
            match stack.top_open_pull_request() {
                Some(top) if top.merge_capabilities.queue_state == MergeQueueState::Queued => {
                    Some(StackMergeOutcome::Enqueued)
                }
                None if !stack.pull_requests.is_empty()
                    && stack
                        .pull_requests
                        .iter()
                        .all(|member| member.state == PullRequestState::Merged) =>
                {
                    Some(StackMergeOutcome::Merged)
                }
                _ => None,
            }
        })
    }

    pub(super) fn merge_queue_removal_target(&self) -> Option<&PullRequest> {
        let selected = self.selected_pull_request()?;
        let is_queued = |pull_request: &PullRequest| {
            pull_request.state == PullRequestState::Open
                && pull_request.merge_capabilities.queue_state == MergeQueueState::Queued
        };
        let target = if let Some(membership) = selected.stack.as_ref() {
            let stack = self
                .selected
                .detail
                .stack
                .as_deref()
                .filter(|stack| stack.number == membership.number)?;
            if self.selected.detail.stack_merge_outcome != Some(StackMergeOutcome::Enqueued)
                && !is_queued(selected)
                && !stack.pull_requests.iter().any(is_queued)
            {
                return None;
            }
            // Removing the lowest queued member also removes the entries above it.
            stack
                .pull_requests
                .iter()
                .find(|member| member.state == PullRequestState::Open)?
        } else {
            is_queued(selected).then_some(selected)?
        };
        (!target.node_id.is_empty()).then_some(target)
    }

    pub(super) fn remove_from_merge_queue(&mut self, cx: &mut Context<Self>) {
        if self.action_runtime.pull_request_action_running()
            || self.selected.detail.stack_load.is_loading()
        {
            return;
        }
        let Some(target) = self.merge_queue_removal_target() else {
            return;
        };
        let pull_request = target.reference();
        let node_id = target.node_id.clone();
        let head_sha = target.head_sha.clone();
        let stack = self
            .selected_pull_request()
            .filter(|selected| selected.stack.is_some())
            .and(self.selected.detail.stack.clone());
        let subject = match &stack {
            Some(stack) => format!("stack #{}", stack.number),
            None => format!("PR #{}", pull_request.number),
        };
        let github_api = self.github_api_for_request();
        self.action_runtime
            .start_pull_request_action(PullRequestActionKind::Merge);
        self.set_status(format!("Removing {subject} from the merge queue…"), cx);
        self.spawn_in_session(
            "failed to update merge queue state",
            async move { github_api.dequeue_pull_request(&node_id).await },
            move |view, result, cx| {
                view.action_runtime.finish_pull_request_action();
                if let Err(error) = result {
                    view.report_error(
                        format!("Failed to remove {subject} from the merge queue: {error}"),
                        cx,
                    );
                    return;
                }
                if let Some(stack) = stack {
                    if view.selected_pull_request().is_some_and(|selected| {
                        selected.repo == pull_request.repo
                            && selected
                                .stack
                                .as_ref()
                                .is_some_and(|membership| membership.number == stack.number)
                    }) {
                        view.selected.detail.stack_merge_outcome = None;
                        view.selected.detail.stack = None;
                        view.selected.detail.stack_load.reset();
                        view.load_selected_pull_request_stack(cx);
                    }
                    cx.emit(PullRequestDetailEvent::StackQueueChanged {
                        repository: pull_request.repo,
                        stack,
                        queued: false,
                    });
                } else {
                    view.update_pull_request(
                        pull_request,
                        PullRequestPatch::Dequeued { head_sha },
                        cx,
                    );
                }
                view.reload_pull_request_inbox(cx);
                view.set_status(format!("Removed {subject} from the merge queue"), cx);
            },
            cx,
        )
        .detach();
    }

    pub(crate) fn run_stack_merge(&mut self, cx: &mut Context<Self>) {
        if self.action_runtime.pull_request_action_running()
            || !self.selected.detail.stack_load.is_loaded()
            || self.stack_merge_outcome().is_some()
        {
            return;
        }
        let Some(stack) = self.selected.detail.stack.as_ref() else {
            return;
        };
        if let Some(blocker) = stack.merge_blocker() {
            self.report_error(blocker, cx);
            return;
        }
        let Some(top) = stack.top_open_pull_request() else {
            return;
        };
        let pull_request = top.reference();
        let repository = pull_request.repo.clone();
        let stack = stack.clone();
        let head_sha = top.head_sha.clone();
        let stack_number = stack.number;
        let action = if stack.uses_merge_queue() {
            StackMergeAction::Enqueue
        } else {
            StackMergeAction::Merge(harbor_domain::MergeMethod::Squash)
        };
        let github_api = self.github_api_for_request();
        self.action_runtime
            .start_pull_request_action(PullRequestActionKind::Merge);
        self.set_status(
            match action {
                StackMergeAction::Enqueue => format!("Queueing stack #{stack_number}…"),
                StackMergeAction::Merge(_) => format!("Merging stack #{stack_number}…"),
            },
            cx,
        );
        self.spawn_in_session(
            "failed to update stack merge state",
            async move {
                github_api
                    .merge_pull_request_stack(&pull_request, &head_sha, action)
                    .await
            },
            move |view, result, cx| {
                match result {
                    Ok(outcome) => {
                        view.action_runtime.finish_pull_request_action();
                        if view.selected_pull_request().is_some_and(|selected| {
                            selected.repo == repository
                                && selected
                                    .stack
                                    .as_ref()
                                    .is_some_and(|stack| stack.number == stack_number)
                        }) {
                            view.selected.detail.stack_merge_outcome = Some(outcome);
                            if view.selected.detail.stack_load.is_loading() {
                                // Replace a request that could have read the stack before the merge.
                                view.selected.detail.stack_load.reset();
                                view.load_selected_pull_request_stack(cx);
                            }
                        }
                        if outcome == StackMergeOutcome::Enqueued {
                            cx.emit(PullRequestDetailEvent::StackQueueChanged {
                                repository,
                                stack,
                                queued: true,
                            });
                        }
                        view.reload_pull_request_inbox(cx);
                        view.set_status(
                            match outcome {
                                StackMergeOutcome::Merged => {
                                    format!("Merged stack #{stack_number}")
                                }
                                StackMergeOutcome::Enqueued => {
                                    format!("Stack #{stack_number} entered the merge queue")
                                }
                            },
                            cx,
                        );
                    }
                    Err(error) => {
                        let message = format!("Stack #{stack_number}: {error}");
                        view.action_runtime.finish_pull_request_action();
                        view.report_error(message, cx);
                    }
                }
                view.refresh_selected_pull_request_metadata_only(cx);
            },
            cx,
        )
        .detach();
    }
}
