use std::sync::Arc;

use gpui::TestAppContext;

use crate::{
    test_fixtures::{patched_diff_file, pull_request, workflow_run},
    workspace::{
        GitHubAuthSource, GitHubAuthStatus, PullRequestInboxCacheKey, test_support::FakeGitHubApi,
    },
};
use harbor_github::GitHubAuthApi;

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
        view.repository_state
            .select_repository(pull_request.repo.clone());
        view.set_inbox_rows(vec![pull_request], cx);
        view.update_detail(cx, |detail, _| {
            detail
                .selected
                .detail
                .replace_diff_files(vec![patched_diff_file()], Vec::new());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
        });
        view.update_detail(cx, |detail, cx| {
            detail.cache_current_pull_request_detail_snapshot(cx);
        });
        view.cache_current_pull_request_inbox_snapshot(cx);
        let detail_key = view
            .update_detail(cx, |detail, _| detail.selected_pull_request_detail_key())
            .unwrap();
        let inbox_key = PullRequestInboxCacheKey::new(
            view.pull_request_inbox.pull_requests[0].repo.clone(),
            view.pull_request_inbox.mode(),
        );
        assert!(
            view.detail
                .read(cx)
                .account
                .detail_cache
                .get(&detail_key)
                .is_some()
        );
        assert!(view.account.inbox_cache.snapshot(&inbox_key).is_some());
        view.pull_request_inbox.start_loading();
        view.account.login = Some("octocat".to_string());
        view.account.notification_state.pending_pull_request =
            Some(view.pull_request_inbox.pull_requests[0].clone());

        view.show_github_sign_in_required(cx);

        assert!(view.pull_request_inbox.pull_requests.is_empty());
        assert!(view.current_repository().is_none());
        assert!(view.detail.read(cx).selected.detail.files().is_empty());
        assert!(
            view.detail
                .read(cx)
                .selected
                .detail
                .workflow_runs()
                .is_empty()
        );
        assert!(!view.pull_request_inbox.load.is_loading());
        assert!(
            view.detail
                .read(cx)
                .account
                .detail_cache
                .get(&detail_key)
                .is_none()
        );
        assert!(view.account.inbox_cache.snapshot(&inbox_key).is_none());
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
