use crate::gpui_component::{Root, WindowExt};
use crate::workspace::AuthSwitchStatus;
use gpui::{AppContext, Context, PathPromptOptions, Task, Window};
use harbor_domain::preferences::AppPreferences;
use harbor_sync::SyncPolicy;

use crate::{
    actions::{CloseSettings, OpenSettings},
    icons::Octicon,
    workspace::{AppView, GitHubAuthSource},
};

pub(crate) struct SettingsUiState {
    pub(crate) open: bool,
    pub(crate) section: SettingsSection,
    pub(crate) auth_switch_status: Option<AuthSwitchStatus>,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            open: false,
            section: SettingsSection::GitHub,
            auth_switch_status: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SettingsSection {
    General,
    Notifications,
    LocalDevelopment,
    GitHub,
}

impl SettingsSection {
    pub(crate) const ALL: [Self; 4] = [
        Self::General,
        Self::Notifications,
        Self::LocalDevelopment,
        Self::GitHub,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Notifications => "Notifications",
            Self::LocalDevelopment => "Local development",
            Self::GitHub => "GitHub",
        }
    }

    pub(crate) fn icon(self) -> Octicon {
        match self {
            Self::General => Octicon::Gear,
            Self::Notifications => Octicon::Bell,
            Self::LocalDevelopment => Octicon::Terminal,
            Self::GitHub => Octicon::MarkGithub,
        }
    }
}

#[derive(Default)]
pub(crate) struct PreferencesState {
    pub(crate) value: AppPreferences,
    pub(crate) error: Option<String>,
    pub(crate) loading: bool,
    /// The stored settings could not be read. Saving would replace them with the defaults.
    stored_unreadable: bool,
    revision: u64,
    save_task: Option<Task<()>>,
}

impl AppView {
    #[cfg(test)]
    pub(in crate::workspace) fn settings_open(&self) -> bool {
        self.settings.open
    }

    #[cfg(test)]
    pub(in crate::workspace) fn settings_section(&self) -> SettingsSection {
        self.settings.section
    }

    pub(in crate::workspace) fn auth_switch_status(&self) -> Option<&AuthSwitchStatus> {
        self.settings.auth_switch_status.as_ref()
    }

    pub(in crate::workspace) fn open_github_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.open = true;
        self.settings.section = SettingsSection::GitHub;
        self.auth.popover_open = false;
        self.close_transient_ui(cx);
        if self.current_github_auth_source() == Some(GitHubAuthSource::OAuth) {
            self.probe_github_cli_availability(cx);
        }
        cx.notify();
        self.open_settings_dialog(window, cx);
        cx.notify();
    }

    pub(super) fn open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_github_settings(window, cx);
        self.settings.section = SettingsSection::General;
        cx.notify();
    }

    pub(super) fn close_settings(
        &mut self,
        _: &CloseSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.open = false;
        if window.root::<Root>().flatten().is_some() {
            window.close_dialog(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn update_preferences(
        &mut self,
        update: impl FnOnce(&mut AppPreferences),
        cx: &mut Context<Self>,
    ) {
        let previous = self.preferences.value.clone();
        update(&mut self.preferences.value);
        self.preferences.value.normalize();
        if previous == self.preferences.value {
            return;
        }
        self.preferences.revision += 1;
        self.apply_preferences(&previous, cx);
        if !previous.notifications.enabled && self.preferences.value.notifications.enabled {
            self.confirm_notifications_enabled(cx);
        }
        self.save_preferences(cx);
        cx.notify();
    }

    fn apply_preferences(&mut self, previous: &AppPreferences, cx: &mut Context<Self>) {
        self.sync_detail_context(cx);
        self.update_detail(cx, |detail, cx| {
            detail.apply_display_preferences(previous, cx)
        });
        if !self.notification_checks_enabled() {
            self.stop_notification_checks(cx);
        }
        let preferences = &self.preferences.value;
        if previous.for_you != preferences.for_you {
            self.account.for_you.arrange(&preferences.for_you);
        }
        self.sync_runtime.set_policy(SyncPolicy {
            focused_interval: preferences.focused_refresh.duration().unwrap_or_default(),
            background_interval: preferences
                .background_refresh
                .duration()
                .unwrap_or_default(),
            notification_interval: preferences
                .notifications
                .check_interval
                .duration()
                .unwrap_or_default(),
        });
        if previous.focused_refresh != preferences.focused_refresh
            || previous.background_refresh != preferences.background_refresh
            || previous.notifications.check_interval != preferences.notifications.check_interval
        {
            self.tasks.clear_sync_task();
            self.ensure_sync_loop(cx);
        }
    }

    pub(super) fn load_preferences(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.storage() else {
            return;
        };
        self.preferences.loading = true;
        let task = cx.background_spawn(async move { store.load_preferences().await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(error) = this.update(cx, |view, cx| {
                view.preferences.loading = false;
                match result {
                    Ok(stored) => {
                        // Settings changed before storage was ready are kept on top of the
                        // stored ones, instead of replacing them all.
                        let edited_before_loading = view.preferences.revision != 0;
                        let preferences = stored
                            .with_changes(&AppPreferences::default(), &view.preferences.value);
                        let previous = std::mem::replace(&mut view.preferences.value, preferences);
                        view.apply_preferences(&previous, cx);
                        if edited_before_loading {
                            view.save_preferences(cx);
                        }
                    }
                    Err(error) => {
                        view.preferences.stored_unreadable = true;
                        view.preferences.error = Some(format!("Could not load settings: {error}"))
                    }
                }
                view.load_github_credentials(cx);
                view.load_repository_preferences(cx);
                cx.notify();
            }) {
                tracing::warn!(%error, "failed to load preferences into workspace");
            }
        })
        .detach();
    }

    fn save_preferences(&mut self, cx: &mut Context<Self>) {
        if self.preferences.save_task.is_some() {
            return;
        }
        if self.preferences.stored_unreadable {
            self.preferences.error = Some(
                "Settings apply for this session only, because the saved ones could not be read."
                    .to_string(),
            );
            return;
        }
        let Some(store) = self.storage() else {
            self.preferences.error = Some(
                "Settings apply for this session, but local storage is unavailable.".to_string(),
            );
            return;
        };
        self.preferences.error = None;
        self.preferences.save_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let (preferences, revision) = match this.update(cx, |view, _| {
                    (view.preferences.value.clone(), view.preferences.revision)
                }) {
                    Ok(snapshot) => snapshot,
                    Err(error) => {
                        tracing::warn!(%error, "failed to read preferences for saving");
                        return;
                    }
                };
                let store = store.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { store.save_preferences(&preferences).await })
                    .await;
                if let Err(error) = &result {
                    tracing::warn!(%error, "failed to persist preferences");
                }
                match this.update(cx, |view, cx| {
                    if view.preferences.revision != revision {
                        return true;
                    }
                    view.preferences.error = result
                        .err()
                        .map(|error| format!("Could not save settings: {error}"));
                    view.preferences.save_task = None;
                    cx.notify();
                    false
                }) {
                    Ok(true) => continue,
                    Ok(false) => return,
                    Err(error) => {
                        tracing::warn!(%error, "failed to finish saving preferences");
                        return;
                    }
                }
            }
        }));
    }

    pub(in crate::workspace) fn choose_worktree_directory(&mut self, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose a folder for PR worktrees".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = selected.await;
            if let Err(error) = this.update(cx, |view, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            view.update_preferences(
                                |preferences| preferences.worktree_directory = Some(path),
                                cx,
                            );
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        view.preferences.error =
                            Some(format!("Could not choose worktree folder: {error}"))
                    }
                    Err(error) => {
                        view.preferences.error =
                            Some(format!("Folder picker was interrupted: {error}"))
                    }
                }
                cx.notify();
            }) {
                tracing::warn!(%error, "failed to update worktree folder preference");
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};

    use crate::workspace::test_support::open_workspace_window;

    #[gpui::test]
    async fn settings_sections_render_and_github_entry_opens_account_settings(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| AppView::new_without_startup_tasks(window, cx))
        });
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.open_settings(&OpenSettings, window, cx))
        });
        for section in SettingsSection::ALL {
            view.update(cx, |view, cx| {
                view.settings.section = section;
                cx.notify();
            });
            cx.refresh().expect("settings section renders");
            let bounds = cx
                .debug_bounds("settings-section-content")
                .expect("settings content");
            assert!(bounds.size.height > gpui::px(0.0) && bounds.size.height <= gpui::px(440.0));
        }
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.close_settings(&CloseSettings, window, cx);
                view.open_github_settings(window, cx);
                assert_eq!(view.settings.section, SettingsSection::GitHub);
            })
        });
    }

    #[gpui::test]
    async fn rapid_preference_changes_persist_the_latest_value(cx: &mut TestAppContext) {
        use harbor_storage::{SqliteStore, StorageConfig};
        // SQLite wakes futures from threads outside GPUI's test dispatcher.
        cx.executor().allow_parking();
        let path = std::env::temp_dir().join(format!(
            "harbor-preferences-{}-{}.sqlite3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("test time")
                .as_nanos()
        ));
        let store = cx
            .background_executor
            .spawn({
                let path = path.clone();
                async move {
                    SqliteStore::connect(StorageConfig {
                        database_path: path,
                    })
                    .await
                    .expect("test store")
                }
            })
            .await;
        cx.update(crate::gpui_component::init);
        let (view, cx) = cx.add_window_view(AppView::new_without_startup_tasks);
        let save = view.update(cx, |view, cx| {
            view.set_storage(store.clone(), cx);
            for font_size in 10..=24 {
                view.update_preferences(
                    |preferences| preferences.code_font_size = font_size as f32,
                    cx,
                );
            }
            view.update_preferences(|preferences| preferences.wrap_diff_lines = false, cx);
            view.preferences.save_task.take().expect("save task")
        });
        save.await;
        let loaded = cx
            .background_executor
            .spawn(async move { store.load_preferences().await.expect("saved preferences") })
            .await;
        assert_eq!(loaded.code_font_size, 24.0);
        assert!(!loaded.wrap_diff_lines);
        view.read_with(cx, |view, _| assert!(view.preferences.error.is_none()));
        cx.background_executor
            .spawn(async move {
                std::fs::remove_file(path).expect("remove test database");
            })
            .await;
    }

    #[gpui::test]
    async fn changes_do_not_replace_saved_settings_that_could_not_be_read(cx: &mut TestAppContext) {
        use harbor_storage::{SqliteStore, StorageConfig};
        // SQLite wakes futures from threads outside GPUI's test dispatcher.
        cx.executor().allow_parking();
        let database_path = std::env::temp_dir().join(format!(
            "harbor-unreadable-preferences-{}.sqlite3",
            std::process::id()
        ));
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("test store");
        let saved = r#"{"code_font_size":"from a newer version"}"#;
        store
            .save_app_setting("preferences", saved)
            .await
            .expect("save settings");
        cx.update(crate::gpui_component::init);
        let (view, cx) = cx.add_window_view(AppView::new_without_startup_tasks);

        view.update(cx, |view, cx| {
            view.set_storage(store.clone(), cx);
            view.load_preferences(cx);
        });
        cx.condition(&view, |view, _| view.preferences.error.is_some())
            .await;
        view.update(cx, |view, cx| {
            view.update_preferences(|preferences| preferences.wrap_diff_lines = false, cx);
            assert!(view.preferences.save_task.is_none());
            assert!(!view.preferences.value.wrap_diff_lines);
        });

        assert_eq!(
            store
                .load_app_setting("preferences")
                .await
                .expect("load settings")
                .as_deref(),
            Some(saved)
        );
        std::fs::remove_file(database_path).expect("remove test database");
    }

    #[test]
    fn auth_switch_status_messages_describe_pending_work() {
        assert_eq!(
            AuthSwitchStatus::CheckingGitHubCli.label(),
            "Checking GitHub CLI"
        );
        assert_eq!(
            AuthSwitchStatus::StartingOAuth.label(),
            "Starting GitHub OAuth"
        );
        assert!(
            AuthSwitchStatus::WaitingOAuth {
                user_code: "ABCD-1234".to_string(),
                verification_uri: "https://github.com/login/device".to_string(),
            }
            .message()
            .contains("current GitHub session remains active")
        );
    }

    #[gpui::test]
    async fn github_account_settings_open_and_close(cx: &mut TestAppContext) {
        let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
            view.update(cx, |view, cx| {
                view.auth.popover_open = true;
                view.open_settings(&OpenSettings, window, cx);

                assert!(view.settings_open());
                assert_eq!(view.settings_section(), SettingsSection::General);
                assert!(!view.auth.popover_open);

                view.close_settings(&CloseSettings, window, cx);
                assert!(!view.settings_open());
            });
            view
        });

        view_entity.read_with(cx, |view, _| {
            assert!(!view.settings_open());
        });
    }
}
