use std::sync::Arc;

use crate::gpui_component::{
    ActiveTheme,
    command::CommandState,
    input::{InputState, TextareaState},
};
use gpui::{AppContext, Context, ListAlignment, ListState, UniformListScrollHandle, Window, px};
use harbor_github::GitHubApi;
use harbor_sync::SqliteStore;
use harbor_sync::{ActivityState, SyncPolicy};

use crate::{
    actions::{PanelTab, PullRequestMetadataField},
    diff::parse_files_with_syntax,
};

use super::{
    ActionRuntimeState, AppView, DIFF_LIST_OVERDRAW, GitHubAuthStatus, GitHubCliAvailability,
    OVERVIEW_LIST_OVERDRAW, PANEL_LIST_OVERDRAW, PullRequestFilters, ReviewComposerState,
    ReviewRuntimeState, SettingsSection,
    external_apps::ExternalAppAvailability,
    state::{
        ChangedFilesUiState, ChecksUiState, NotificationState, OverviewUiState, PanelListState,
        PullRequestDetailUiState, PullRequestInboxState, PullRequestSearchState,
        PullRequestSelectionState, RepositoryActionsUiState, RepositoryUiState, SyncRuntimeState,
        WorkspaceTasks,
    },
};

impl AppView {
    pub fn new(
        github_api: Arc<dyn GitHubApi>,
        storage: Option<std::result::Result<SqliteStore, String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_startup_tasks_and_github_api(window, cx, true, github_api, storage)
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
        Self::new_with_startup_tasks_and_github_api(
            window,
            cx,
            false,
            github_api,
            Some(Err("storage is disabled in this test".to_string())),
        )
    }

    fn new_with_startup_tasks_and_github_api(
        window: &mut Window,
        cx: &mut Context<Self>,
        start_startup_tasks: bool,
        github_api: Arc<dyn GitHubApi>,
        storage: Option<std::result::Result<SqliteStore, String>>,
    ) -> Self {
        let pull_requests = Vec::new();
        let files = Vec::new();
        let pull_request_reviews = Vec::new();
        let review_threads = Vec::new();
        let review_comment_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder("Leave a comment")
                .clean_on_escape()
        });
        let review_thread_reply_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 5)
                .placeholder("Reply to thread")
                .clean_on_escape()
        });
        let review_comment_edit_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("Edit comment")
                .clean_on_escape()
        });
        let pending_review_body_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("Review summary")
                .clean_on_escape()
        });
        let command_palette = cx.new(|cx| CommandState::new(window, cx));
        let review_action_comment_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder("Review comment")
                .clean_on_escape()
        });
        let overview_comment_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(4)
                .placeholder("Add your comment here…")
                .clean_on_escape()
        });
        let pull_request_description_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(8, 24)
                .placeholder("Pull request description")
                .clean_on_escape()
        });
        let pull_request_reviewer_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(PullRequestMetadataField::Reviewer.input_placeholder())
                .clean_on_escape()
        });
        let pull_request_assignee_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(PullRequestMetadataField::Assignee.input_placeholder())
                .clean_on_escape()
        });
        let pull_request_label_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(PullRequestMetadataField::Label.input_placeholder())
                .clean_on_escape()
        });
        let repository_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search repositories...")
                .clean_on_escape()
        });
        let pull_request_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search pull requests on GitHub...")
                .clean_on_escape()
        });
        let mut subscriptions = vec![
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
                Self::on_review_input_event,
            ),
            cx.subscribe_in(&overview_comment_input, window, Self::on_review_input_event),
            cx.subscribe_in(
                &pull_request_description_input,
                window,
                Self::on_review_input_event,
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
        let diffs = parse_files_with_syntax(&files, &cx.theme().highlight_theme);
        let status = if start_startup_tasks {
            "Initializing local storage...".to_string()
        } else {
            "Ready".to_string()
        };

        let log_search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search logs…")
                .clean_on_escape()
        });
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            pull_requests,
            github_api,
            workflow_logs: None,
            workflow_log_input: log_search,
            workflow_log_subscription: None,
            auth_generation: 0,
            cache_account: None,
            auth_status: GitHubAuthStatus::Loading,
            github_cli_availability: GitHubCliAvailability::Checking,
            github_auth_popover_open: false,
            settings_open: false,
            settings_section: SettingsSection::GitHub,
            preferences: super::settings::PreferencesState::default(),
            diff_display: super::diff_display::DiffDisplayState::default(),
            auth_switch_status: None,
            tasks: WorkspaceTasks::default(),
            repository_state: RepositoryUiState::new(
                repository_search_input,
                start_startup_tasks,
                storage,
            ),
            repository_actions_state: RepositoryActionsUiState::new(),
            detail_state: PullRequestDetailUiState::new(files, diffs),
            review_state: ReviewRuntimeState::new(
                pull_request_reviews,
                review_threads,
                ReviewComposerState::new(
                    review_comment_input,
                    review_thread_reply_input,
                    review_comment_edit_input,
                    pending_review_body_input,
                ),
            ),
            notification_state: NotificationState::default(),
            sync_runtime: SyncRuntimeState::new(
                if window.is_window_active() {
                    ActivityState::Focused
                } else {
                    ActivityState::Background
                },
                SyncPolicy::default(),
            ),
            pr_list_scroll: UniformListScrollHandle::new(),
            file_list_scroll: UniformListScrollHandle::new(),
            diff_list_state: ListState::new(0, ListAlignment::Top, px(DIFF_LIST_OVERDRAW)),
            diff_list_items: Arc::from([]),
            active_commit_sha: None,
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
            selection_state: PullRequestSelectionState::default(),
            active_tab: PanelTab::Overview,
            pull_request_inbox: PullRequestInboxState::visible_by_default(),
            prefetch_inbox_counts: start_startup_tasks,
            pull_request_inbox_search_open: false,
            pull_request_search_state: PullRequestSearchState::default(),
            pull_request_filter_popover_open: false,
            pull_request_filters: PullRequestFilters::default(),
            file_filter_popover_open: false,
            review_action_comment_target: None,
            review_action_comment_input,
            command_palette,
            overview_comment_input,
            pull_request_description_editing: false,
            pull_request_description_input,
            pull_request_reviewer_input,
            pull_request_assignee_input,
            pull_request_label_input,
            pull_request_metadata_options: Default::default(),
            pull_request_switcher_selection: 0,
            pull_request_search_input,
            external_app_availability: ExternalAppAvailability::default(),
            changed_files_state: ChangedFilesUiState::default(),
            changed_file_cache: Default::default(),
            checks_state: ChecksUiState::default(),
            action_runtime: ActionRuntimeState::default(),
            merge_bypass_enabled: false,
            status,
            pending_error_toasts: Vec::new(),
            _subscriptions: subscriptions,
        };

        if start_startup_tasks {
            view.refresh_external_app_availability(cx);
            view.ensure_sync_loop(cx);
        }

        view
    }

    pub fn finish_storage_initialization(
        &mut self,
        storage: std::result::Result<SqliteStore, String>,
        cx: &mut Context<Self>,
    ) {
        match storage {
            Ok(store) => {
                self.repository_state.set_store(store);
                self.status = "Loading saved workspace state…".to_string();
                self.load_preferences(cx);
            }
            Err(error) => {
                self.repository_state.clear_store_with_error(error);
                self.status = "Failed to initialize repository storage".to_string();
                self.load_github_credentials(cx);
            }
        }
        cx.notify();
    }
}
