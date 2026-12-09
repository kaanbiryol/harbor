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
mod settings;
mod state;
mod switchers;
mod sync_loop;
#[cfg(test)]
pub(crate) mod test_support;

use std::{future::Future, path::PathBuf, sync::Arc};

use crate::gpui_component::command::CommandState;
use gpui::{App, Context, Entity, FocusHandle, ScrollStrategy, SharedString, Subscription, Task};
use harbor_domain::{PullRequest, PullRequestRef, RepoId};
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

pub use auth::state::GitHubAuthSource;
pub(crate) use auth::state::{
    AuthSwitchStatus, AuthUiState, GitHubAuthStatus, GitHubCliAvailability,
};
pub use notifications::DockBadge;
pub(crate) use settings::{SettingsSection, SettingsUiState};

pub struct AppView {
    focus_handle: FocusHandle,
    github_api: Arc<dyn GitHubApi>,
    /// The app's database. `None` until it opens, and again if it fails.
    storage: Option<SqliteStore>,
    notification_inbox: Entity<notifications::NotificationInbox>,
    pub(crate) detail: Entity<PullRequestDetailView>,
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
    pub(crate) pull_request_inbox: PullRequestInboxState,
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
            cache_store: self.storage(),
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
                self.repository_state.set_error(error.clone());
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
            PullRequestDetailEvent::DetailCached(snapshot) => {
                self.on_detail_snapshot_cached(snapshot.clone(), cx);
            }
            PullRequestDetailEvent::SyncSucceeded(target) => self.mark_sync_success(*target),
            PullRequestDetailEvent::SyncFailed(target) => self.mark_sync_failure(*target),
            PullRequestDetailEvent::InboxStale => self.mark_active_inbox_stale(),
            PullRequestDetailEvent::ReloadInbox => self.reload_pull_request_inbox(cx),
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

    pub(crate) fn selected_pull_request<'a>(&self, cx: &'a App) -> Option<&'a PullRequest> {
        self.detail.read(cx).selected_pull_request()
    }

    pub(in crate::workspace) fn has_selected_pull_request(&self) -> bool {
        self.selected_pull_request.is_some()
    }

    fn is_selected_pull_request(&self, pull_request: &PullRequest) -> bool {
        self.selected_pull_request.as_ref().is_some_and(|selected| {
            selected.repo == pull_request.repo && selected.number == pull_request.number
        })
    }

    #[cfg(test)]
    fn selected_pull_request_number(&self) -> Option<u64> {
        self.selected_pull_request
            .as_ref()
            .map(|selected| selected.number)
    }

    /// The inbox row of the selected pull request, if it is one of the loaded rows.
    pub(in crate::workspace) fn selected_pull_request_index(&self) -> Option<usize> {
        let selected = self.selected_pull_request.as_ref()?;
        self.pull_request_inbox
            .row_index(&selected.repo, selected.number)
    }

    /// Records which pull request the detail view is about to hold.
    fn mark_selected_pull_request(
        &mut self,
        pull_request: Option<&PullRequest>,
        cx: &mut Context<Self>,
    ) {
        self.selected_pull_request = pull_request.map(PullRequest::reference);
        self.sync_detail_context(cx);
    }

    /// Selects an inbox row without loading its details.
    pub(crate) fn select_pull_request_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let pull_request = self.pull_request_inbox.pull_requests.get(index).cloned();
        self.set_selected_pull_request(pull_request, cx);
    }

    /// Points the selection at `pull_request` without loading or clearing its details.
    fn set_selected_pull_request(
        &mut self,
        pull_request: Option<PullRequest>,
        cx: &mut Context<Self>,
    ) {
        self.mark_selected_pull_request(pull_request.as_ref(), cx);
        self.update_detail(cx, |detail, _| detail.set_pull_request(pull_request));
    }

    /// Caches the open pull request's detail, and the inbox with it, before the selection
    /// moves away.
    fn cache_selected_pull_request_detail(&mut self, cx: &mut Context<Self>) {
        if let Some(snapshot) = self.detail.update(cx, |detail, _| {
            detail.store_current_pull_request_detail_snapshot()
        }) {
            self.cache_current_pull_request_inbox_snapshot_with_detail(Some(snapshot), cx);
        }
    }

    /// Clears what the detail view loaded for the selection but keeps the selection.
    pub(crate) fn clear_selected_pull_request_detail_state(&mut self, cx: &mut Context<Self>) {
        self.sync_runtime.clear_selected_pull_request();
        self.update_detail(cx, |detail, cx| {
            detail.clear_selected_pull_request_detail_state(cx)
        });
    }

    pub(in crate::workspace) fn load_selected_pull_request(&mut self, cx: &mut Context<Self>) {
        self.update_detail(cx, |detail, cx| detail.load_selected_pull_request(cx));
    }

    pub(in crate::workspace) fn select_panel_tab(
        &mut self,
        tab: crate::actions::PanelTab,
        cx: &mut Context<Self>,
    ) {
        self.update_detail(cx, |detail, cx| detail.select_panel_tab(tab, cx));
    }

    /// Drops the selection and everything loaded for it.
    pub(in crate::workspace) fn clear_selected_pull_request(&mut self, cx: &mut Context<Self>) {
        self.mark_selected_pull_request(None, cx);
        self.sync_runtime.clear_selected_pull_request();
        self.update_detail(cx, |detail, cx| detail.clear(cx));
    }

    /// Whether an opened pull request fills the window instead of the list.
    pub(in crate::workspace) fn is_pull_request_open(&self) -> bool {
        !self.pull_request_inbox.is_visible() && self.has_selected_pull_request()
    }

    /// Selects the pull request and swaps the list for its full-window detail view.
    pub(in crate::workspace) fn open_pull_request(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(pull_request) = self.pull_request_inbox.pull_requests.get(index).cloned() {
            self.open_pull_request_value(pull_request, cx);
        }
    }

    /// Opens a pull request whether or not it is one of the inbox rows.
    pub(in crate::workspace) fn open_pull_request_value(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selected_pull_request(&pull_request) {
            self.select_pull_request_value(pull_request, cx);
        } else {
            self.update_detail(cx, |detail, cx| detail.load_if_needed(cx));
        }
        if self.has_selected_pull_request() {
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
    pub(in crate::workspace) fn select_pull_request_value(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        self.cache_selected_pull_request_detail(cx);
        self.mark_selected_pull_request(Some(&pull_request), cx);
        self.sync_runtime.clear_selected_pull_request();
        if let Some(page) = self
            .selected_pull_request_index()
            .and_then(|index| self.pull_request_inbox.pagination.page_containing(index))
        {
            self.pull_request_inbox.pagination.select_page(page);
        }
        self.inbox_ui.list_scroll.scroll_to_item(
            self.selected_pull_request_list_position(),
            ScrollStrategy::Center,
        );
        self.update_detail(cx, |detail, cx| detail.show_pull_request(pull_request, cx));
        cx.notify();
    }

    pub(in crate::workspace) fn select_pull_request_inbox_mode(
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
            self.clear_selected_pull_request(cx);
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

    /// Opens a member of the open pull request's stack, keeping the stack popover as it was.
    pub(in crate::workspace) fn select_stack_pull_request(
        &mut self,
        pull_request: PullRequest,
        cx: &mut Context<Self>,
    ) {
        let pull_request = match self
            .pull_request_inbox
            .row_mut(&pull_request.repo, pull_request.number)
        {
            Some(row) => {
                row.stack = pull_request.stack;
                row.clone()
            }
            None => pull_request,
        };
        let stack_view = self.detail.read(cx).stack_view();
        self.select_pull_request_value(pull_request, cx);
        self.detail.update(cx, |detail, cx| {
            detail.restore_stack_view(stack_view, cx);
        });
    }
}

impl SessionEntity for AppView {
    fn session_generation(&self) -> u64 {
        self.auth_generation
    }
}

#[cfg(test)]
mod tests;
