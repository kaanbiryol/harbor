use std::sync::Arc;

use crate::gpui_component::{command::CommandState, input::InputState};
use gpui::{AppContext, Context, UniformListScrollHandle, Window};
use harbor_github::GitHubApi;
use harbor_storage::SqliteStore;
use harbor_sync::{ActivityState, SyncPolicy};

use super::{
    AppView, AuthUiState, MainView, PullRequestDetailView, PullRequestFilters, SettingsUiState,
    in_progress::InProgressSwitcher,
    inbox::{InboxUiState, PullRequestInboxState, PullRequestSearchScope, PullRequestSearchState},
    notifications::NotificationInbox,
    repository_actions::RepositoryActionsUiState,
    state::{AccountState, RepositoryUiState, SyncRuntimeState, WorkspaceTasks},
};

impl AppView {
    pub fn new(
        github_api: Arc<dyn GitHubApi>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_startup_tasks_and_github_api(window, cx, true, github_api)
    }

    #[cfg(test)]
    pub(crate) fn new_without_startup_tasks(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_github_api(
            Arc::new(super::test_support::FakeGitHubApi::signed_out()),
            window,
            cx,
        )
    }

    #[cfg(test)]
    pub(crate) fn new_with_github_api(
        github_api: Arc<dyn GitHubApi>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new_with_startup_tasks_and_github_api(window, cx, false, github_api);
        view.repository_state
            .set_error("storage is disabled in this test");
        view
    }

    fn new_with_startup_tasks_and_github_api(
        window: &mut Window,
        cx: &mut Context<Self>,
        start_startup_tasks: bool,
        github_api: Arc<dyn GitHubApi>,
    ) -> Self {
        let command_palette = cx.new(|cx| CommandState::new(window, cx));
        let repository_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Switch repository…")
                .clean_on_escape()
        });
        let pull_request_filter_query_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Filter…")
                .clean_on_escape()
        });
        let pull_request_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(PullRequestSearchScope::default().placeholder())
        });
        let (in_progress_search_input, in_progress_search_subscriptions) =
            InProgressSwitcher::new_search_input(window, cx);
        let notification_inbox = cx.new(|_| NotificationInbox::new(github_api.clone()));
        let detail = cx.new(|cx| PullRequestDetailView::new(github_api.clone(), window, cx));
        let mut subscriptions = vec![
            cx.subscribe(&notification_inbox, Self::on_notification_inbox_event),
            cx.observe(&notification_inbox, Self::sync_for_you_notifications),
            cx.subscribe(&detail, Self::on_detail_event),
            cx.observe(&detail, |view, _, cx| {
                view.sync_in_progress(cx);
                view.record_location(cx);
            }),
            cx.observe_self(|view, cx| view.record_location(cx)),
            cx.on_app_quit(|view, cx| {
                let unsaved = view.take_unsaved_in_progress(cx);
                async move {
                    if let Some((store, pull_requests)) = unsaved
                        && let Err(error) = store.save_in_progress(&pull_requests).await
                    {
                        tracing::warn!(%error, "failed to save the pull requests in progress");
                    }
                }
            }),
            cx.subscribe_in(
                &repository_search_input,
                window,
                Self::on_switcher_search_event,
            ),
            cx.subscribe_in(
                &pull_request_search_input,
                window,
                Self::on_switcher_search_event,
            ),
            cx.subscribe_in(
                &pull_request_filter_query_input,
                window,
                Self::on_pull_request_filter_query_event,
            ),
            cx.subscribe(&in_progress_search_input, Self::on_in_progress_search_event),
        ];
        subscriptions.extend(in_progress_search_subscriptions);
        // Closing a popover unmounts its focused input and leaves nothing focused, which
        // takes the workspace out of the dispatch path and disables its shortcuts and menus.
        subscriptions.push(cx.on_focus_lost(window, |view, window, cx| {
            window.focus(&view.focus_handle, cx);
        }));
        cx.on_system_notification_response({
            let view = cx.entity().downgrade();
            move |response, cx| {
                if let Err(error) = view.update(cx, |view, cx| {
                    view.open_notification_pull_request(
                        &response.tag,
                        response.action_id.as_deref(),
                        cx,
                    );
                }) {
                    tracing::debug!(%error, "notification clicked after the workspace closed");
                }
            }
        });
        subscriptions.push(cx.observe_window_activation(window, |view, window, cx| {
            view.sync_runtime
                .set_activity(if window.is_window_active() {
                    ActivityState::Focused
                } else {
                    ActivityState::Background
                });
            if view.sync_runtime.activity_state() == ActivityState::Focused {
                view.catch_up_active_inbox_after_focus(cx);
            }
            view.ensure_sync_loop(cx);
            cx.notify();
        }));
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            github_api,
            storage: None,
            notification_inbox,
            detail,
            selected_pull_request: None,
            auth_generation: 0,
            auth: AuthUiState::default(),
            settings: SettingsUiState::default(),
            account: AccountState::default(),
            preferences: super::settings::PreferencesState::default(),
            tasks: WorkspaceTasks::default(),
            repository_state: RepositoryUiState::new(repository_search_input, start_startup_tasks),
            sync_runtime: SyncRuntimeState::new(
                if window.is_window_active() {
                    ActivityState::Focused
                } else {
                    ActivityState::Background
                },
                SyncPolicy::default(),
            ),
            regions: None,
            pull_request_inbox: PullRequestInboxState::visible_by_default(),
            inbox_ui: InboxUiState {
                list_scroll: UniformListScrollHandle::new(),
                sidebar_collapsed: false,
                search: PullRequestSearchState::default(),
                search_scope: PullRequestSearchScope::default(),
                search_input: pull_request_search_input,
                search_scroll: UniformListScrollHandle::new(),
                switcher_selection: 0,
                filter_query_input: pull_request_filter_query_input,
                filter_scroll: UniformListScrollHandle::new(),
                filter_selection: 0,
                filters: PullRequestFilters::default(),
                prefetch_counts: start_startup_tasks,
            },
            main_view: MainView::default(),
            repository_actions: RepositoryActionsUiState::new(),
            command_palette,
            in_progress_switcher: InProgressSwitcher::new(in_progress_search_input),
            active_overlay: None,
            status: String::new(),
            status_expiry: None,
            pending_error_toasts: Vec::new(),
            error_log: Default::default(),
            _subscriptions: subscriptions,
        };

        view.sync_detail_context(cx);
        if start_startup_tasks {
            view.ensure_sync_loop(cx);
        }

        view
    }

    pub fn finish_storage_initialization(
        &mut self,
        storage: harbor_storage::Result<SqliteStore>,
        cx: &mut Context<Self>,
    ) {
        match storage {
            Ok(store) => {
                self.set_storage(store, cx);
                cx.notify();
                self.load_preferences(cx);
            }
            Err(error) => {
                self.fail_storage(error.to_string(), cx);
                self.set_status("Failed to initialize repository storage".to_string(), cx);
                self.load_github_credentials(cx);
            }
        }
        cx.notify();
    }
}
