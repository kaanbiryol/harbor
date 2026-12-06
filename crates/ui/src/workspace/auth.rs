use gpui::{AppContext, Context, Window};
use harbor_sync::SqliteStore;

use crate::{
    actions::SignOutOfGitHub,
    workspace::{AppView, async_updates::AppViewAsyncUpdateExt},
};

use super::{GitHubAuthSource, GitHubAuthStatus, GitHubCliAvailability};

pub(super) const GITHUB_CREDENTIAL_URL: &str = "harbor://github/oauth";
pub(super) const GITHUB_OAUTH_CLIENT_ID_ENV: &str = "HARBOR_GITHUB_OAUTH_CLIENT_ID";
const DEFAULT_GITHUB_OAUTH_CLIENT_ID: &str = "Ov23liH046TDAFHhtJEU";

impl AppView {
    pub(crate) fn auth_status(&self) -> &GitHubAuthStatus {
        &self.auth_status
    }

    pub(crate) fn github_auth_gate_visible(&self) -> bool {
        matches!(
            self.auth_status(),
            GitHubAuthStatus::SignedOut
                | GitHubAuthStatus::MissingClientId
                | GitHubAuthStatus::SigningIn { .. }
        ) || (!self.github_api.has_auth()
            && !matches!(self.auth_status(), GitHubAuthStatus::SignedIn { .. }))
    }

    pub(crate) fn github_cli_availability(&self) -> &GitHubCliAvailability {
        &self.github_cli_availability
    }

    pub(crate) fn current_github_auth_source(&self) -> Option<GitHubAuthSource> {
        match self.auth_status() {
            GitHubAuthStatus::SignedIn { source, .. } => Some(*source),
            _ => None,
        }
    }

    pub(crate) fn github_oauth_unavailable_reason(&self) -> Option<&'static str> {
        github_oauth_client_id()
            .is_none()
            .then_some("Set HARBOR_GITHUB_OAUTH_CLIENT_ID to enable device login.")
    }

    pub(crate) fn github_auth_popover_open(&self) -> bool {
        self.github_auth_popover_open
            && matches!(
                self.auth_status,
                GitHubAuthStatus::SigningIn { .. }
                    | GitHubAuthStatus::SignedOut
                    | GitHubAuthStatus::MissingClientId
                    | GitHubAuthStatus::Failed(_)
                    | GitHubAuthStatus::SignedIn { .. }
            )
    }

    pub(crate) fn open_github_auth_popover(&mut self, cx: &mut Context<Self>) {
        self.github_auth_popover_open = true;
        cx.notify();
    }

    pub(crate) fn dismiss_github_auth_popover(&mut self, cx: &mut Context<Self>) {
        self.github_auth_popover_open = false;
        if self.github_api.has_auth() {
            cx.notify();
            return;
        }

        match &self.auth_status {
            GitHubAuthStatus::SigningIn { .. } => {
                self.status = "Waiting for GitHub authorization".to_string();
            }
            GitHubAuthStatus::MissingClientId | GitHubAuthStatus::Failed(_) => {
                self.auth_status = GitHubAuthStatus::SignedOut;
                self.show_github_sign_in_required();
            }
            GitHubAuthStatus::Loading
            | GitHubAuthStatus::SignedOut
            | GitHubAuthStatus::SignedIn { .. } => {}
        }
        cx.notify();
    }

    pub(super) fn load_github_credentials(&mut self, cx: &mut Context<Self>) {
        self.auth_status = GitHubAuthStatus::Loading;
        self.github_cli_availability = GitHubCliAvailability::Checking;
        self.github_auth_popover_open = false;
        let store = self.repository_state.store();
        let source_task =
            cx.background_spawn(async move { load_saved_github_auth_source(store).await });

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let source_result = source_task.await;

            this.update_or_log(cx, "failed to update github auth state", move |view, cx| {
                match source_result {
                    Ok(Some(GitHubAuthSource::GhCli)) => {
                        view.sign_in_with_github_cli(true, cx);
                    }
                    Ok(source @ (Some(GitHubAuthSource::OAuth) | None)) => {
                        view.load_github_oauth_credentials(source, cx);
                    }
                    Err(error) => {
                        view.auth_status = GitHubAuthStatus::Failed(error);
                        if !view.github_api.has_auth() {
                            view.show_github_sign_in_required();
                        }
                        view.status = "Failed to load GitHub credentials".to_string();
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

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let token_result = token_task
                .await
                .map(|credential| credential.map(|(_username, password)| password))
                .map_err(|error| error.to_string());

            this.update_or_log(
                cx,
                "failed to update github oauth state",
                move |view, cx| {
                    match token_result {
                        Ok(Some(password)) => {
                            let token = String::from_utf8(password)
                                .map_err(|error| error.to_string())
                                .and_then(|token| {
                                    let source = saved_source.unwrap_or(GitHubAuthSource::OAuth);
                                    view.configure_github_token(token)?;
                                    Ok(source)
                                });
                            match token {
                                Ok(source) => view.finish_authenticated_github_sign_in(source, cx),
                                Err(error) => {
                                    view.auth_status = GitHubAuthStatus::Failed(error);
                                    view.github_auth_popover_open = true;
                                    if !view.github_api.has_auth() {
                                        view.show_github_sign_in_required();
                                    }
                                    view.status = "Failed to load GitHub credentials".to_string();
                                }
                            }
                        }
                        Ok(None) => {
                            view.auth_status = GitHubAuthStatus::SignedOut;
                            if !view.github_api.has_auth() {
                                view.show_github_sign_in_required();
                            }
                            view.probe_github_cli_availability(cx);
                        }
                        Err(error) => {
                            view.auth_status = GitHubAuthStatus::Failed(error);
                            if !view.github_api.has_auth() {
                                view.show_github_sign_in_required();
                            }
                            view.status = "Failed to load GitHub credentials".to_string();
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
        let store = self.repository_state.store();
        let delete_source_task = cx.background_spawn(async move {
            delete_saved_github_auth_source(store)
                .await
                .map_err(|error| error.to_string())
        });
        let clear_result = self.github_api.clear_auth();
        self.auth_status = GitHubAuthStatus::SignedOut;
        self.github_auth_popover_open = false;
        self.show_github_sign_in_required();
        self.probe_github_cli_availability(cx);
        self.status = match clear_result {
            Ok(()) => "Signed out of GitHub".to_string(),
            Err(error) => format!("Signed out locally, but failed to clear client: {error}"),
        };

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let delete_token_result = delete_token_task.await;
            let delete_source_result = delete_source_task.await;
            this.update_or_log(
                cx,
                "failed to update github sign out state",
                move |view, cx| {
                    if let Err(error) = delete_token_result {
                        let message = error.to_string();
                        if !is_missing_credential_error(&message) {
                            view.auth_status = GitHubAuthStatus::Failed(message.clone());
                            view.report_error(
                                format!("Failed to remove GitHub credentials: {message}"),
                                cx,
                            );
                        }
                    }
                    if let Err(error) = delete_source_result {
                        view.auth_status = GitHubAuthStatus::Failed(error.clone());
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
        self.clear_authenticated_github_content();
        // Stored repositories load only after the account lookup returns, so keep
        // the workspace in its loading state instead of flashing an empty one.
        self.repository_state.start_loading();
        self.auth_status = GitHubAuthStatus::SignedIn {
            login: None,
            source,
        };
        self.auth_switch_status = None;
        self.github_auth_popover_open = false;
        self.status = match source {
            GitHubAuthSource::OAuth => "Signed in to GitHub".to_string(),
            GitHubAuthSource::GhCli => "Signed in with GitHub CLI".to_string(),
        };
        // The sync loop may be sleeping through an idle delay it chose before sign-in, which
        // would hold back the first notification and Dock badge check for up to a minute.
        self.tasks.clear_sync_task();
        self.ensure_sync_loop(cx);
        self.refresh_authenticated_github_user(cx);
    }

    pub(super) fn show_github_sign_in_required(&mut self) {
        self.clear_authenticated_github_content();
        self.status = match &self.auth_status {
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
        };
    }

    pub(super) fn configure_github_token(&self, token: String) -> std::result::Result<(), String> {
        self.github_api
            .configure_token(token)
            .map_err(|error| error.to_string())
    }

    pub(super) fn github_api_for_request(&self) -> std::sync::Arc<dyn harbor_github::GitHubApi> {
        self.github_api
            .snapshot()
            .unwrap_or_else(|| self.github_api.clone())
    }

    pub(super) fn cache_store(&self) -> Option<SqliteStore> {
        let account = self.cache_account.as_deref()?;
        self.repository_state
            .store()
            .map(|store| store.for_account(account))
    }

    fn refresh_authenticated_github_user(&self, cx: &mut Context<Self>) {
        let auth_generation = self.auth_generation;
        let github_api = self.github_api.clone();
        let task = cx.background_spawn(async move { github_api.current_user().await });

        cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update_in_session_or_log(
                cx,
                auth_generation,
                "failed to update github account state",
                move |view, cx| match result {
                    Ok(login) => {
                        if let GitHubAuthStatus::SignedIn { source, .. } = view.auth_status {
                            if !view.github_api.has_auth() {
                                view.repository_state.finish_loading();
                                cx.notify();
                                return;
                            }
                            view.auth_status = GitHubAuthStatus::SignedIn {
                                login: Some(login.clone()),
                                source,
                            };
                            view.cache_account = Some(login.clone());
                            view.review_state.set_current_user_login(Some(login));
                            view.load_repository_preferences(cx);
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        if matches!(view.auth_status, GitHubAuthStatus::SignedIn { .. }) {
                            tracing::warn!(%error, "failed to load signed-in github account");
                            view.load_repository_preferences(cx);
                            view.status = format!(
                                "Could not identify GitHub account; disk cache disabled: {error}"
                            );
                            cx.notify();
                        }
                    }
                },
            );
        })
        .detach();
    }
}

pub(super) async fn load_saved_github_auth_source(
    store: Option<SqliteStore>,
) -> std::result::Result<Option<GitHubAuthSource>, String> {
    let store = store.ok_or_else(|| "storage was not initialized".to_string())?;
    let value = harbor_sync::load_github_auth_source(&store)
        .await
        .map_err(|error| error.to_string())?;

    Ok(value.and_then(|value| GitHubAuthSource::from_storage_value(&value)))
}

pub(super) async fn save_github_auth_source(
    store: Option<SqliteStore>,
    source: GitHubAuthSource,
) -> std::result::Result<(), String> {
    let store = store.ok_or_else(|| "storage was not initialized".to_string())?;
    harbor_sync::save_github_auth_source(&store, source.storage_value())
        .await
        .map_err(|error| error.to_string())
}

async fn delete_saved_github_auth_source(
    store: Option<SqliteStore>,
) -> std::result::Result<(), String> {
    let store = store.ok_or_else(|| "storage was not initialized".to_string())?;
    harbor_sync::delete_github_auth_source(&store)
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

pub(super) fn is_missing_credential_error(message: &str) -> bool {
    message.contains("-25300") || message.to_ascii_lowercase().contains("not found")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};

    use crate::workspace::{AuthSwitchStatus, test_support::open_workspace_window};

    #[test]
    fn saved_auth_source_parses_settings() {
        assert_eq!(
            GitHubAuthSource::from_storage_value("gh_cli"),
            Some(GitHubAuthSource::GhCli)
        );
        assert_eq!(GitHubAuthSource::from_storage_value("unknown"), None);
    }

    #[test]
    fn normalizes_github_oauth_client_ids() {
        assert_eq!(
            normalize_github_oauth_client_id("  client-id  ".to_string()),
            Some("client-id".to_string())
        );
        assert_eq!(normalize_github_oauth_client_id("   ".to_string()), None);
    }

    #[gpui::test]
    async fn dismissing_github_auth_popover_keeps_pending_sign_in(cx: &mut TestAppContext) {
        let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
            view.update(cx, |view, cx| {
                view.auth_status = GitHubAuthStatus::SigningIn {
                    user_code: "8F0B-1F01".to_string(),
                    verification_uri: "https://github.com/login/device".to_string(),
                };
                view.github_auth_popover_open = true;
                view.tasks
                    .set_auth_task(cx.spawn(async move |_view, _cx| {}));

                view.dismiss_github_auth_popover(cx);

                assert_eq!(
                    view.auth_status,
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
                view.auth_status,
                GitHubAuthStatus::SigningIn { .. }
            ));
        });
    }

    #[gpui::test]
    async fn pending_auth_switch_preserves_current_source(cx: &mut TestAppContext) {
        let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
            view.update(cx, |view, _| {
                view.auth_status = GitHubAuthStatus::SignedIn {
                    login: Some("octocat".to_string()),
                    source: GitHubAuthSource::GhCli,
                };
                view.auth_switch_status = Some(AuthSwitchStatus::StartingOAuth);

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
