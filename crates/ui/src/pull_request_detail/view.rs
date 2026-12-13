use std::{collections::HashSet, future::Future, path::PathBuf, sync::Arc};

use crate::gpui_component::input::{InputState, TextareaState};
use gpui::{
    AppContext, Context, EventEmitter, ListAlignment, ListOffset, ListState, Subscription, Task,
    UniformListScrollHandle, Window, px,
};
use harbor_domain::{
    ChecksSummary, Label, MergeQueueState, PullRequest, PullRequestPerson, PullRequestRef,
    PullRequestStack, RepoId, checks::CheckRunFilter, preferences::AppPreferences,
};
use harbor_github::GitHubApi;
use harbor_storage::AccountCache;
use harbor_sync::SyncTarget;

use crate::{
    actions::PanelTab,
    pull_request_detail::{PullRequestMetadataField, panels::DiffListItem},
};

use super::{
    ReviewActionCommentDialogState, ReviewComposerState, ReviewRuntimeState,
    cache::{PullRequestDetailCache, PullRequestDetailCacheKey},
    changed_files::ChangedFileTreeCache,
    diff_display::DiffDisplayState,
    render::{DetailRegions, HeaderCopyFeedback},
    repository_actions::RepositoryActionsUiState,
    state::{
        ActionRuntimeState, DetailTasks, DraftOwner, OverviewUiState, PanelListState,
        PullRequestEditorState, SelectedPullRequestState,
    },
    workflow_logs::WorkflowLogPanelState,
};
use crate::async_updates::{self, SessionEntity};

const DIFF_LIST_OVERDRAW: f32 = 240.0;
const PANEL_LIST_OVERDRAW: f32 = 160.0;
const OVERVIEW_LIST_OVERDRAW: f32 = 64.0;

/// The open pull request: its header, tabs and panels, and everything loaded for it.
/// Lives in its own entity so working in it does not rerender the inbox, and the workspace
/// only hears about it through [`PullRequestDetailEvent`].
pub(crate) struct PullRequestDetailView {
    pub(super) github_api: Arc<dyn GitHubApi>,
    pub(super) context: DetailContext,
    pub(super) account: DetailAccount,
    pub(super) workflow_log_panel: WorkflowLogPanelState,
    pub(super) diff_display: DiffDisplayState,
    pub(super) tasks: DetailTasks,
    pub(super) repository_actions_state: RepositoryActionsUiState,
    pub(super) review_state: ReviewRuntimeState,
    pub(super) file_list_scroll: UniformListScrollHandle,
    pub(super) diff_list_state: ListState,
    pub(super) diff_list_items: Arc<[DiffListItem]>,
    pub(super) selected: SelectedPullRequestState,
    pub(super) overview_state: OverviewUiState,
    pub(super) panel_list_state: PanelListState,
    pub(super) regions: Option<DetailRegions>,
    // Owned rather than an inbox row index, so refreshing or paging the inbox never changes
    // which pull request is open, and pull requests outside the inbox need no fake rows.
    pull_request: Option<PullRequest>,
    pub(super) active_tab: PanelTab,
    pub(super) review_action_comment: ReviewActionCommentDialogState,
    pub(super) overview_comment_input: gpui::Entity<TextareaState>,
    pub(super) overview_comment_owner: DraftOwner,
    pub(super) pull_request_editor: PullRequestEditorState,
    pub(super) action_runtime: ActionRuntimeState,
    pub(super) header_copy: HeaderCopyFeedback,
    /// Popovers inside the pull request view; the workspace closes them with its own.
    pub(super) overlay: Option<DetailOverlay>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DetailOverlay {
    Stack,
    FileFilters,
}

/// The session, account and repository the view works in. The workspace owns these and
/// replaces the whole value whenever one of them changes.
#[derive(Default)]
pub(crate) struct DetailContext {
    pub(crate) auth_generation: u64,
    pub(crate) login: Option<String>,
    pub(crate) preferences: AppPreferences,
    pub(crate) configured_repo: Option<RepoId>,
    pub(crate) local_path: Option<PathBuf>,
    pub(crate) cache_store: Option<AccountCache>,
}

/// Caches that belong to the signed-in account and are dropped on sign-out.
#[derive(Default)]
pub(crate) struct DetailAccount {
    pub(crate) detail_cache: PullRequestDetailCache,
    pub(crate) changed_file_cache: ChangedFileTreeCache,
}

/// One change to a pull request, as data so the workspace can apply it to its inbox row.
pub(crate) enum PullRequestPatch {
    Replace(Box<PullRequest>),
    Body(Option<String>),
    ChecksSummary(ChecksSummary),
    UnresolvedThreads(usize),
    DraftStatus(bool),
    Dequeued {
        head_sha: String,
    },
    AutoMergeEnabled {
        head_sha: String,
    },
    AddMetadata {
        field: PullRequestMetadataField,
        value: String,
    },
}

impl PullRequestPatch {
    pub(crate) fn apply(&self, pull_request: &mut PullRequest) {
        match self {
            Self::Replace(replacement) => *pull_request = replacement.as_ref().clone(),
            Self::Body(body) => pull_request.body = body.clone(),
            Self::ChecksSummary(summary) => pull_request.checks_summary = *summary,
            Self::UnresolvedThreads(count) => pull_request.unresolved_threads = *count,
            Self::DraftStatus(is_draft) => pull_request.is_draft = *is_draft,
            Self::Dequeued { head_sha } => {
                if pull_request.head_sha == *head_sha
                    && pull_request.merge_capabilities.queue_state == MergeQueueState::Queued
                {
                    pull_request.merge_capabilities.queue_state = MergeQueueState::Enabled;
                }
            }
            Self::AutoMergeEnabled { head_sha } => {
                if pull_request.head_sha == *head_sha {
                    pull_request.merge_capabilities.auto_merge_enabled = true;
                }
            }
            Self::AddMetadata { field, value } => match field {
                PullRequestMetadataField::Reviewer => {
                    pull_request.requested_reviewers.push(PullRequestPerson {
                        login: value.clone(),
                        avatar_url: None,
                    });
                }
                PullRequestMetadataField::Assignee => {
                    pull_request.assignees.push(PullRequestPerson {
                        login: value.clone(),
                        avatar_url: None,
                    });
                }
                PullRequestMetadataField::Label => {
                    pull_request.labels.push(Label {
                        name: value.clone(),
                        color: None,
                    });
                }
            },
        }
    }
}

pub(crate) enum PullRequestDetailEvent {
    Status(String),
    Error(String),
    CacheFailed(String),
    /// A pull request changed; the workspace applies the same change to its inbox row.
    PullRequestUpdated {
        pull_request: PullRequestRef,
        patch: PullRequestPatch,
    },
    SyncSucceeded(SyncTarget),
    SyncFailed(SyncTarget),
    /// Something changed on GitHub that the inbox rows may not show yet.
    InboxStale,
    ReloadInbox,
    StackQueueChanged {
        repository: RepoId,
        stack: Arc<PullRequestStack>,
        queued: bool,
    },
    /// Open a member of the pull request's stack, keeping the stack popover open.
    SelectStackPullRequest(Box<PullRequest>),
    /// Open a link, as an inbox row when it is a loaded pull request.
    OpenLink(String),
    /// Everything scoped to the open pull request was dropped, so its sync history goes too.
    SelectionReset,
    /// The view needs GitHub access the workspace does not have.
    SignInRequired,
    /// The view opened a popover or dialog, so the workspace closes its own.
    TransientUiOpened,
}

impl EventEmitter<PullRequestDetailEvent> for PullRequestDetailView {}

impl PullRequestDetailView {
    pub(crate) fn new(
        github_api: Arc<dyn GitHubApi>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let textarea = |rows: (usize, usize),
                        placeholder: &'static str,
                        window: &mut Window,
                        cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(rows.0, rows.1)
                    .placeholder(placeholder)
                    .clean_on_escape()
            })
        };
        let review_comment_input = textarea((3, 8), "Leave a comment", window, cx);
        let review_thread_reply_input = textarea((2, 5), "Reply to thread", window, cx);
        let review_comment_edit_input = textarea((2, 6), "Edit comment", window, cx);
        let pending_review_body_input = textarea((2, 6), "Review summary", window, cx);
        let review_action_comment_input = textarea((3, 8), "Review comment", window, cx);
        let overview_comment_input = textarea((1, 12), "Leave a comment…", window, cx);
        let pull_request_description_input =
            textarea((3, 24), "Pull request description", window, cx);
        let metadata_input =
            |field: PullRequestMetadataField, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(field.input_placeholder())
                        .clean_on_escape()
                })
            };
        let pull_request_reviewer_input =
            metadata_input(PullRequestMetadataField::Reviewer, window, cx);
        let pull_request_assignee_input =
            metadata_input(PullRequestMetadataField::Assignee, window, cx);
        let pull_request_label_input = metadata_input(PullRequestMetadataField::Label, window, cx);
        let log_search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search logs…")
                .clean_on_escape()
        });

        let subscriptions = vec![
            cx.subscribe_in(&review_comment_input, window, Self::on_review_input_event),
            cx.subscribe_in(
                &review_thread_reply_input,
                window,
                Self::on_review_input_event,
            ),
            cx.subscribe_in(
                &review_comment_edit_input,
                window,
                Self::on_review_input_event,
            ),
            cx.subscribe_in(
                &pending_review_body_input,
                window,
                Self::on_review_input_event,
            ),
            cx.subscribe_in(
                &review_action_comment_input,
                window,
                Self::on_review_action_comment_input_event,
            ),
            cx.subscribe_in(
                &overview_comment_input,
                window,
                Self::on_overview_comment_input_event,
            ),
            cx.subscribe_in(
                &pull_request_description_input,
                window,
                Self::on_description_input_event,
            ),
            cx.subscribe_in(
                &pull_request_reviewer_input,
                window,
                Self::on_pull_request_metadata_input_event,
            ),
            cx.subscribe_in(
                &pull_request_assignee_input,
                window,
                Self::on_pull_request_metadata_input_event,
            ),
            cx.subscribe_in(
                &pull_request_label_input,
                window,
                Self::on_pull_request_metadata_input_event,
            ),
        ];

        Self {
            github_api,
            context: DetailContext::default(),
            account: DetailAccount::default(),
            workflow_log_panel: WorkflowLogPanelState::new(log_search),
            diff_display: DiffDisplayState::default(),
            tasks: DetailTasks::default(),
            repository_actions_state: RepositoryActionsUiState::new(),
            review_state: ReviewRuntimeState::new(ReviewComposerState::new(
                review_comment_input,
                review_thread_reply_input,
                review_comment_edit_input,
                pending_review_body_input,
            )),
            file_list_scroll: UniformListScrollHandle::new(),
            diff_list_state: ListState::new(0, ListAlignment::Top, px(DIFF_LIST_OVERDRAW)),
            diff_list_items: Arc::from([]),
            selected: SelectedPullRequestState::default(),
            overview_state: OverviewUiState::new(ListState::new(
                0,
                ListAlignment::Top,
                px(OVERVIEW_LIST_OVERDRAW),
            )),
            panel_list_state: PanelListState::new(
                ListState::new(0, ListAlignment::Top, px(PANEL_LIST_OVERDRAW)),
                ListState::new(0, ListAlignment::Top, px(PANEL_LIST_OVERDRAW)),
                ListState::new(0, ListAlignment::Top, px(PANEL_LIST_OVERDRAW)),
                ListState::new(0, ListAlignment::Top, px(PANEL_LIST_OVERDRAW)),
            ),
            regions: None,
            pull_request: None,
            active_tab: PanelTab::Overview,
            review_action_comment: ReviewActionCommentDialogState {
                open: None,
                input: review_action_comment_input,
                window: window.window_handle(),
            },
            overview_comment_input,
            overview_comment_owner: DraftOwner::default(),
            pull_request_editor: PullRequestEditorState {
                description_input: pull_request_description_input,
                reviewer_input: pull_request_reviewer_input,
                assignee_input: pull_request_assignee_input,
                label_input: pull_request_label_input,
                metadata_options: Default::default(),
                description_edit: None,
            },
            action_runtime: ActionRuntimeState::default(),
            header_copy: Default::default(),
            overlay: None,
            _subscriptions: subscriptions,
        }
    }

    pub(in crate::pull_request_detail) fn set_status(
        &mut self,
        status: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        cx.emit(PullRequestDetailEvent::Status(status.into()));
        cx.notify();
    }

    pub(crate) fn report_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(PullRequestDetailEvent::Error(message.into()));
        cx.notify();
    }

    pub(crate) fn set_context(&mut self, context: DetailContext, cx: &mut Context<Self>) {
        self.context = context;
        cx.notify();
    }

    pub(crate) fn selected_pull_request(&self) -> Option<&PullRequest> {
        self.pull_request.as_ref()
    }

    /// Points the view at `pull_request` without loading or clearing anything.
    pub(crate) fn set_pull_request(&mut self, pull_request: Option<PullRequest>) {
        self.pull_request = pull_request;
    }

    /// Takes a refreshed inbox row for the open pull request without losing what only the
    /// detail load fetched.
    pub(crate) fn keep_pull_request(&mut self, pull_request: Option<PullRequest>) {
        let current = self.pull_request.take();
        self.pull_request = pull_request.map(|mut row| {
            if let Some(current) = current.filter(|current| {
                current.reference() == row.reference() && current.head_sha == row.head_sha
            }) {
                row.fill_detail_fields_from(current);
            }
            row
        });
    }

    pub(crate) fn active_tab(&self) -> PanelTab {
        self.active_tab
    }

    /// Returns to the overview tab without loading its data.
    pub(crate) fn show_overview_tab(&mut self) {
        self.active_tab = PanelTab::Overview;
    }

    #[cfg(test)]
    pub(crate) fn set_active_tab_for_test(&mut self, tab: PanelTab) {
        self.active_tab = tab;
    }

    #[cfg(test)]
    pub(crate) fn selected_for_test(&self) -> &SelectedPullRequestState {
        &self.selected
    }

    #[cfg(test)]
    pub(crate) fn selected_mut_for_test(&mut self) -> &mut SelectedPullRequestState {
        &mut self.selected
    }

    #[cfg(test)]
    pub(crate) fn account_for_test(&self) -> &DetailAccount {
        &self.account
    }

    #[cfg(test)]
    pub(crate) fn account_mut_for_test(&mut self) -> &mut DetailAccount {
        &mut self.account
    }

    #[cfg(test)]
    pub(crate) fn workflow_log_panel_for_test(&self) -> &WorkflowLogPanelState {
        &self.workflow_log_panel
    }

    #[cfg(test)]
    pub(crate) fn diff_display_for_test(&self) -> &DiffDisplayState {
        &self.diff_display
    }

    #[cfg(test)]
    pub(crate) fn diff_display_mut_for_test(&mut self) -> &mut DiffDisplayState {
        &mut self.diff_display
    }

    #[cfg(test)]
    pub(crate) fn review_state_for_test(&self) -> &ReviewRuntimeState {
        &self.review_state
    }

    #[cfg(test)]
    pub(crate) fn review_state_mut_for_test(&mut self) -> &mut ReviewRuntimeState {
        &mut self.review_state
    }

    #[cfg(test)]
    pub(crate) fn repository_actions_state_mut_for_test(
        &mut self,
    ) -> &mut RepositoryActionsUiState {
        &mut self.repository_actions_state
    }

    #[cfg(test)]
    pub(crate) fn diff_list_state_for_test(&self) -> &ListState {
        &self.diff_list_state
    }

    #[cfg(test)]
    pub(crate) fn diff_list_items_for_test(&self) -> &Arc<[DiffListItem]> {
        &self.diff_list_items
    }

    #[cfg(test)]
    pub(crate) fn action_runtime_for_test(&self) -> &ActionRuntimeState {
        &self.action_runtime
    }

    #[cfg(test)]
    pub(crate) fn header_copy_for_test(&self) -> &HeaderCopyFeedback {
        &self.header_copy
    }

    /// Applies `patch` to the pull request here, when it is still the open one, and in the
    /// workspace's inbox row.
    pub(in crate::pull_request_detail) fn update_pull_request(
        &mut self,
        pull_request: PullRequestRef,
        patch: PullRequestPatch,
        cx: &mut Context<Self>,
    ) {
        if let Some(selected) = self
            .pull_request
            .as_mut()
            .filter(|selected| pull_request.refers_to(selected))
        {
            patch.apply(selected);
        }
        cx.emit(PullRequestDetailEvent::PullRequestUpdated {
            pull_request,
            patch,
        });
    }

    pub(crate) fn update_selected_pull_request(
        &mut self,
        patch: PullRequestPatch,
        cx: &mut Context<Self>,
    ) {
        let Some(pull_request) = self.selected_pull_request().map(PullRequest::reference) else {
            return;
        };
        self.update_pull_request(pull_request, patch, cx);
    }

    /// Shows `pull_request`, from the detail cache when it has it and loaded fresh
    /// otherwise.
    pub(crate) fn show_pull_request(&mut self, pull_request: PullRequest, cx: &mut Context<Self>) {
        self.overview_state.cache_current_content();
        self.selected.reset();
        self.set_pull_request(Some(pull_request));
        self.active_tab = PanelTab::Overview;
        if !self.restore_selected_pull_request_detail_snapshot(cx) {
            self.load_selected_pull_request(cx);
        }
        cx.notify();
    }

    pub(crate) fn load_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.selected.detail.details_load.should_load()
            || self.selected.detail.files_load.should_load()
        {
            self.load_selected_pull_request(cx);
        }
    }

    /// Forgets the Actions tab's runs when the workspace moves to another repository.
    pub(crate) fn reset_repository_actions(&mut self, repository: RepoId, same_repository: bool) {
        self.repository_actions_state
            .reset_for_repository(repository);
        if !same_repository {
            self.tasks.cancel_repository_actions_tasks();
            self.panel_list_state
                .action_workflows
                .scroll_to(ListOffset::default());
            self.panel_list_state
                .action_runs
                .scroll_to(ListOffset::default());
        }
    }

    pub(in crate::pull_request_detail) fn mark_sync_success(
        &mut self,
        target: SyncTarget,
        cx: &mut Context<Self>,
    ) {
        cx.emit(PullRequestDetailEvent::SyncSucceeded(target));
    }

    pub(in crate::pull_request_detail) fn mark_sync_failure(
        &mut self,
        target: SyncTarget,
        cx: &mut Context<Self>,
    ) {
        cx.emit(PullRequestDetailEvent::SyncFailed(target));
    }

    pub(in crate::pull_request_detail) fn reload_pull_request_inbox(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        cx.emit(PullRequestDetailEvent::ReloadInbox);
    }

    pub(in crate::pull_request_detail) fn report_cache_error(
        &mut self,
        error: Option<harbor_storage::StorageError>,
        cx: &mut Context<Self>,
    ) {
        if let Some(error) = error {
            cx.emit(PullRequestDetailEvent::CacheFailed(error.to_string()));
        }
    }

    pub(in crate::pull_request_detail) fn set_merge_bypass_enabled(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        self.selected.merge_bypass_enabled = enabled;
        self.set_status(
            if enabled {
                "Merge requirement bypass enabled"
            } else {
                "Merge requirement bypass disabled"
            },
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn expanded_check_groups(&self) -> &HashSet<String> {
        &self.selected.checks.expanded_groups
    }

    pub(in crate::pull_request_detail) fn checks_filter(&self) -> CheckRunFilter {
        self.selected.checks.filter
    }

    pub(in crate::pull_request_detail) fn set_checks_filter(
        &mut self,
        filter: CheckRunFilter,
        cx: &mut Context<Self>,
    ) {
        let filter = self.selected.checks.toggle_filter(filter);
        self.panel_list_state
            .checks
            .scroll_to(ListOffset::default());
        self.set_status(filter.status_message(), cx);
    }

    pub(in crate::pull_request_detail) fn toggle_check_group(
        &mut self,
        group_name: String,
        cx: &mut Context<Self>,
    ) {
        let status = if self.selected.checks.toggle_group(&group_name) {
            format!("Expanded {group_name} checks")
        } else {
            format!("Collapsed {group_name} checks")
        };
        self.set_status(status, cx);
    }

    pub(in crate::pull_request_detail) fn github_api_for_request(&self) -> Arc<dyn GitHubApi> {
        async_updates::github_api_for_request(&self.github_api)
    }

    pub(in crate::pull_request_detail) fn cache_store(&self) -> Option<AccountCache> {
        self.context.cache_store.clone()
    }

    pub(in crate::pull_request_detail) fn current_repository(&self) -> Option<&RepoId> {
        self.context.configured_repo.as_ref().or_else(|| {
            self.selected_pull_request()
                .map(|pull_request| &pull_request.repo)
        })
    }

    pub(in crate::pull_request_detail) fn current_repository_local_path(&self) -> Option<&PathBuf> {
        self.context.local_path.as_ref()
    }

    pub(crate) fn is_overlay_open(&self, overlay: DetailOverlay) -> bool {
        self.overlay == Some(overlay)
    }

    /// Opens `overlay` after closing every other transient surface.
    pub(crate) fn open_overlay(&mut self, overlay: DetailOverlay, cx: &mut Context<Self>) {
        self.close_transient_ui(cx);
        self.close_workspace_transient_ui(cx);
        self.overlay = Some(overlay);
    }

    pub(in crate::pull_request_detail) fn close_overlay(&mut self, overlay: DetailOverlay) {
        if self.is_overlay_open(overlay) {
            self.overlay = None;
        }
    }

    pub(in crate::pull_request_detail) fn set_overlay_open(
        &mut self,
        overlay: DetailOverlay,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.open_overlay(overlay, cx);
        } else {
            self.close_overlay(overlay);
        }
    }

    /// Returns whether `overlay` is open after toggling.
    pub(in crate::pull_request_detail) fn toggle_overlay(
        &mut self,
        overlay: DetailOverlay,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = !self.is_overlay_open(overlay);
        self.set_overlay_open(overlay, open, cx);
        open
    }

    pub(in crate::pull_request_detail) fn mark_active_inbox_stale(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        cx.emit(PullRequestDetailEvent::InboxStale);
    }

    pub(in crate::pull_request_detail) fn spawn_in_session<T: Send + 'static>(
        &self,
        context: &'static str,
        work: impl Future<Output = T> + Send + 'static,
        apply: impl FnOnce(&mut PullRequestDetailView, T, &mut Context<PullRequestDetailView>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        async_updates::spawn_in_session(self, context, work, apply, cx)
    }

    /// Runs `work` for the pull request `detail_key` names, then tells `apply` whether that
    /// pull request, at that head commit, is still the open one. When it is not, `apply`
    /// must leave `self.selected` alone, since it now holds another pull request.
    pub(in crate::pull_request_detail) fn spawn_for_pull_request<T: Send + 'static>(
        &self,
        detail_key: PullRequestDetailCacheKey,
        context: &'static str,
        work: impl Future<Output = T> + Send + 'static,
        apply: impl FnOnce(&mut PullRequestDetailView, T, bool, &mut Context<PullRequestDetailView>)
        + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        self.spawn_in_session(
            context,
            work,
            move |view, output, cx| {
                let is_still_selected = view.selected_pull_request_matches(&detail_key);
                apply(view, output, is_still_selected, cx);
            },
            cx,
        )
    }

    /// `spawn_for_pull_request` for results that need the window, such as ones that reset an
    /// input.
    pub(in crate::pull_request_detail) fn spawn_in_window_for_pull_request<T: Send + 'static>(
        &self,
        detail_key: PullRequestDetailCacheKey,
        context: &'static str,
        work: impl Future<Output = T> + Send + 'static,
        apply: impl FnOnce(
            &mut PullRequestDetailView,
            T,
            bool,
            &mut Window,
            &mut Context<PullRequestDetailView>,
        ) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        async_updates::spawn_in_window_session(
            self,
            context,
            work,
            move |view, output, window, cx| {
                let is_still_selected = view.selected_pull_request_matches(&detail_key);
                apply(view, output, is_still_selected, window, cx);
            },
            window,
            cx,
        )
    }

    pub(crate) fn has_transient_ui(&self) -> bool {
        self.overlay.is_some() || self.review_action_comment.open.is_some()
    }

    pub(crate) fn close_transient_ui(&mut self, cx: &mut Context<Self>) {
        if self.has_transient_ui() {
            self.overlay = None;
            self.review_action_comment.open = None;
            cx.notify();
        }
    }

    /// Tells the workspace to close its popovers, since only one may be open at a time.
    pub(in crate::pull_request_detail) fn close_workspace_transient_ui(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        cx.emit(PullRequestDetailEvent::TransientUiOpened);
    }
}

impl SessionEntity for PullRequestDetailView {
    fn session_generation(&self) -> u64 {
        self.context.auth_generation
    }
}

#[cfg(test)]
mod tests {
    use harbor_domain::MergeQueueState;

    use super::PullRequestPatch;
    use crate::test_fixtures::pull_request;

    #[test]
    fn dequeue_applies_only_to_the_queued_head() {
        let mut queued = pull_request();
        queued.merge_capabilities.queue_state = MergeQueueState::Queued;
        let patch = PullRequestPatch::Dequeued {
            head_sha: queued.head_sha.clone(),
        };

        let mut same_head = queued.clone();
        patch.apply(&mut same_head);
        assert_eq!(
            same_head.merge_capabilities.queue_state,
            MergeQueueState::Enabled
        );

        let mut new_head = queued;
        new_head.head_sha = "new-head".to_string();
        patch.apply(&mut new_head);
        assert_eq!(
            new_head.merge_capabilities.queue_state,
            MergeQueueState::Queued
        );

        let mut queue_disabled = pull_request();
        queue_disabled.merge_capabilities.queue_state = MergeQueueState::Disabled;
        patch.apply(&mut queue_disabled);
        assert_eq!(
            queue_disabled.merge_capabilities.queue_state,
            MergeQueueState::Disabled
        );
    }

    #[test]
    fn auto_merge_is_enabled_only_on_the_head_it_was_set_for() {
        let opened = pull_request();
        let patch = PullRequestPatch::AutoMergeEnabled {
            head_sha: opened.head_sha.clone(),
        };

        let mut same_head = opened.clone();
        patch.apply(&mut same_head);
        assert!(same_head.merge_capabilities.auto_merge_enabled);

        let mut new_head = opened;
        new_head.head_sha = "new-head".to_string();
        patch.apply(&mut new_head);
        assert!(!new_head.merge_capabilities.auto_merge_enabled);
    }
}
