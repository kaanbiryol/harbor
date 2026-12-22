pub(super) mod cli;
pub(super) mod oauth;
pub(super) mod state;

use gpui::{AppContext, Context, ScrollStrategy, Window};
use harbor_github::GitHubError;
use harbor_storage::{AccountCache, SqliteStore};

use crate::{actions::SignOutOfGitHub, async_updates::SessionUpdateExt, workspace::AppView};

use super::{
    AuthSwitchStatus, GitHubAuthSource, GitHubAuthStatus, GitHubCliAvailability, SelectionChange,
    SignInSurface, repository_actions::RepositoryActionsUiState, state::AccountState,
};

pub(super) const GITHUB_CREDENTIAL_URL: &str = "harbor://github/oauth";
pub(super) const GITHUB_OAUTH_CLIENT_ID_ENV: &str = "HARBOR_GITHUB_OAUTH_CLIENT_ID";
const DEFAULT_GITHUB_OAUTH_CLIENT_ID: &str = "Ov23liH046TDAFHhtJEU";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccountLookup {
    Initial,
    Retry,
}

impl AppView {
    pub(in crate::workspace) fn auth_status(&self) -> &GitHubAuthStatus {
        &self.auth.status
    }

    pub(in crate::workspace) fn github_auth_gate_visible(&self) -> bool {
        matches!(
            self.auth_status(),
            GitHubAuthStatus::SignedOut
                | GitHubAuthStatus::MissingClientId
                | GitHubAuthStatus::SigningIn { .. }
        ) || (!self.github_api.has_auth()
            && !matches!(self.auth_status(), GitHubAuthStatus::SignedIn { .. }))
    }

    pub(in crate::workspace) fn github_cli_availability(&self) -> &GitHubCliAvailability {
        &self.auth.cli_availability
    }

    pub(in crate::workspace) fn current_github_auth_source(&self) -> Option<GitHubAuthSource> {
        match self.auth_status() {
            GitHubAuthStatus::SignedIn { source, .. } => Some(*source),
            _ => None,
        }
    }

    pub(in crate::workspace) fn github_oauth_unavailable_reason(&self) -> Option<&'static str> {
        github_oauth_client_id()
            .is_none()
            .then_some("Set HARBOR_GITHUB_OAUTH_CLIENT_ID to enable device login.")
    }

    pub(in crate::workspace) fn github_auth_popover_open(&self) -> bool {
        self.auth.popover_open
            && matches!(
                self.auth.status,
                GitHubAuthStatus::SigningIn { .. }
                    | GitHubAuthStatus::SignedOut
                    | GitHubAuthStatus::MissingClientId
                    | GitHubAuthStatus::Failed(_)
                    | GitHubAuthStatus::SignedIn { .. }
            )
    }

    /// The gate's sign-in commands stay in the command palette, but a failure there would sign
    /// out the current session. Switching methods while signed in goes through Settings.
    pub(super) fn refuse_gate_sign_in_while_signed_in(&mut self, cx: &mut Context<Self>) -> bool {
        let signed_in = matches!(self.auth.status, GitHubAuthStatus::SignedIn { .. });
        if signed_in {
            self.set_status(
                "Already signed in to GitHub; change the sign-in method in Settings".to_string(),
                cx,
            );
        }
        signed_in
    }

    /// Shows a failed sign-in where it was started. A failed switch in settings leaves the
    /// current session alone.
    pub(super) fn fail_github_sign_in(
        &mut self,
        surface: SignInSurface,
        context: &str,
        error: String,
        cx: &mut Context<Self>,
    ) {
        let message = format!("{context}: {error}");
        match surface {
            SignInSurface::Gate => {
                self.auth.status = GitHubAuthStatus::Failed(error);
                self.auth.popover_open = true;
                if !self.github_api.has_auth() {
                    self.show_github_sign_in_required(cx);
                }
            }
            SignInSurface::Settings => {
                self.settings.auth_switch_status = Some(AuthSwitchStatus::Failed(message.clone()));
            }
        }
        self.set_status(message, cx);
    }

    fn fail_github_credential_load(&mut self, error: String, cx: &mut Context<Self>) {
        self.auth.status = GitHubAuthStatus::Failed(error);
        if !self.github_api.has_auth() {
            self.show_github_sign_in_required(cx);
        }
        self.set_status("Failed to load GitHub credentials".to_string(), cx);
    }

    pub(in crate::workspace) fn open_github_auth_popover(&mut self, cx: &mut Context<Self>) {
        self.auth.popover_open = true;
        cx.notify();
    }

    pub(in crate::workspace) fn dismiss_github_auth_popover(&mut self, cx: &mut Context<Self>) {
        self.auth.popover_open = false;
        if self.github_api.has_auth() {
            cx.notify();
            return;
        }

        match &self.auth.status {
            GitHubAuthStatus::SigningIn { .. } => {
                self.set_status("Waiting for GitHub authorization".to_string(), cx);
            }
            GitHubAuthStatus::MissingClientId | GitHubAuthStatus::Failed(_) => {
                self.auth.status = GitHubAuthStatus::SignedOut;
                self.show_github_sign_in_required(cx);
            }
            GitHubAuthStatus::Loading
            | GitHubAuthStatus::SignedOut
            | GitHubAuthStatus::SignedIn { .. } => {}
        }
        cx.notify();
    }

    pub(super) fn load_github_credentials(&mut self, cx: &mut Context<Self>) {
        self.auth.status = GitHubAuthStatus::Loading;
        self.auth.cli_availability = GitHubCliAvailability::Checking;
        self.auth.popover_open = false;
        let store = self.storage();
        let source_task =
            cx.background_spawn(async move { load_saved_github_auth_source(store).await });

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let source_result = source_task.await;

            this.update_or_log(cx, "failed to update github auth state", move |view, cx| {
                match source_result {
                    Ok(Some(GitHubAuthSource::GhCli)) => {
                        view.sign_in_with_github_cli(SignInSurface::Gate, cx);
                    }
                    Ok(source @ (Some(GitHubAuthSource::OAuth) | None)) => {
                        view.load_github_oauth_credentials(source, cx);
                    }
                    Err(error) => {
                        view.fail_github_credential_load(error, cx);
                    }
                }

                cx.notify();
            });
        }));
    }

    fn load_github_oauth_credentials(
        &mut self,
        saved_source: Option<GitHubAuthSource>,
        cx: &mut Context<Self>,
    ) {
        let token_task = cx.read_credentials(GITHUB_CREDENTIAL_URL);
        let github_api = self.github_api.clone();

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let token_result = token_task
                .await
                .map(|credential| credential.map(|(_username, password)| password))
                .map_err(|error| error.to_string());
            let configured = match token_result {
                Ok(Some(password)) => {
                    let configure_task = cx.background_spawn(async move {
                        let token =
                            String::from_utf8(password).map_err(|error| error.to_string())?;
                        github_api
                            .configure_token(token)
                            .map_err(|error| error.to_string())
                    });
                    Ok(Some(configure_task.await))
                }
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };

            this.update_or_log(
                cx,
                "failed to update github oauth state",
                move |view, cx| {
                    match configured {
                        Ok(Some(Ok(()))) => view.finish_authenticated_github_sign_in(
                            saved_source.unwrap_or(GitHubAuthSource::OAuth),
                            cx,
                        ),
                        Ok(Some(Err(error))) => {
                            view.auth.popover_open = true;
                            view.fail_github_credential_load(error, cx);
                        }
                        Ok(None) => {
                            view.auth.status = GitHubAuthStatus::SignedOut;
                            if !view.github_api.has_auth() {
                                view.show_github_sign_in_required(cx);
                            }
                            view.probe_github_cli_availability(cx);
                        }
                        Err(error) => {
                            view.fail_github_credential_load(error, cx);
                        }
                    }

                    cx.notify();
                },
            );
        }));
    }

    pub(super) fn sign_out_of_github(
        &mut self,
        _: &SignOutOfGitHub,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delete_token_task = cx.delete_credentials(GITHUB_CREDENTIAL_URL);
        let store = self.storage();
        let delete_source_task =
            cx.background_spawn(async move { delete_saved_github_auth_source(store).await });
        let clear_result = self.github_api.clear_auth();
        self.auth.status = GitHubAuthStatus::SignedOut;
        self.auth.popover_open = false;
        self.show_github_sign_in_required(cx);
        self.probe_github_cli_availability(cx);
        match clear_result {
            Ok(()) => self.set_status("Signed out of GitHub".to_string(), cx),
            Err(error) => self.report_error(
                format!("Signed out locally, but failed to clear client: {error}"),
                cx,
            ),
        }

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let delete_token_result = delete_token_task.await;
            let delete_source_result = delete_source_task.await;
            this.update_or_log(
                cx,
                "failed to update github sign out state",
                move |view, cx| {
                    if let Some(message) = credential_removal_failure(delete_token_result) {
                        view.report_error(
                            format!("Failed to remove GitHub credentials: {message}"),
                            cx,
                        );
                    }
                    if let Err(error) = delete_source_result {
                        view.report_error(
                            format!("Failed to remove GitHub auth preference: {error}"),
                            cx,
                        );
                    }
                    cx.notify();
                },
            );
        }));

        cx.notify();
    }

    pub(super) fn finish_authenticated_github_sign_in(
        &mut self,
        source: GitHubAuthSource,
        cx: &mut Context<Self>,
    ) {
        self.clear_authenticated_github_content(cx);
        // Stored repositories load only after the account lookup returns, so keep
        // the workspace in its loading state instead of flashing an empty one.
        self.repository_state.start_loading();
        self.auth.status = GitHubAuthStatus::SignedIn {
            login: None,
            source,
        };
        self.settings.auth_switch_status = None;
        self.auth.popover_open = false;
        self.set_status(
            match source {
                GitHubAuthSource::OAuth => "Signed in to GitHub".to_string(),
                GitHubAuthSource::GhCli => "Signed in with GitHub CLI".to_string(),
            },
            cx,
        );
        // The sync loop may be sleeping through an idle delay it chose before sign-in, which
        // would hold back the first notification and Dock badge check for up to a minute.
        self.tasks.clear_sync_task();
        self.ensure_sync_loop(cx);
        self.refresh_authenticated_github_user(AccountLookup::Initial, cx);
    }

    pub(super) fn show_github_sign_in_required(&mut self, cx: &mut Context<Self>) {
        self.clear_authenticated_github_content(cx);
        self.set_status(
            match &self.auth.status {
                GitHubAuthStatus::Loading => "Checking GitHub sign-in…".to_string(),
                GitHubAuthStatus::SigningIn { .. } => {
                    "Finish GitHub sign in in your browser".to_string()
                }
                GitHubAuthStatus::MissingClientId => {
                    format!("Set {GITHUB_OAUTH_CLIENT_ID_ENV} to sign in with GitHub")
                }
                GitHubAuthStatus::Failed(error) => format!("GitHub sign in failed: {error}"),
                GitHubAuthStatus::SignedOut => {
                    "Choose a GitHub sign-in method to load repositories".to_string()
                }
                GitHubAuthStatus::SignedIn { .. } => "Signed in to GitHub".to_string(),
            },
            cx,
        );
    }

    pub(super) fn github_api_for_request(&self) -> std::sync::Arc<dyn harbor_github::GitHubApi> {
        crate::async_updates::github_api_for_request(&self.github_api)
    }

    pub(in crate::workspace) fn cache_store(&self) -> Option<AccountCache> {
        let account = self.account.login.as_deref()?;
        self.storage().map(|store| store.for_account(account))
    }

    /// Looks the account up again after an earlier lookup failed, for example because GitHub
    /// was unreachable at launch. Without an account the disk cache stays disabled.
    pub(super) fn retry_account_lookup(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.auth.status,
            GitHubAuthStatus::SignedIn { login: None, .. }
        ) && self.github_api.has_auth()
            && !self.account.login_lookup_running
        {
            self.refresh_authenticated_github_user(AccountLookup::Retry, cx);
        }
    }

    fn refresh_authenticated_github_user(&mut self, lookup: AccountLookup, cx: &mut Context<Self>) {
        let github_api = self.github_api.clone();
        self.account.login_lookup_running = true;

        self.spawn_in_session(
            "failed to update github account state",
            async move { github_api.current_user().await },
            move |view, result, cx| match result {
                Ok(login) => {
                    view.account.login_lookup_running = false;
                    if let GitHubAuthStatus::SignedIn { source, .. } = view.auth.status {
                        if !view.github_api.has_auth() {
                            view.repository_state.finish_loading();
                            return;
                        }
                        view.auth.status = GitHubAuthStatus::SignedIn {
                            login: Some(login.clone()),
                            source,
                        };
                        view.account.login = Some(login);
                        view.sync_detail_context(cx);
                        view.load_repository_preferences(cx);
                    }
                }
                Err(error) => {
                    view.account.login_lookup_running = false;
                    tracing::warn!(%error, ?lookup, "failed to load signed-in github account");
                    // A failed retry stays quiet: the first failure was already shown, and the
                    // workspace was already loaded without an account.
                    if lookup == AccountLookup::Retry
                        || !matches!(view.auth.status, GitHubAuthStatus::SignedIn { .. })
                    {
                        return;
                    }
                    view.load_repository_preferences(cx);
                    // Being offline is not worth an entry in the error log: the lookup is
                    // retried with every sync, and the status bar already says it.
                    if matches!(error, GitHubError::ConnectionUnavailable) {
                        view.set_status("Can’t reach GitHub. Retrying…".to_string(), cx);
                    } else {
                        view.report_error(
                            format!(
                                "Could not identify GitHub account; disk cache disabled: {error}"
                            ),
                            cx,
                        );
                    }
                }
            },
            cx,
        )
        .detach();
    }

    pub(super) fn clear_authenticated_github_content(&mut self, cx: &mut Context<Self>) {
        self.auth_generation = self.auth_generation.wrapping_add(1);
        self.account = AccountState::default();
        self.notification_inbox
            .update(cx, |inbox, cx| inbox.reset(cx));
        self.tasks.cancel_account_tasks();
        self.repository_actions = RepositoryActionsUiState::new();
        self.sync_runtime.clear();
        self.clear_pull_request_search();
        self.repository_state.clear();
        self.pull_request_inbox.reset_load();
        self.pull_request_inbox.clear_rows();
        // The next account starts on its inbox, not on the pull request the last one had open.
        self.pull_request_inbox.set_visible(true);
        self.reset_pull_request_filters();
        self.change_selection(SelectionChange::ClearAccount, cx);
        self.inbox_ui.switcher_selection = 0;
        self.inbox_ui
            .list_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
    }
}

pub(super) async fn load_saved_github_auth_source(
    store: Option<SqliteStore>,
) -> Result<Option<GitHubAuthSource>, String> {
    let store = store.ok_or_else(|| "storage was not initialized".to_string())?;
    store
        .load_github_auth_source()
        .await
        .map_err(|error| error.to_string())
}

pub(super) async fn save_github_auth_source(
    store: Option<SqliteStore>,
    source: GitHubAuthSource,
) -> Result<(), String> {
    let store = store.ok_or_else(|| "storage was not initialized".to_string())?;
    store
        .save_github_auth_source(source)
        .await
        .map_err(|error| error.to_string())
}

async fn delete_saved_github_auth_source(store: Option<SqliteStore>) -> Result<(), String> {
    let store = store.ok_or_else(|| "storage was not initialized".to_string())?;
    store
        .delete_github_auth_source()
        .await
        .map_err(|error| error.to_string())
}

pub(super) fn github_oauth_client_id() -> Option<String> {
    std::env::var(GITHUB_OAUTH_CLIENT_ID_ENV)
        .ok()
        .and_then(normalize_github_oauth_client_id)
        .or_else(|| normalize_github_oauth_client_id(DEFAULT_GITHUB_OAUTH_CLIENT_ID.to_string()))
}

fn normalize_github_oauth_client_id(client_id: String) -> Option<String> {
    let client_id = client_id.trim();
    (!client_id.is_empty()).then(|| client_id.to_string())
}

/// The Security framework's `errSecItemNotFound`.
#[cfg(target_os = "macos")]
const KEYCHAIN_ITEM_NOT_FOUND: i32 = -25300;

/// Why removing the saved token failed, unless there was no token to remove.
pub(super) fn credential_removal_failure(result: gpui::Result<()>) -> Option<String> {
    let error = result.err()?;
    #[cfg(target_os = "macos")]
    if let Some(gpui_apple::keychain::KeychainError::Security {
        status: KEYCHAIN_ITEM_NOT_FOUND,
        ..
    }) = error.downcast_ref()
    {
        return None;
    }
    Some(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};

    use crate::workspace::{AuthSwitchStatus, test_support::open_workspace_window};

    #[test]
    fn normalizes_github_oauth_client_ids() {
        assert_eq!(
            normalize_github_oauth_client_id("  client-id  ".to_string()),
            Some("client-id".to_string())
        );
        assert_eq!(normalize_github_oauth_client_id("   ".to_string()), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn removing_a_token_that_is_not_saved_is_not_a_failure() {
        use gpui_apple::keychain::{KeychainError, KeychainOperation};

        let delete_failure = |status| {
            credential_removal_failure(Err(KeychainError::Security {
                operation: KeychainOperation::Delete,
                status,
            }
            .into()))
        };

        assert_eq!(credential_removal_failure(Ok(())), None);
        assert_eq!(delete_failure(KEYCHAIN_ITEM_NOT_FOUND), None);
        // errSecAuthFailed
        assert!(delete_failure(-25293).is_some());
    }

    #[gpui::test]
    async fn dismissing_github_auth_popover_keeps_pending_sign_in(cx: &mut TestAppContext) {
        let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
            view.update(cx, |view, cx| {
                view.auth.status = GitHubAuthStatus::SigningIn {
                    user_code: "8F0B-1F01".to_string(),
                    verification_uri: "https://github.com/login/device".to_string(),
                };
                view.auth.popover_open = true;
                view.tasks
                    .set_auth_task(cx.spawn(async move |_view, _cx| {}));

                view.dismiss_github_auth_popover(cx);

                assert_eq!(
                    view.auth.status,
                    GitHubAuthStatus::SigningIn {
                        user_code: "8F0B-1F01".to_string(),
                        verification_uri: "https://github.com/login/device".to_string(),
                    }
                );
                assert!(!view.github_auth_popover_open());
                assert!(view.tasks.has_auth_task());
                assert_eq!(view.status, "Waiting for GitHub authorization");
            });
            view
        });

        view_entity.read_with(cx, |view, _| {
            assert!(matches!(
                view.auth.status,
                GitHubAuthStatus::SigningIn { .. }
            ));
        });
    }

    #[gpui::test]
    async fn pending_auth_switch_preserves_current_source(cx: &mut TestAppContext) {
        let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
            view.update(cx, |view, _| {
                view.auth.status = GitHubAuthStatus::SignedIn {
                    login: Some("octocat".to_string()),
                    source: GitHubAuthSource::GhCli,
                };
                view.settings.auth_switch_status = Some(AuthSwitchStatus::StartingOAuth);

                assert_eq!(
                    view.current_github_auth_source(),
                    Some(GitHubAuthSource::GhCli)
                );
                assert_eq!(
                    view.auth_switch_status(),
                    Some(&AuthSwitchStatus::StartingOAuth)
                );
            });
            view
        });

        view_entity.read_with(cx, |view, _| {
            assert_eq!(
                view.current_github_auth_source(),
                Some(GitHubAuthSource::GhCli)
            );
        });
    }
}
