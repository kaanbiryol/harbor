use std::sync::Arc;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use harbor_domain::{RepoId, Workflow, WorkflowState};
use harbor_github::WorkflowRunPage;

use crate::{
    actions::PanelTab,
    test_fixtures::{pull_request, test_time, workflow_run},
    workspace::{
        AppView, GitHubAuthSource, GitHubAuthStatus, MainView,
        test_support::{FakeGitHubApi, open_workspace_window},
    },
};

fn workflow() -> Workflow {
    Workflow {
        id: 9,
        name: "CI".to_string(),
        path: ".github/workflows/ci.yml".to_string(),
        state: WorkflowState::Active,
        html_url: "https://github.com/acme/app/blob/main/.github/workflows/ci.yml".to_string(),
        badge_url: None,
        created_at: test_time(),
        updated_at: test_time(),
    }
}

/// The workflow requests made so far, sorted, as the workflows and their runs load side by side
/// and the inbox behind them makes requests of its own.
fn workflow_calls(api: &FakeGitHubApi) -> Vec<String> {
    let mut calls = api.calls();
    calls.retain(|call| call.contains("workflow"));
    calls.sort();
    calls
}

/// A window on the inbox of `pull_request()`'s repository, with the shortcuts bound.
fn open_inbox(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
) -> (Entity<AppView>, &mut VisualTestContext) {
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::actions::bind_keys(cx);
        cx.new(|cx| {
            let mut view = AppView::new_with_github_api(api, window, cx);
            view.auth.status = GitHubAuthStatus::SignedIn {
                login: Some("octocat".to_string()),
                source: GitHubAuthSource::GhCli,
            };
            view.set_configured_repository(pull_request().repo, cx);
            view.set_inbox_rows(vec![pull_request()], cx);
            view
        })
    });
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
async fn actions_view_loads_repository_workflows_and_runs(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflows(Ok(vec![workflow()]));
    api.push_repository_workflow_runs(Ok(vec![workflow_run()]));
    let (view, cx) = open_inbox(cx, api.clone());
    assert!(workflow_calls(&api).is_empty());

    view.update(cx, |view, cx| view.show_main_view(MainView::Actions, cx));
    cx.run_until_parked();

    assert_eq!(
        workflow_calls(&api),
        vec!["list_repository_workflow_runs", "list_workflows"]
    );
    assert!(cx.debug_bounds("repository-actions").is_some());
    view.read_with(cx, |view, _| {
        assert_eq!(view.repository_actions.workflows(), &[workflow()]);
        assert_eq!(view.repository_actions.workflow_runs(), &[workflow_run()]);
    });

    api.push_workflow_runs_for_workflow(Ok(Vec::new()));
    view.update(cx, |view, cx| view.select_repository_workflow(Some(9), cx));
    cx.run_until_parked();

    assert!(workflow_calls(&api).contains(&"list_workflow_runs_for_workflow".to_string()));
    view.read_with(cx, |view, _| {
        assert_eq!(view.repository_actions.selected_workflow_id(), Some(9));
        assert!(view.repository_actions.workflow_runs().is_empty());
    });
}

#[gpui::test]
async fn more_runs_are_appended_and_kept_by_the_scheduled_refresh(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let first_run = workflow_run();
    let mut second_run = first_run.clone();
    second_run.id += 1;
    api.push_workflows(Ok(Vec::new()));
    api.push_repository_workflow_run_page(Ok(WorkflowRunPage {
        workflow_runs: vec![first_run.clone()],
        total_count: 2,
        next_page: Some(2),
    }));
    api.push_repository_workflow_run_page(Ok(WorkflowRunPage {
        workflow_runs: vec![second_run.clone()],
        total_count: 2,
        next_page: None,
    }));
    let (view, cx) = open_inbox(cx, api.clone());
    view.update(cx, |view, cx| view.show_main_view(MainView::Actions, cx));
    cx.run_until_parked();

    view.update(cx, |view, cx| view.load_more_repository_workflow_runs(cx));
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        view.sync_runtime
            .mark_stale(harbor_sync::SyncTarget::RepositoryActions);
        view.run_scheduled_sync(harbor_sync::SyncTarget::RepositoryActions, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        workflow_calls(&api),
        vec![
            "list_repository_workflow_runs",
            "list_repository_workflow_runs",
            "list_workflows"
        ]
    );
    view.read_with(cx, |view, _| {
        let actions = &view.repository_actions;
        assert_eq!(actions.workflow_runs(), &[first_run, second_run]);
        assert_eq!(actions.workflow_run_total_count(), Some(2));
        assert_eq!(actions.next_workflow_run_page(), None);
        assert_eq!(actions.more_runs_load.error(), None);
    });
}

#[gpui::test]
async fn scheduled_refresh_updates_the_runs_only_while_actions_are_shown(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut newer_run = workflow_run();
    newer_run.id += 1;
    api.push_workflows(Ok(Vec::new()));
    api.push_repository_workflow_runs(Ok(vec![workflow_run()]));
    api.push_repository_workflow_runs(Ok(vec![newer_run.clone()]));
    let (view, cx) = open_inbox(cx, api.clone());
    view.update(cx, |view, cx| view.show_main_view(MainView::Actions, cx));
    cx.run_until_parked();

    for visible in [false, true] {
        view.update(cx, |view, cx| {
            let main_view = if visible {
                MainView::Actions
            } else {
                MainView::PullRequests
            };
            view.show_main_view(main_view, cx);
            view.sync_runtime
                .mark_stale(harbor_sync::SyncTarget::RepositoryActions);
            view.run_scheduled_sync(harbor_sync::SyncTarget::RepositoryActions, cx);
        });
        cx.run_until_parked();
        assert_eq!(workflow_calls(&api).len(), if visible { 3 } else { 2 });
    }

    view.read_with(cx, |view, _| {
        assert_eq!(view.repository_actions.workflow_runs(), &[newer_run]);
    });
}

#[gpui::test]
async fn switching_repository_reloads_the_shown_actions(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let other = RepoId::new("acme", "other");
    api.push_workflows(Ok(vec![workflow()]));
    api.push_repository_workflow_runs(Ok(vec![workflow_run()]));
    api.push_workflows(Ok(Vec::new()));
    api.push_repository_workflow_runs(Ok(Vec::new()));
    let (view, cx) = open_inbox(cx, api);
    view.update(cx, |view, cx| view.show_main_view(MainView::Actions, cx));
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        view.switch_repository_actions(other.clone(), cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        let actions = &view.repository_actions;
        assert_eq!(view.main_view, MainView::Actions);
        assert_eq!(actions.repository(), Some(&other));
        assert!(actions.workflows().is_empty());
        assert!(actions.workflow_runs().is_empty());
        assert!(actions.runs_load.is_loaded());
    });
}

#[gpui::test]
async fn shortcuts_open_and_close_actions_without_reaching_the_hidden_pull_request(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflows(Ok(Vec::new()));
    api.push_repository_workflow_runs(Ok(Vec::new()));
    let (view, cx) = open_inbox(cx, api);

    cx.simulate_keystrokes("cmd-5");
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.is_main_view_open(MainView::Actions)));
    view.read_with(cx, |view, cx| {
        assert_eq!(view.detail.read(cx).active_tab(), PanelTab::Overview);
    });

    for shortcut in ["enter", "m", "a"] {
        cx.simulate_keystrokes(shortcut);
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, _| view.is_main_view_open(MainView::Actions)));
        assert!(
            !cx.update(|window, cx| {
                use crate::gpui_component::WindowExt;
                window.has_active_dialog(cx)
            }),
            "{shortcut} should not act on the hidden pull request"
        );
    }

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.is_main_view_open(MainView::PullRequests)));
    assert!(cx.debug_bounds("pull-request-inbox").is_some());
}

#[gpui::test]
async fn sidebar_switches_between_pull_requests_and_actions(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflows(Ok(Vec::new()));
    api.push_repository_workflow_runs(Ok(Vec::new()));
    let (view, cx) = open_inbox(cx, api);

    for (selector, shows_actions) in [
        ("main-view-Actions", true),
        ("main-view-Pull requests", false),
    ] {
        let item = cx
            .debug_bounds(selector)
            .expect("the sidebar should list the main views");
        cx.simulate_click(item.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |view, _| view.is_main_view_open(MainView::Actions)),
            shows_actions
        );
    }
}
