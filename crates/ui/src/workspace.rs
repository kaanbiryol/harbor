pub(crate) mod async_updates;
mod auth;
mod cache;
mod changed_files;
mod command_palette;
mod commands;
pub(crate) mod diff_display;
mod inbox;
mod initialization;
#[cfg(test)]
mod integration_tests;
mod notifications;
mod overlay;
mod pull_request_detail;
mod render;
mod repository;
mod reviews;
mod settings;
mod stacks;
mod state;
mod state_reset;
mod status;
mod switchers;
mod sync_loop;
#[cfg(test)]
pub(crate) mod test_support;
mod workflow_logs;

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use crate::gpui_component::{command::CommandState, input::TextareaState};
use gpui::{
    Context, Entity, FocusHandle, ListOffset, ListState, ScrollStrategy, SharedString,
    Subscription, UniformListScrollHandle,
};
use harbor_domain::{PullRequest, RepoId};
use harbor_github::GitHubApi;
pub(crate) use harbor_sync::PullRequestInboxMode;
pub(crate) use inbox::PullRequestInboxListRow;

use crate::actions::PanelTab;
use crate::panels::{CheckRunFilter, DiffListItem};

pub(crate) use cache::{
    PullRequestDetailCache, PullRequestDetailCacheKey, PullRequestInboxCache,
    PullRequestInboxCacheKey,
};
pub(crate) use harbor_domain::changed_files::{
    ChangedFileFilters, ChangedFileFolderRow, ChangedFileRow, ChangedFileTreeRow,
    ChangedFileTypeFilter, changed_file_type_filters,
};
pub(crate) use harbor_domain::pull_request_filters::{
    PullRequestFilterFacet, PullRequestFilterOption, PullRequestFilters,
};
pub(crate) use harbor_domain::repository_switcher::{
    RepositorySwitcherChoice, normalized_search_query,
};
use inbox::{InboxUiState, PullRequestInboxState, PullRequestRowEnrichmentKey};
use repository::RepositoryActionsUiState;
use reviews::ReviewReactionKey;
pub(crate) use reviews::{
    PendingReviewSession, ReviewActionCommentDialogState, ReviewActionCommentTarget,
    ReviewCommentSubmission, ReviewCommentUiError, ReviewComposer, ReviewComposerState,
    ReviewLineSelection, ReviewLineTarget, ReviewReactionAction, ReviewRuntimeState,
    ReviewThreadUiError, review_comment_pending_sync, review_range_from_targets, review_reaction,
};
use state::{
    AccountState, ErrorLog, OverviewUiState, PanelListState, PullRequestEditorState,
    PullRequestSelectionState, RepositoryActionsTaskKind, RepositoryUiState,
    SelectedPullRequestState, SelectedPullRequestTaskKind, SyncRuntimeState, WorkspaceTasks,
};
pub(crate) use state::{OverviewMarkdownState, overview_model};
use status::ActionRuntimeState;
pub(crate) use status::LoadStatus;
use workflow_logs::WorkflowLogPanelState;

pub(crate) use overlay::Overlay;

pub use auth::state::GitHubAuthSource;
pub(crate) use auth::state::{
    AuthSwitchStatus, AuthUiState, GitHubAuthStatus, GitHubCliAvailability,
};
pub use notifications::DockBadge;
pub(crate) use settings::{SettingsSection, SettingsUiState};

pub(super) fn log_entity_update_error(context: &'static str, error: impl std::fmt::Display) {
    tracing::warn!(%error, "{}", context);
}

const DIFF_LIST_OVERDRAW: f32 = 240.0;
const PANEL_LIST_OVERDRAW: f32 = 160.0;
const OVERVIEW_LIST_OVERDRAW: f32 = 64.0;

pub struct AppView {
    focus_handle: FocusHandle,
    github_api: Arc<dyn GitHubApi>,
    pub(crate) notification_inbox: Entity<notifications::NotificationInbox>,
    workflow_log_panel: WorkflowLogPanelState,
    pub(crate) auth_generation: u64,
    pub(crate) account: AccountState,
    auth: AuthUiState,
    settings: SettingsUiState,
    pub(crate) preferences: settings::PreferencesState,
    pub(crate) diff_display: diff_display::DiffDisplayState,
    tasks: WorkspaceTasks,
    pub(crate) repository_state: RepositoryUiState,
    pub(crate) repository_actions_state: RepositoryActionsUiState,
    pub(crate) review_state: ReviewRuntimeState,
    sync_runtime: SyncRuntimeState,
    pub(crate) file_list_scroll: UniformListScrollHandle,
    diff_list_state: ListState,
    diff_list_items: Arc<[DiffListItem]>,
    pub(crate) selected: SelectedPullRequestState,
    pub(crate) overview_state: OverviewUiState,
    panel_list_state: PanelListState,
    regions: Option<render::WorkspaceRegions>,
    pub(crate) selection_state: PullRequestSelectionState,
    pub(crate) active_tab: PanelTab,
    pub(crate) pull_request_inbox: PullRequestInboxState,
    pub(crate) inbox_ui: InboxUiState,
    review_action_comment: ReviewActionCommentDialogState,
    active_overlay: Option<Overlay>,
    command_palette: Entity<CommandState>,
    pub(crate) overview_comment_input: Entity<TextareaState>,
    pub(crate) pull_request_editor: PullRequestEditorState,
    pub(crate) action_runtime: ActionRuntimeState,
    header_copy: render::HeaderCopyFeedback,
    status: String,
    pending_error_toasts: Vec<SharedString>,
    pub(crate) error_log: ErrorLog,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    pub(crate) fn set_status(&mut self, status: impl Into<String>, cx: &mut Context<Self>) {
        self.status = status.into();
        cx.notify();
    }

    /// Records a failure in the status bar's error log, shows it as a toast and in the
    /// status line. Failed actions report here instead of drawing errors inline.
    pub(crate) fn report_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        let message = message.into();
        self.error_log.push(message.clone(), chrono::Utc::now());
        self.pending_error_toasts.push(message.clone().into());
        self.set_status(message, cx);
    }

    fn report_cache_error(&mut self, error: Option<harbor_storage::StorageError>) {
        if let Some(error) = error {
            self.repository_state.set_error(error.to_string());
        }
    }

    pub(crate) fn set_merge_bypass_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.selected.merge_bypass_enabled = enabled;
        self.set_status(
            if enabled {
                "Merge requirement bypass enabled".to_string()
            } else {
                "Merge requirement bypass disabled".to_string()
            },
            cx,
        );
    }

    pub(crate) fn selected_pull_request(&self) -> Option<&PullRequest> {
        self.selection_state.pull_request()
    }

    /// Applies `update` to every copy of the matching pull request, its inbox row and the
    /// selection, so the list and the detail view never disagree.
    fn update_pull_request(
        &mut self,
        matches: impl Fn(&PullRequest) -> bool,
        update: impl Fn(&mut PullRequest),
    ) {
        if let Some(row) = self
            .pull_request_inbox
            .pull_requests
            .iter_mut()
            .find(|pull_request| matches(pull_request))
        {
            update(row);
        }
        if let Some(selected) = self
            .selection_state
            .pull_request_mut()
            .filter(|pull_request| matches(pull_request))
        {
            update(selected);
        }
    }

    fn update_selected_pull_request(&mut self, update: impl Fn(&mut PullRequest)) {
        let Some((repo, number)) = self
            .selected_pull_request()
            .map(|pull_request| (pull_request.repo.clone(), pull_request.number))
        else {
            return;
        };
        self.update_pull_request(
            |pull_request| pull_request.repo == repo && pull_request.number == number,
            update,
        );
    }

    fn is_selected_pull_request(&self, pull_request: &PullRequest) -> bool {
        self.selected_pull_request().is_some_and(|selected| {
            selected.repo == pull_request.repo && selected.number == pull_request.number
        })
    }

    fn selected_pull_request_number(&self) -> Option<u64> {
        self.selected_pull_request().map(|pr| pr.number)
    }

    /// The inbox row of the selected pull request, if it is one of the loaded rows.
    pub(crate) fn selected_pull_request_index(&self) -> Option<usize> {
        let selected = self.selected_pull_request()?;
        self.pull_request_inbox
            .row_index(&selected.repo, selected.number)
    }

    /// Selects an inbox row without loading its details.
    pub(crate) fn select_pull_request_row(&mut self, index: usize) {
        self.selection_state
            .set_pull_request(self.pull_request_inbox.pull_requests.get(index).cloned());
    }

    pub(crate) fn expanded_check_groups(&self) -> &HashSet<String> {
        &self.selected.checks.expanded_groups
    }

    pub(crate) fn checks_filter(&self) -> CheckRunFilter {
        self.selected.checks.filter
    }

    pub(crate) fn set_checks_filter(&mut self, filter: CheckRunFilter, cx: &mut Context<Self>) {
        let filter = self.selected.checks.toggle_filter(filter);
        self.panel_list_state
            .checks
            .scroll_to(ListOffset::default());
        self.set_status(filter.status_message().to_string(), cx);
    }

    pub(crate) fn toggle_check_group(&mut self, group_name: String, cx: &mut Context<Self>) {
        self.status = if self.selected.checks.toggle_group(&group_name) {
            format!("Expanded {group_name} checks")
        } else {
            format!("Collapsed {group_name} checks")
        };
        cx.notify();
    }

    /// Whether an opened pull request fills the window instead of the list.
    pub(crate) fn is_pull_request_open(&self) -> bool {
        !self.pull_request_inbox.is_visible() && self.selected_pull_request().is_some()
    }

    /// Selects the pull request and swaps the list for its full-window detail view.
    pub(crate) fn open_pull_request(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(pull_request) = self.pull_request_inbox.pull_requests.get(index).cloned() {
            self.open_pull_request_value(pull_request, cx);
        }
    }

    /// Opens a pull request whether or not it is one of the inbox rows.
    pub(crate) fn open_pull_request_value(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selected_pull_request(&pull_request) {
            self.select_pull_request_value(pull_request, cx);
        } else if self.selected.detail.details_load.should_load()
            || self.selected.detail.files_load.should_load()
        {
            self.load_selected_pull_request(cx);
        }
        if self.selected_pull_request().is_some() {
            self.pull_request_inbox.set_visible(false);
            cx.notify();
        }
    }

    pub(crate) fn select_pull_request(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(pull_request) = self.pull_request_inbox.pull_requests.get(index).cloned() else {
            self.set_status("No pull requests to select".to_string(), cx);
            return;
        };
        self.select_pull_request_value(pull_request, cx);
    }

    /// Selects a pull request whether or not it is one of the inbox rows.
    pub(crate) fn select_pull_request_value(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        self.cache_current_pull_request_detail_snapshot();
        self.overview_state.cache_current_content();
        self.selected.reset();
        self.selection_state.set_pull_request(Some(pull_request));
        if let Some(page) = self
            .selected_pull_request_index()
            .and_then(|index| self.pull_request_inbox.pagination.page_containing(index))
        {
            self.pull_request_inbox.pagination.select_page(page);
        }
        self.active_tab = PanelTab::Overview;

        if self.restore_selected_pull_request_detail_snapshot(cx) {
            return;
        }

        self.inbox_ui.list_scroll.scroll_to_item(
            self.selected_pull_request_list_position(),
            ScrollStrategy::Center,
        );
        self.load_selected_pull_request(cx);
        cx.notify();
    }

    pub(crate) fn select_pull_request_inbox_mode(
        &mut self,
        mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) {
        if self.pull_request_inbox.mode() == mode {
            return;
        }

        self.inbox_ui.search_open = false;
        self.clear_pull_request_search();

        if let Some(repository) = self.repository_state.configured_repo_cloned() {
            self.switch_pull_request_inbox_mode(repository, mode, cx);
        } else {
            self.pull_request_inbox.set_mode(mode);
            self.pull_request_inbox.clear_rows();
            self.reset_pull_request_filters();
            self.selection_state.clear_pull_request();
            self.clear_selected_pull_request_detail_state();
            self.status =
                "Select a repository from the header before loading pull requests".to_string();
            cx.notify();
        }
    }

    pub(crate) fn remember_repository(&mut self, repository: RepoId) {
        self.repository_state.remember_repository(repository);
    }

    pub(crate) fn current_repository(&self) -> Option<&RepoId> {
        self.repository_state.configured_repo().or_else(|| {
            self.selected_pull_request()
                .map(|pull_request| &pull_request.repo)
        })
    }

    pub(crate) fn current_repository_local_path(&self) -> Option<&PathBuf> {
        self.current_repository()
            .and_then(|repository| self.repository_state.local_path(repository))
    }

    pub(crate) fn set_repository_local_path(&mut self, repository: RepoId, path: PathBuf) {
        self.repository_state.set_local_path(repository, path);
    }
}

#[cfg(test)]
mod tests;
