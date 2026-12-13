mod auth;
mod cache;
mod command_palette;
mod commands;
mod inbox;
mod initialization;
#[cfg(test)]
mod integration_tests;
mod notifications;
mod overlay;
mod render;
mod repository;
mod selection;
mod settings;
mod state;
mod switchers;
mod sync_loop;
#[cfg(test)]
pub(crate) mod test_support;

use std::{collections::HashMap, future::Future, path::PathBuf, sync::Arc};

use crate::gpui_component::command::CommandState;
use gpui::{Context, Entity, FocusHandle, SharedString, Subscription, Task};
use harbor_domain::{MergeQueueState, PullRequest, PullRequestRef, PullRequestState, RepoId};
use harbor_github::GitHubApi;
use harbor_storage::SqliteStore;
pub(crate) use harbor_sync::PullRequestInboxMode;
pub(crate) use inbox::PullRequestInboxListRow;

use crate::{
    async_updates::{self, SessionEntity},
    pull_request_detail::{DetailContext, PullRequestDetailEvent, PullRequestDetailView},
};
pub(crate) use cache::{PullRequestInboxCache, PullRequestInboxCacheKey};
pub(crate) use harbor_domain::pull_request_filters::{
    PullRequestFilterFacet, PullRequestFilterOption, PullRequestFilters,
};
pub(crate) use harbor_domain::repository_switcher::{
    RepositorySwitcherChoice, normalized_search_query,
};
use inbox::{InboxUiState, PullRequestInboxState, PullRequestRowEnrichmentKey};
use state::{AccountState, ErrorLog, RepositoryUiState, SyncRuntimeState, WorkspaceTasks};

pub(crate) use overlay::Overlay;
use selection::SelectionChange;

pub use auth::state::GitHubAuthSource;
pub(crate) use auth::state::{
    AuthSwitchStatus, AuthUiState, GitHubAuthStatus, GitHubCliAvailability, SignInSurface,
};
pub use notifications::DockBadge;
pub(crate) use settings::{SettingsSection, SettingsUiState};

pub struct AppView {
    focus_handle: FocusHandle,
    github_api: Arc<dyn GitHubApi>,
    /// The app's database. `None` until it opens, and again if it fails.
    storage: Option<SqliteStore>,
    notification_inbox: Entity<notifications::NotificationInbox>,
    detail: Entity<PullRequestDetailView>,
    auth_generation: u64,
    account: AccountState,
    auth: AuthUiState,
    settings: SettingsUiState,
    preferences: settings::PreferencesState,
    tasks: WorkspaceTasks,
    repository_state: RepositoryUiState,
    sync_runtime: SyncRuntimeState,
    regions: Option<render::WorkspaceRegions>,
    /// Which pull request the detail view holds, kept so inbox code can tell which row is
    /// open without reading the detail entity.
    selected_pull_request: Option<PullRequestRef>,
    pull_request_inbox: PullRequestInboxState,
    inbox_ui: InboxUiState,
    active_overlay: Option<Overlay>,
    command_palette: Entity<CommandState>,
    status: String,
    pending_error_toasts: Vec<SharedString>,
    error_log: ErrorLog,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    pub(in crate::workspace) fn set_status(
        &mut self,
        status: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.status = status.into();
        cx.notify();
    }

    /// Records a failure in the status bar's error log, shows it as a toast and in the
    /// status line. Failed actions report here instead of drawing errors inline.
    pub(in crate::workspace) fn report_error(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        self.error_log.push(message.clone(), chrono::Utc::now());
        self.pending_error_toasts.push(message.clone().into());
        self.set_status(message, cx);
    }

    /// The whole database. GitHub caches go through `cache_store`, which scopes it to the
    /// signed-in account.
    pub(in crate::workspace) fn storage(&self) -> Option<SqliteStore> {
        self.storage.clone()
    }

    pub(in crate::workspace) fn set_storage(&mut self, store: SqliteStore, cx: &mut Context<Self>) {
        self.storage = Some(store);
        self.repository_state.clear_error();
        self.repository_state.clear_notice();
        self.sync_detail_context(cx);
    }

    /// Drops the database. The repository switcher is where the failure shows.
    pub(in crate::workspace) fn fail_storage(
        &mut self,
        error: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.storage = None;
        self.repository_state.finish_loading();
        self.repository_state.set_error(error);
        self.sync_detail_context(cx);
    }

    /// Hands the detail view the current session, account and repository. Call it after
    /// changing any of them, so work the view starts never sees an older value.
    pub(in crate::workspace) fn sync_detail_context(&mut self, cx: &mut Context<Self>) {
        let context = DetailContext {
            auth_generation: self.auth_generation,
            login: self.account.login.clone(),
            preferences: self.preferences.value.clone(),
            configured_repo: self.repository_state.configured_repo_cloned(),
            local_path: self.current_repository_local_path().cloned(),
            cache_store: self.cache_store(),
        };
        self.detail
            .update(cx, |detail, cx| detail.set_context(context, cx));
    }

    /// Runs `update` on the detail view and rerenders it, since its panels are cached on
    /// its own notifications.
    pub(crate) fn update_detail<R>(
        &mut self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut PullRequestDetailView, &mut Context<PullRequestDetailView>) -> R,
    ) -> R {
        self.detail.update(cx, |detail, cx| {
            let result = update(detail, cx);
            cx.notify();
            result
        })
    }

    #[cfg(test)]
    pub(crate) fn detail_for_test(&self) -> &Entity<PullRequestDetailView> {
        &self.detail
    }

    #[cfg(test)]
    pub(crate) fn pull_request_inbox_for_test(&self) -> &PullRequestInboxState {
        &self.pull_request_inbox
    }

    #[cfg(test)]
    pub(crate) fn pull_request_inbox_mut_for_test(&mut self) -> &mut PullRequestInboxState {
        &mut self.pull_request_inbox
    }

    fn on_detail_event(
        &mut self,
        _: Entity<PullRequestDetailView>,
        event: &PullRequestDetailEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            PullRequestDetailEvent::Status(status) => self.set_status(status.clone(), cx),
            PullRequestDetailEvent::Error(message) => self.report_error(message.clone(), cx),
            PullRequestDetailEvent::CacheFailed(error) => {
                // Logged without a toast: the data itself loaded, and a broken cache would
                // otherwise raise one on every refresh.
                self.error_log.push(
                    format!("Failed to cache pull request data: {error}"),
                    chrono::Utc::now(),
                );
                cx.notify();
            }
            PullRequestDetailEvent::PullRequestUpdated {
                pull_request,
                patch,
            } => {
                if let Some(row) = self
                    .pull_request_inbox
                    .row_mut(&pull_request.repo, pull_request.number)
                {
                    patch.apply(row);
                }
                cx.notify();
            }
            PullRequestDetailEvent::SyncSucceeded(target) => self.mark_sync_success(*target),
            PullRequestDetailEvent::SyncFailed(target) => self.mark_sync_failure(*target),
            PullRequestDetailEvent::InboxStale => self.mark_active_inbox_stale(),
            PullRequestDetailEvent::ReloadInbox => self.reload_pull_request_inbox(cx),
            PullRequestDetailEvent::StackQueueChanged {
                repository,
                stack,
                queued,
            } => {
                let affected_heads = stack
                    .pull_requests
                    .iter()
                    .filter(|member| member.state == PullRequestState::Open)
                    .map(|member| (member.number, member.head_sha.as_str()))
                    .collect::<HashMap<_, _>>();
                let matches_affected_member = |pull_request: &PullRequest| {
                    &pull_request.repo == repository
                        && pull_request.state == PullRequestState::Open
                        && pull_request
                            .stack
                            .as_ref()
                            .is_some_and(|membership| membership.number == stack.number)
                        && affected_heads.get(&pull_request.number)
                            == Some(&pull_request.head_sha.as_str())
                        && (*queued
                            || pull_request.merge_capabilities.queue_state
                                == MergeQueueState::Queued)
                };
                let queue_state = if *queued {
                    MergeQueueState::Queued
                } else {
                    MergeQueueState::Unknown
                };
                for row in self
                    .pull_request_inbox
                    .pull_requests
                    .iter_mut()
                    .filter(|row| matches_affected_member(row))
                {
                    row.merge_capabilities.queue_state = queue_state;
                }
                if let Some(mut selected) = self
                    .selected_pull_request(cx)
                    .filter(|selected| matches_affected_member(selected))
                    .cloned()
                {
                    selected.merge_capabilities.queue_state = queue_state;
                    self.update_detail(cx, |detail, _| detail.set_pull_request(Some(selected)));
                }
                cx.notify();
            }
            PullRequestDetailEvent::SelectStackPullRequest(pull_request) => {
                self.select_stack_pull_request(pull_request.as_ref().clone(), cx);
            }
            PullRequestDetailEvent::OpenLink(url) => self.open_link(url, cx),
            PullRequestDetailEvent::SelectionReset => {
                self.sync_runtime.clear_selected_pull_request();
            }
            PullRequestDetailEvent::SignInRequired => self.show_github_sign_in_required(cx),
            PullRequestDetailEvent::TransientUiOpened => {
                self.close_workspace_transient_ui();
                cx.notify();
            }
        }
    }

    pub(in crate::workspace) fn select_panel_tab(
        &mut self,
        tab: crate::actions::PanelTab,
        cx: &mut Context<Self>,
    ) {
        self.update_detail(cx, |detail, cx| detail.select_panel_tab(tab, cx));
    }

    pub(in crate::workspace) fn select_pull_request_inbox_mode(
        &mut self,
        mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) {
        if self.pull_request_inbox.mode() == mode {
            return;
        }

        self.close_overlay(Overlay::PullRequestSearch);

        if let Some(repository) = self.repository_state.configured_repo_cloned() {
            self.switch_pull_request_inbox_mode(repository, mode, cx);
        } else {
            self.pull_request_inbox.set_mode(mode);
            self.pull_request_inbox.clear_rows();
            self.reset_pull_request_filters();
            self.change_selection(SelectionChange::Clear, cx);
            self.set_status(
                "Select a repository from the header before loading pull requests",
                cx,
            );
        }
    }

    pub(in crate::workspace) fn remember_repository(&mut self, repository: RepoId) {
        self.repository_state.remember_repository(repository);
    }

    pub(in crate::workspace) fn current_repository(&self) -> Option<&RepoId> {
        self.repository_state.configured_repo().or_else(|| {
            self.selected_pull_request
                .as_ref()
                .map(|selected| &selected.repo)
        })
    }

    pub(in crate::workspace) fn current_repository_local_path(&self) -> Option<&PathBuf> {
        self.current_repository()
            .and_then(|repository| self.repository_state.local_path(repository))
    }

    pub(in crate::workspace) fn set_configured_repository(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        self.repository_state.select_repository(repository);
        self.sync_detail_context(cx);
    }

    pub(in crate::workspace) fn set_repository_local_path(
        &mut self,
        repository: RepoId,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.repository_state.set_local_path(repository, path);
        self.sync_detail_context(cx);
    }

    pub(in crate::workspace) fn spawn_in_session<T: Send + 'static>(
        &self,
        context: &'static str,
        work: impl Future<Output = T> + Send + 'static,
        apply: impl FnOnce(&mut AppView, T, &mut Context<AppView>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        async_updates::spawn_in_session(self, context, work, apply, cx)
    }
}

impl SessionEntity for AppView {
    fn session_generation(&self) -> u64 {
        self.auth_generation
    }
}

#[cfg(test)]
mod tests;
