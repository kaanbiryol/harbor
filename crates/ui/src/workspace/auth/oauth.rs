use std::pin::Pin;

use gpui::{AppContext, ClipboardItem, Context, Task, Window};
use harbor_github::GitHubDeviceSignIn;

use crate::{
    actions::{SignInToGitHub, SwitchGitHubAuthToOAuth},
    async_updates::SessionUpdateExt,
    workspace::{
        AppView, AuthSwitchStatus, SignInSurface,
        auth::{
            GITHUB_CREDENTIAL_URL, GITHUB_OAUTH_CLIENT_ID_ENV, github_oauth_client_id,
            save_github_auth_source,
        },
    },
};

use crate::workspace::{GitHubAuthSource, GitHubAuthStatus};

const GITHUB_CREDENTIAL_USERNAME: &str = "github";

impl AppView {
    pub(in crate::workspace) fn sign_in_to_github(
        &mut self,
        _: &SignInToGitHub,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_gate_sign_in_while_signed_in(cx) {
            return;
        }
        self.sign_in_with_github_oauth(SignInSurface::Gate, cx);
    }

    pub(in crate::workspace) fn switch_github_auth_to_oauth(
        &mut self,
        _: &SwitchGitHubAuthToOAuth,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_github_auth_source() == Some(GitHubAuthSource::OAuth) {
            self.set_status("GitHub OAuth is already selected".to_string(), cx);
            return;
        }
        self.sign_in_with_github_oauth(SignInSurface::Settings, cx);
    }

    pub(in crate::workspace) fn sign_in_with_github_oauth(
        &mut self,
        surface: SignInSurface,
        cx: &mut Context<Self>,
    ) {
        let Some(client_id) = github_oauth_client_id() else {
            let message = format!("Set {GITHUB_OAUTH_CLIENT_ID_ENV} to sign in with GitHub");
            match surface {
                SignInSurface::Gate => {
                    self.auth.status = GitHubAuthStatus::MissingClientId;
                    if !self.github_api.has_auth() {
                        self.show_github_sign_in_required(cx);
                    }
                }
                SignInSurface::Settings => {
                    self.settings.auth_switch_status =
                        Some(AuthSwitchStatus::Failed(message.clone()));
                }
            }
            self.set_status(message, cx);
            return;
        };

        match surface {
            SignInSurface::Gate => {
                self.auth.status = GitHubAuthStatus::Loading;
                self.auth.popover_open = false;
            }
            SignInSurface::Settings => {
                self.settings.auth_switch_status = Some(AuthSwitchStatus::StartingOAuth);
            }
        }
        self.set_status("Starting GitHub sign in".to_string(), cx);
        let github_api = self.github_api.clone();
        let task =
            cx.background_spawn(async move { github_api.start_device_sign_in(client_id).await });

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update_or_log(
                cx,
                "failed to update github device flow state",
                move |view, cx| {
                    match result {
                        Ok(GitHubDeviceSignIn {
                            user_code,
                            verification_uri,
                            token,
                        }) => {
                            cx.write_to_clipboard(ClipboardItem::new_string(user_code.clone()));
                            cx.open_url(&verification_uri);
                            match surface {
                                SignInSurface::Gate => {
                                    view.auth.status = GitHubAuthStatus::SigningIn {
                                        user_code: user_code.clone(),
                                        verification_uri,
                                    };
                                }
                                SignInSurface::Settings => {
                                    view.settings.auth_switch_status =
                                        Some(AuthSwitchStatus::WaitingOAuth {
                                            user_code: user_code.clone(),
                                            verification_uri,
                                        });
                                }
                            }
                            view.set_status(
                                "Enter the GitHub device code in your browser".to_string(),
                                cx,
                            );
                            view.wait_for_github_device_approval(user_code, token, surface, cx);
                        }
                        Err(error) => view.fail_github_sign_in(
                            surface,
                            "Failed to start GitHub sign in",
                            error.to_string(),
                            cx,
                        ),
                    }

                    cx.notify();
                },
            );
        }));
    }

    /// The device code and verification address `surface` is showing, if it is waiting on
    /// one.
    fn shown_device_code(&self, surface: SignInSurface) -> Option<(&str, &str)> {
        match surface {
            SignInSurface::Gate => match &self.auth.status {
                GitHubAuthStatus::SigningIn {
                    user_code,
                    verification_uri,
                } => Some((user_code, verification_uri)),
                _ => None,
            },
            SignInSurface::Settings => match &self.settings.auth_switch_status {
                Some(AuthSwitchStatus::WaitingOAuth {
                    user_code,
                    verification_uri,
                }) => Some((user_code, verification_uri)),
                _ => None,
            },
        }
    }

    pub(in crate::workspace) fn open_github_device_verification(
        &mut self,
        surface: SignInSurface,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, verification_uri)) = self.shown_device_code(surface) {
            cx.open_url(verification_uri);
        }
    }

    /// Goes back to choosing a sign-in method. Without this, a device code nobody enters keeps
    /// the gate waiting until GitHub expires it.
    pub(in crate::workspace) fn cancel_github_device_sign_in(&mut self, cx: &mut Context<Self>) {
        self.tasks.set_auth_task(Task::ready(()));
        self.auth.status = GitHubAuthStatus::SignedOut;
        cx.notify();
    }

    pub(in crate::workspace) fn copy_github_device_code(
        &mut self,
        surface: SignInSurface,
        cx: &mut Context<Self>,
    ) {
        if let Some((user_code, _)) = self.shown_device_code(surface) {
            cx.write_to_clipboard(ClipboardItem::new_string(user_code.to_string()));
            self.set_status("Copied GitHub device code".to_string(), cx);
        }
    }

    fn wait_for_github_device_approval(
        &mut self,
        user_code: String,
        token: Pin<Box<dyn Future<Output = harbor_github::Result<String>> + Send>>,
        surface: SignInSurface,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_spawn(token);

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update_or_log(
                cx,
                "failed to update github token state",
                move |view, cx| {
                    match result {
                        Ok(token) => view.persist_github_token(token, surface, cx),
                        Err(error) => {
                            // A newer sign-in attempt replaced this device code.
                            let still_showing_this_device_code = view
                                .shown_device_code(surface)
                                .is_some_and(|(shown, _)| shown == user_code);
                            if still_showing_this_device_code {
                                view.fail_github_sign_in(
                                    surface,
                                    "GitHub sign in failed",
                                    error.to_string(),
                                    cx,
                                );
                            }
                        }
                    }
                    cx.notify();
                },
            );
        }));
    }

    fn persist_github_token(
        &mut self,
        token: String,
        surface: SignInSurface,
        cx: &mut Context<Self>,
    ) {
        let github_api = self.github_api.clone();
        let configure_task = cx.background_spawn({
            let token = token.clone();
            async move { github_api.configure_token(token) }
        });

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let configured = configure_task.await;
            this.update_or_log(
                cx,
                "failed to update github token state",
                move |view, cx| {
                    match configured {
                        Ok(()) => {
                            view.finish_authenticated_github_sign_in(GitHubAuthSource::OAuth, cx);
                            view.save_github_oauth_sign_in(token, cx);
                        }
                        Err(error) => view.fail_github_sign_in(
                            surface,
                            "Failed to configure GitHub OAuth token",
                            error.to_string(),
                            cx,
                        ),
                    }
                    cx.notify();
                },
            );
        }));
    }

    /// Remembers the OAuth sign-in for the next launch. The session is already live, so a
    /// failure here is reported and leaves the sign-in alone.
    fn save_github_oauth_sign_in(&mut self, token: String, cx: &mut Context<Self>) {
        let write_token_task = cx.write_credentials(
            GITHUB_CREDENTIAL_URL,
            GITHUB_CREDENTIAL_USERNAME,
            token.as_bytes(),
        );
        let store = self.storage();
        let write_source_task = cx.background_spawn(async move {
            save_github_auth_source(store, GitHubAuthSource::OAuth).await
        });

        self.tasks.set_auth_task(cx.spawn(async move |this, cx| {
            let write_token_result = write_token_task.await;
            let write_source_result = write_source_task.await;
            this.update_or_log(
                cx,
                "failed to update github credential save state",
                move |view, cx| {
                    if let Err(error) = write_token_result {
                        view.report_error(
                            format!("Signed in, but failed to save GitHub auth: {error}"),
                            cx,
                        );
                    }
                    if let Err(error) = write_source_result {
                        view.report_error(
                            format!(
                                "Signed in, but failed to save GitHub auth preference: {error}"
                            ),
                            cx,
                        );
                    }
                },
            );
        }));
    }
}
