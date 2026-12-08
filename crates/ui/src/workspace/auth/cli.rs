use gpui::{AppContext, Context, Window};
use harbor_github::{GhCliTransport, GitHubError};

use crate::{
    actions::{SwitchGitHubAuthToGhCli, UseGitHubCli},
    workspace::{
        AppView, AuthSwitchStatus,
        async_updates::AppViewAsyncUpdateExt,
        auth::{GITHUB_CREDENTIAL_URL, is_missing_credential_error, save_github_auth_source},
    },
};

use crate::workspace::{GitHubAuthSource, GitHubAuthStatus, GitHubCliAvailability};

impl AppView {
    pub(in crate::workspace) fn use_github_cli(
        &mut self,
        _: &UseGitHubCli,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sign_in_with_github_cli(true, cx);
    }

    pub(in crate::workspace) fn switch_github_auth_to_gh_cli(
        &mut self,
        _: &SwitchGitHubAuthToGhCli,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_github_auth_source() == Some(GitHubAuthSource::GhCli) {
            self.set_status("GitHub CLI is already selected".to_string(), cx);
            return;
        }

        self.settings.auth_switch_status = Some(AuthSwitchStatus::CheckingGitHubCli);
        self.auth.cli_availability = GitHubCliAvailability::Checking;
        self.status = "Checking GitHub CLI authentication".to_string();
        let task = cx.background_spawn(async move { preflight_github_cli().await });

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update_or_log(
                cx,
                "failed to update github cli switch state",
                move |view, cx| {
                    match result {
                        Ok(()) => {
                            view.auth.cli_availability = GitHubCliAvailability::Available;
                            match view.configure_github_cli_auth() {
                                Ok(()) => {
                                    view.finish_authenticated_github_sign_in(
                                        GitHubAuthSource::GhCli,
                                        cx,
                                    );
                                    view.persist_github_cli_auth_source(cx);
                                }
                                Err(error) => {
                                    let message =
                                        format!("Failed to configure GitHub CLI auth: {error}");
                                    view.settings.auth_switch_status =
                                        Some(AuthSwitchStatus::Failed(message.clone()));
                                    view.status = message;
                                }
                            }
                        }
                        Err(error) => {
                            let reason = view.record_github_cli_failure(error);
                            view.settings.auth_switch_status =
                                Some(AuthSwitchStatus::Failed(reason.to_string()));
                            view.status = reason.to_string();
                        }
                    }

                    cx.notify();
                },
            );
        }));
    }

    pub(in crate::workspace) fn sign_in_with_github_cli(
        &mut self,
        persist_source: bool,
        cx: &mut Context<Self>,
    ) {
        self.auth.status = GitHubAuthStatus::Loading;
        self.auth.popover_open = false;
        self.auth.cli_availability = GitHubCliAvailability::Checking;
        self.status = "Checking GitHub CLI authentication".to_string();
        let task = cx.background_spawn(async move { preflight_github_cli().await });

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update_or_log(
                cx,
                "failed to update github cli auth state",
                move |view, cx| {
                    match result {
                        Ok(()) => {
                            view.auth.cli_availability = GitHubCliAvailability::Available;
                            match view.configure_github_cli_auth() {
                                Ok(()) => {
                                    view.finish_authenticated_github_sign_in(
                                        GitHubAuthSource::GhCli,
                                        cx,
                                    );
                                    if persist_source {
                                        view.persist_github_cli_auth_source(cx);
                                    }
                                }
                                Err(error) => {
                                    view.auth.status = GitHubAuthStatus::Failed(error.clone());
                                    view.auth.popover_open = true;
                                    view.status =
                                        format!("Failed to configure GitHub CLI auth: {error}");
                                }
                            }
                        }
                        Err(error) => {
                            let reason = view.record_github_cli_failure(error);
                            view.auth.status = GitHubAuthStatus::SignedOut;
                            view.show_github_sign_in_required();
                            view.status = reason.to_string();
                        }
                    }

                    cx.notify();
                },
            );
        }));
    }

    fn persist_github_cli_auth_source(&mut self, cx: &mut Context<Self>) {
        let delete_token_task = cx.delete_credentials(GITHUB_CREDENTIAL_URL);
        let store = self.repository_state.store();
        let write_source_task = cx.background_spawn(async move {
            save_github_auth_source(store, GitHubAuthSource::GhCli).await
        });

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let delete_token_result = delete_token_task.await;
            let write_source_result = write_source_task.await;

            this.update_or_log(
                cx,
                "failed to update github cli credential state",
                move |view, cx| {
                    if let Err(error) = delete_token_result {
                        let message = error.to_string();
                        if !is_missing_credential_error(&message) {
                            view.auth.status = GitHubAuthStatus::Failed(message.clone());
                            view.set_status(format!(
                                "Signed in with GitHub CLI, but failed to remove saved token: {message}"
                            ), cx);
                            return;
                        }
                    }

                    if let Err(error) = write_source_result {
                        view.auth.status = GitHubAuthStatus::Failed(error.clone());
                        view.status =
                            format!("Signed in with GitHub CLI, but failed to save auth source: {error}");
                    }

                    cx.notify();
                },
            );
        }));
    }

    fn configure_github_cli_auth(&self) -> std::result::Result<(), String> {
        self.github_api
            .configure_gh_cli()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn probe_github_cli_availability(&mut self, cx: &mut Context<Self>) {
        self.auth.cli_availability = GitHubCliAvailability::Checking;
        let task = cx.background_spawn(async move { preflight_github_cli().await });

        cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update_or_log(
                cx,
                "failed to update github cli availability",
                move |view, cx| {
                    match result {
                        Ok(()) => view.auth.cli_availability = GitHubCliAvailability::Available,
                        Err(error) => {
                            view.record_github_cli_failure(error);
                        }
                    }
                    cx.notify();
                },
            );
        })
        .detach();
    }

    fn record_github_cli_failure(&mut self, error: GitHubError) -> &'static str {
        let (reason, retryable) = match error {
            GitHubError::ConnectionUnavailable => (
                "Can’t reach GitHub. Check your internet connection and try again.",
                true,
            ),
            GitHubError::MissingCli => (
                "GitHub CLI is not installed or not available on PATH.",
                false,
            ),
            GitHubError::Unauthenticated | GitHubError::UnauthenticatedCli => {
                ("Run gh auth login in your terminal to sign in.", false)
            }
            _ => (
                "Could not check GitHub CLI. Run gh auth status in your terminal for details.",
                true,
            ),
        };
        self.auth.cli_availability = GitHubCliAvailability::Unavailable { reason, retryable };
        reason
    }
}

async fn preflight_github_cli() -> harbor_github::Result<()> {
    GhCliTransport::default().preflight().await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::TestAppContext;

    use super::*;
    use crate::workspace::test_support::{FakeGitHubApi, init_workspace_service_test};

    #[gpui::test]
    async fn github_cli_connection_failure_can_be_retried(cx: &mut TestAppContext) {
        let (view_entity, cx) = init_workspace_service_test(cx, Arc::new(FakeGitHubApi::default()));

        view_entity.update(cx, |view, _| {
            let reason = view.record_github_cli_failure(GitHubError::ConnectionUnavailable);
            assert_eq!(
                reason,
                "Can’t reach GitHub. Check your internet connection and try again."
            );
            let availability = view.github_cli_availability();
            assert_eq!(availability.unavailable_reason(), Some(reason));
            assert!(availability.can_use());
            assert!(availability.can_retry());

            view.record_github_cli_failure(GitHubError::UnauthenticatedCli);
            assert!(!view.github_cli_availability().can_use());
        });
    }
}
