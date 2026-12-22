use std::sync::Arc;

use gpui::{AppContext, TestAppContext};

use crate::{
    actions::SignOutOfGitHub,
    test_fixtures::{patched_diff_file, pull_request, workflow_run},
    test_support::github_error,
    workspace::{
        AppView, AuthSwitchStatus, GitHubAuthSource, GitHubAuthStatus, GitHubCliAvailability,
        PullRequestInboxCacheKey, SignInSurface,
        test_support::{FakeGitHubApi, open_workspace_window},
    },
};
use harbor_github::{GitHubAuthApi, GitHubError};

use super::init_workspace_service_test;

#[test]
fn fake_github_api_records_auth_calls() {
    let api = FakeGitHubApi::default();

    api.configure_token("oauth-token".to_string())
        .expect("fake oauth token auth should succeed");
    api.configure_gh_cli()
        .expect("fake github cli auth should succeed");
    api.clear_auth().expect("fake auth clear should succeed");

    assert_eq!(
        api.calls(),
        vec!["configure_token", "configure_gh_cli", "clear_auth",]
    );
}

#[gpui::test]
async fn signed_out_state_clears_visible_github_content(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let (view_entity, cx) = init_workspace_service_test(cx, api);

    view_entity.update(cx, |view, cx| {
        view.auth.status = GitHubAuthStatus::SignedOut;
        view.set_configured_repository(pull_request.repo.clone(), cx);
        view.set_inbox_rows(vec![pull_request], cx);
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(vec![patched_diff_file()], Vec::new());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
        });
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
            detail
                .review_state_mut_for_test()
                .start_pending_review_submission();
            detail
                .review_state_mut_for_test()
                .start_review_thread_action("thread".into());
        });
        view.cache_current_pull_request_inbox_snapshot(cx);
        let detail_key = view
            .update_detail(cx, |detail, _| detail.selected_pull_request_detail_key())
            .unwrap();
        let inbox_key = PullRequestInboxCacheKey::new(
            view.pull_request_inbox.rows()[0].repo.clone(),
            view.pull_request_inbox.mode(),
        );
        assert!(
            view.detail
                .read(cx)
                .account_for_test()
                .detail_cache
                .get(&detail_key)
                .is_some()
        );
        assert!(view.account.inbox_cache.snapshot(&inbox_key).is_some());
        view.pull_request_inbox.start_loading();
        view.account.login = Some("octocat".to_string());
        view.account.notification_state.pending_pull_request =
            Some(view.pull_request_inbox.rows()[0].clone());

        view.show_github_sign_in_required(cx);

        assert!(view.pull_request_inbox.rows().is_empty());
        assert!(view.current_repository().is_none());
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .files()
                .is_empty()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .workflow_runs()
                .is_empty()
        );
        assert!(!view.pull_request_inbox.load.is_loading());
        assert!(
            view.detail
                .read(cx)
                .account_for_test()
                .detail_cache
                .get(&detail_key)
                .is_none()
        );
        assert!(view.account.inbox_cache.snapshot(&inbox_key).is_none());
        // The signed-out session drops these requests' results, so nothing else clears them.
        let review_state = &view.detail.read(cx).review_state_for_test();
        assert!(!review_state.is_submitting_pending_review());
        assert!(!review_state.thread_action_running());
        assert!(view.account.login.is_none());
        assert!(
            view.account
                .notification_state
                .pending_pull_request
                .is_none()
        );
        assert_eq!(
            view.status,
            "Choose a GitHub sign-in method to load repositories"
        );
    });
}

#[gpui::test]
async fn delayed_account_response_cannot_replace_new_session(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let old_account = api.pending_current_user();
    let new_account = api.pending_current_user();
    let (view_entity, cx) = init_workspace_service_test(cx, api);
    view_entity.update(cx, |view, cx| {
        view.finish_authenticated_github_sign_in(GitHubAuthSource::GhCli, cx);
    });
    cx.run_until_parked();
    view_entity.update(cx, |view, cx| {
        view.finish_authenticated_github_sign_in(GitHubAuthSource::OAuth, cx);
    });
    cx.run_until_parked();
    new_account.send(Ok("new-account".into())).unwrap();
    cx.run_until_parked();
    old_account.send(Ok("old-account".into())).unwrap();
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.account.login.as_deref(), Some("new-account"));
        assert!(matches!(&view.auth.status, GitHubAuthStatus::SignedIn { login: Some(login), .. } if login == "new-account"));
    });
}

#[gpui::test]
async fn sign_in_stays_loading_until_account_resolves(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let account = api.pending_current_user();
    let (view_entity, cx) = init_workspace_service_test(cx, api);
    view_entity.update(cx, |view, cx| {
        view.finish_authenticated_github_sign_in(GitHubAuthSource::GhCli, cx);
    });
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| {
        assert!(view.pull_request_workspace_loading());
    });
    drop(account);
}

#[gpui::test]
async fn unreachable_github_retries_the_account_lookup_without_logging_an_error(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_current_user(Err(GitHubError::ConnectionUnavailable));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());
    view_entity.update(cx, |view, cx| {
        view.finish_authenticated_github_sign_in(GitHubAuthSource::GhCli, cx);
    });
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| {
        assert!(view.account.login.is_none());
        assert!(
            !view
                .error_log
                .entries()
                .any(|entry| entry.message.contains("Could not identify GitHub account"))
        );
    });

    api.push_current_user(Ok("octocat".to_string()));
    view_entity.update(cx, |view, cx| view.retry_account_lookup(cx));
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.account.login.as_deref(), Some("octocat"));
        assert_eq!(
            view.auth.status,
            signed_in("octocat", GitHubAuthSource::GhCli)
        );
    });
}

fn signed_in(login: &str, source: GitHubAuthSource) -> GitHubAuthStatus {
    GitHubAuthStatus::SignedIn {
        login: Some(login.to_string()),
        source,
    }
}

// These workspaces have no database, so remembering or forgetting the sign-in method always
// fails. A sign-in or sign-out must come through that unchanged.

#[gpui::test]
async fn github_cli_sign_in_survives_a_failed_preference_save(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::signed_out());
    api.push_gh_cli_preflight(Ok(()));
    api.push_current_user(Ok("octocat".to_string()));
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update(cx, |view, cx| {
        view.sign_in_with_github_cli(SignInSurface::Gate, cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert!(
            view.error_log
                .entries()
                .any(|entry| entry.message.contains("failed to save auth source"))
        );
        assert_eq!(
            view.auth.status,
            signed_in("octocat", GitHubAuthSource::GhCli)
        );
        assert_eq!(view.account.login.as_deref(), Some("octocat"));
    });
    assert_eq!(api.calls()[..2], ["gh_cli_preflight", "configure_gh_cli"]);
}

#[gpui::test]
async fn failed_github_cli_check_leaves_the_gate_signed_out(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::signed_out());
    api.push_gh_cli_preflight(Err(GitHubError::MissingCli));
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update(cx, |view, cx| {
        view.sign_in_with_github_cli(SignInSurface::Gate, cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert_eq!(view.auth.status, GitHubAuthStatus::SignedOut);
        assert!(matches!(
            view.auth.cli_availability,
            GitHubCliAvailability::Unavailable {
                retryable: false,
                ..
            }
        ));
    });
    assert_eq!(api.calls(), vec!["gh_cli_preflight"]);
}

#[gpui::test]
async fn failed_switch_to_github_cli_keeps_the_current_session(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_gh_cli_preflight(Err(GitHubError::UnauthenticatedCli));
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update(cx, |view, cx| {
        view.auth.status = signed_in("octocat", GitHubAuthSource::OAuth);
        view.sign_in_with_github_cli(SignInSurface::Settings, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert!(matches!(
            view.auth_switch_status(),
            Some(AuthSwitchStatus::Failed(_))
        ));
        assert_eq!(
            view.auth.status,
            signed_in("octocat", GitHubAuthSource::OAuth)
        );
    });
    assert!(api.has_auth());
    assert_eq!(api.calls(), vec!["gh_cli_preflight"]);
}

#[gpui::test]
async fn device_sign_in_shows_the_code_then_signs_in_once_approved(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::signed_out());
    let approval = api.push_device_sign_in("8F0B-1F01");
    api.push_current_user(Ok("octocat".to_string()));
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update(cx, |view, cx| {
        view.sign_in_with_github_oauth(SignInSurface::Gate, cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert!(matches!(
            &view.auth.status,
            GitHubAuthStatus::SigningIn { user_code, .. } if user_code == "8F0B-1F01"
        ));
    });
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("8F0B-1F01".to_string())
    );
    assert!(!api.has_auth());

    approval
        .send(Ok("token".to_string()))
        .expect("the sign-in should still be waiting for approval");
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert_eq!(
            view.auth.status,
            signed_in("octocat", GitHubAuthSource::OAuth)
        );
    });
    assert!(api.calls().contains(&"configure_token".to_string()));
}

#[gpui::test]
async fn cancelling_device_sign_in_ignores_a_later_approval(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::signed_out());
    let approval = api.push_device_sign_in("8F0B-1F01");
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update(cx, |view, cx| {
        view.sign_in_with_github_oauth(SignInSurface::Gate, cx)
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| view.cancel_github_device_sign_in(cx));
    // The cancelled request may already have dropped its end of the channel.
    drop(approval.send(Ok("token".to_string())));
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert_eq!(view.auth.status, GitHubAuthStatus::SignedOut);
    });
    assert!(!api.calls().contains(&"configure_token".to_string()));
}

#[gpui::test]
async fn sign_in_gate_shows_the_step_it_is_on(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::signed_out());
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| AppView::new_with_github_api(api, window, cx))
    });
    let steps = [
        (GitHubAuthStatus::Loading, "auth-gate-loading"),
        (GitHubAuthStatus::SignedOut, "auth-gate-methods"),
        (
            GitHubAuthStatus::SigningIn {
                user_code: "8F0B-1F01".to_string(),
                verification_uri: "https://github.com/login/device".to_string(),
            },
            "auth-gate-device-code",
        ),
        // A failure keeps both methods on offer.
        (
            GitHubAuthStatus::Failed("expired".to_string()),
            "auth-gate-methods",
        ),
    ];

    for (status, step) in steps {
        let failed = matches!(status, GitHubAuthStatus::Failed(_));
        view.update(cx, |view, cx| {
            view.auth.status = status;
            cx.notify();
        });
        cx.refresh().expect("the gate should render");
        cx.run_until_parked();

        assert!(cx.debug_bounds(step).is_some(), "{step} should show");
        assert_eq!(cx.debug_bounds("auth-gate-error").is_some(), failed);
    }
}

#[gpui::test]
async fn rejected_device_code_in_settings_keeps_the_current_session(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let approval = api.push_device_sign_in("8F0B-1F01");
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update(cx, |view, cx| {
        view.auth.status = signed_in("octocat", GitHubAuthSource::GhCli);
        view.sign_in_with_github_oauth(SignInSurface::Settings, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(matches!(
            view.auth_switch_status(),
            Some(AuthSwitchStatus::WaitingOAuth { .. })
        ));
    });

    approval
        .send(Err(github_error("device code expired")))
        .expect("the sign-in should still be waiting for approval");
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert!(matches!(
            view.auth_switch_status(),
            Some(AuthSwitchStatus::Failed(message)) if message.contains("device code expired")
        ));
        assert_eq!(
            view.auth.status,
            signed_in("octocat", GitHubAuthSource::GhCli)
        );
    });
    assert_eq!(api.calls(), vec!["start_device_sign_in"]);
}

#[gpui::test]
async fn sign_out_stays_signed_out_when_the_saved_method_cannot_be_removed(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_gh_cli_preflight(Ok(()));
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update_in(cx, |view, window, cx| {
        view.auth.status = signed_in("octocat", GitHubAuthSource::OAuth);
        view.sign_out_of_github(&SignOutOfGitHub, window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert!(view.error_log.entries().any(|entry| {
            entry
                .message
                .contains("Failed to remove GitHub auth preference")
        }));
        assert_eq!(view.auth.status, GitHubAuthStatus::SignedOut);
        assert_eq!(view.auth.cli_availability, GitHubCliAvailability::Available);
    });
    assert!(!api.has_auth());
    assert_eq!(api.calls(), vec!["clear_auth", "gh_cli_preflight"]);
}
