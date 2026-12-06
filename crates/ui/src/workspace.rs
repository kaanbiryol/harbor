mod action_commands;
pub(crate) mod async_updates;
mod auth;
mod auth_cli;
mod auth_oauth;
mod auth_state;
mod cache;
mod changed_file_cache;
mod changed_file_interactions;
mod command_palette;
mod commands;
pub(crate) mod diff_display;
mod external_apps;
mod initialization;
#[cfg(test)]
mod integration_tests;
mod loaders;
mod local_commands;
mod navigation_commands;
mod notifications;
mod panel_commands;
mod pull_request_ci_loaders;
mod pull_request_commit_loaders;
mod pull_request_description_actions;
mod pull_request_detail_cache_loader;
mod pull_request_detail_content_loaders;
mod pull_request_detail_loaders;
mod pull_request_filters;
mod pull_request_metadata_actions;
mod pull_request_search;
mod render;
mod repository_actions_loaders;
mod repository_loaders;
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
mod workflow_log_loaders;

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use crate::gpui_component::{
    command::CommandState,
    input::{InputState, TextareaState},
};
use gpui::{
    Context, Entity, FocusHandle, ListOffset, ListState, ScrollStrategy, SharedString,
    Subscription, UniformListScrollHandle, px,
};
use harbor_domain::{PullRequest, RepoId, changed_files};
use harbor_github::GitHubApi;
pub(crate) use harbor_sync::PullRequestInboxMode;

use crate::actions::PanelTab;
use crate::panels::{CheckRunFilter, DiffListItem};

pub(crate) use cache::{
    PullRequestDetailCacheKey, PullRequestDetailSnapshot, PullRequestInboxCacheKey,
    PullRequestInboxSnapshot,
};
pub(crate) use changed_files::{
    ChangedFileFilters, ChangedFileFolderRow, ChangedFileRow, ChangedFileTreeRow,
    ChangedFileTypeFilter, changed_file_type_filters,
};
use external_apps::ExternalAppAvailability;
pub(crate) use harbor_domain::pull_request_filters::{
    PullRequestFilterFacet, PullRequestFilterOption, PullRequestFilterSections, PullRequestFilters,
};
pub(crate) use harbor_domain::repository_switcher::{
    RepositorySwitcherChoice, normalized_search_query,
};
use pull_request_metadata_actions::PullRequestMetadataOptionsState;
use reviews::ReviewReactionKey;
pub(crate) use reviews::{
    PendingReviewSession, ReviewCommentSubmission, ReviewCommentUiError, ReviewComposer,
    ReviewComposerState, ReviewLineSelection, ReviewLineTarget, ReviewReactionAction,
    ReviewRuntimeState, ReviewThreadUiError, review_comment_pending_sync,
    review_range_from_targets, review_reaction,
};
pub(crate) use state::OverviewMarkdownState;
use state::{
    ChangedFilesUiState, ChecksUiState, NotificationState, OverviewUiState, PanelListState,
    PullRequestDetailUiState, PullRequestInboxState, PullRequestRowEnrichmentKey,
    PullRequestSearchState, PullRequestSelectionState, RepositoryActionsTaskKind,
    RepositoryActionsUiState, RepositoryUiState, SelectedPullRequestTaskKind, SyncRuntimeState,
    WorkspaceTasks,
};
use status::ActionRuntimeState;

pub use auth_state::GitHubAuthSource;
pub(crate) use auth_state::{GitHubAuthStatus, GitHubCliAvailability};
pub use notifications::DockBadge;
pub(crate) use settings::{AuthSwitchStatus, SettingsSection};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReviewActionCommentTarget {
    Approve,
    RequestChanges,
}

impl ReviewActionCommentTarget {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Approve => "Approve with comment",
            Self::RequestChanges => "Request changes",
        }
    }

    pub(crate) fn placeholder(self) -> &'static str {
        match self {
            Self::Approve => "Leave an approval comment",
            Self::RequestChanges => "Describe the requested changes",
        }
    }

    pub(crate) fn submit_label(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::RequestChanges => "Request changes",
        }
    }

    pub(crate) fn requires_body(self) -> bool {
        match self {
            Self::Approve => true,
            Self::RequestChanges => false,
        }
    }

    pub(crate) fn empty_body_status(self) -> &'static str {
        match self {
            Self::Approve => "Add a comment before approving with comment",
            Self::RequestChanges => "Describe the requested changes before submitting",
        }
    }
}

pub(super) fn log_entity_update_error(context: &'static str, error: impl std::fmt::Display) {
    tracing::warn!(%error, "{}", context);
}

const DIFF_LIST_OVERDRAW: f32 = 240.0;
const PANEL_LIST_OVERDRAW: f32 = 160.0;
const OVERVIEW_LIST_OVERDRAW: f32 = 64.0;

pub struct AppView {
    focus_handle: FocusHandle,
    pub(crate) pull_requests: Vec<PullRequest>,
    github_api: Arc<dyn GitHubApi>,
    workflow_logs: Option<Entity<crate::workflow_logs::WorkflowLogView>>,
    workflow_log_input: Entity<InputState>,
    workflow_log_subscription: Option<Subscription>,
    pub(crate) auth_generation: u64,
    cache_account: Option<String>,
    auth_status: GitHubAuthStatus,
    github_cli_availability: GitHubCliAvailability,
    github_auth_popover_open: bool,
    settings_open: bool,
    settings_section: SettingsSection,
    pub(crate) preferences: settings::PreferencesState,
    pub(crate) diff_display: diff_display::DiffDisplayState,
    auth_switch_status: Option<AuthSwitchStatus>,
    tasks: WorkspaceTasks,
    pub(crate) repository_state: RepositoryUiState,
    pub(crate) repository_actions_state: RepositoryActionsUiState,
    pub(crate) detail_state: PullRequestDetailUiState,
    pub(crate) review_state: ReviewRuntimeState,
    notification_state: NotificationState,
    sync_runtime: SyncRuntimeState,
    pr_list_scroll: UniformListScrollHandle,
    pub(crate) file_list_scroll: UniformListScrollHandle,
    diff_list_state: ListState,
    diff_list_items: Arc<[DiffListItem]>,
    active_commit_sha: Option<String>,
    pub(crate) overview_state: OverviewUiState,
    panel_list_state: PanelListState,
    regions: Option<render::WorkspaceRegions>,
    pub(crate) selection_state: PullRequestSelectionState,
    pub(crate) active_tab: PanelTab,
    pub(crate) pull_request_inbox: PullRequestInboxState,
    prefetch_inbox_counts: bool,
    pub(crate) pull_request_inbox_search_open: bool,
    pull_request_search_state: PullRequestSearchState,
    pub(crate) pull_request_filter_popover_open: bool,
    pull_request_filters: PullRequestFilters,
    pub(crate) file_filter_popover_open: bool,
    review_action_comment_target: Option<ReviewActionCommentTarget>,
    command_palette: Entity<CommandState>,
    review_action_comment_input: Entity<TextareaState>,
    pub(crate) overview_comment_input: Entity<TextareaState>,
    pub(crate) pull_request_description_editing: bool,
    pub(crate) pull_request_description_input: Entity<TextareaState>,
    pull_request_reviewer_input: Entity<InputState>,
    pull_request_assignee_input: Entity<InputState>,
    pull_request_label_input: Entity<InputState>,
    pub(crate) pull_request_metadata_options: PullRequestMetadataOptionsState,
    pull_request_switcher_selection: usize,
    pull_request_search_input: Entity<InputState>,
    external_app_availability: ExternalAppAvailability,
    pub(crate) changed_files_state: ChangedFilesUiState,
    changed_file_cache: changed_file_cache::ChangedFileTreeCache,
    checks_state: ChecksUiState,
    pub(crate) action_runtime: ActionRuntimeState,
    merge_bypass_enabled: bool,
    pub(crate) status: String,
    pending_error_toasts: Vec<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    pub(crate) fn set_status(&mut self, status: impl Into<String>, cx: &mut Context<Self>) {
        self.status = status.into();
        cx.notify();
    }

    /// Shows `message` in the status bar and as an error toast, for failures
    /// that have no inline error surface of their own.
    pub(crate) fn report_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        let message = message.into();
        self.pending_error_toasts.push(message.clone().into());
        self.status = message;
        cx.notify();
    }

    fn report_cache_error(&mut self, error: Option<harbor_sync::StorageError>) {
        if let Some(error) = error {
            self.repository_state.set_error(error.to_string());
        }
    }

    pub(crate) fn set_merge_bypass_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.merge_bypass_enabled = enabled;
        self.status = if enabled {
            "Merge requirement bypass enabled".to_string()
        } else {
            "Merge requirement bypass disabled".to_string()
        };
        cx.notify();
    }

    pub(crate) fn selected_pull_request(&self) -> Option<&PullRequest> {
        self.pull_requests
            .get(self.selection_state.pull_request_index())
    }

    fn selected_pull_request_mut(&mut self) -> Option<&mut PullRequest> {
        self.pull_requests
            .get_mut(self.selection_state.pull_request_index())
    }

    fn selected_pull_request_number(&self) -> Option<u64> {
        self.selected_pull_request().map(|pr| pr.number)
    }

    pub(crate) fn selected_pull_request_index(&self) -> usize {
        self.selection_state.pull_request_index()
    }

    pub(crate) fn expanded_check_groups(&self) -> &HashSet<String> {
        &self.checks_state.expanded_groups
    }

    pub(crate) fn checks_filter(&self) -> CheckRunFilter {
        self.checks_state.filter
    }

    pub(crate) fn set_checks_filter(&mut self, filter: CheckRunFilter, cx: &mut Context<Self>) {
        let filter = if filter == CheckRunFilter::All || self.checks_state.filter == filter {
            CheckRunFilter::All
        } else {
            filter
        };

        self.checks_state.filter = filter;
        self.panel_list_state.checks.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.0),
        });
        self.status = filter.status_message().to_string();
        cx.notify();
    }

    pub(crate) fn toggle_check_group(&mut self, group_name: String, cx: &mut Context<Self>) {
        self.status = if self.checks_state.expanded_groups.remove(&group_name) {
            format!("Collapsed {group_name} checks")
        } else {
            self.checks_state.expanded_groups.insert(group_name.clone());
            format!("Expanded {group_name} checks")
        };
        cx.notify();
    }

    pub(crate) fn select_pull_request(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.pull_requests.len() {
            self.status = "No pull requests to select".to_string();
            cx.notify();
            return;
        }

        self.cache_current_pull_request_detail_snapshot();
        self.overview_state.cache_current_content();
        self.pull_request_description_editing = false;
        self.merge_bypass_enabled = false;
        self.selection_state.set_pull_request_index(index);
        self.active_tab = PanelTab::Overview;

        if self.restore_selected_pull_request_detail_snapshot(cx) {
            return;
        }

        self.pr_list_scroll.scroll_to_item(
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

        self.pull_request_inbox_search_open = false;
        self.clear_pull_request_search();

        if let Some(repository) = self.repository_state.configured_repo_cloned() {
            self.switch_pull_request_inbox_mode(repository, mode, cx);
        } else {
            self.pull_request_inbox.set_mode(mode);
            self.pull_requests.clear();
            self.reset_pull_request_filters();
            self.clear_changed_file_state();
            self.clear_workflow_state();
            self.clear_review_data_state();
            self.clear_log_content();
            self.selection_state.reset_pull_request_index();
            self.reset_diff_selection();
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
