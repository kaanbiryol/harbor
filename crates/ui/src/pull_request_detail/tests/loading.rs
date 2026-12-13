use std::sync::Arc;

use gpui::TestAppContext;
use harbor_domain::{CheckStatus, RepoId, ReviewThreadState, Workflow, WorkflowState};
use harbor_github::{GitHubError, WorkflowRunPage};
use harbor_sync::SyncTarget;

use crate::{
    actions::PanelTab,
    pull_request_detail::DetailContext,
    test_fixtures::{
        check_run, patched_diff_file, pull_request, review_thread, test_time, workflow_run,
    },
    test_support::{
        DetailReports, FakeGitHubApi, assert_calls_unordered, github_error, open_detail_view,
    },
};

#[gpui::test]
async fn failed_checks_refresh_keeps_the_checks_already_shown(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let check = check_run(CheckStatus::Completed, None);
    api.push_check_runs(Ok(vec![check.clone()]));
    api.push_check_runs(Err(github_error("checks failed")));
    let (view_entity, cx) = open_detail_view(cx, api);
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.select_panel_tab(PanelTab::Checks, cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |detail, cx| {
        detail.run_scheduled_panel_sync(SyncTarget::SelectedPullRequestChecks, cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.detail.check_runs(), [check]);
        assert!(detail.selected.detail.checks_load.error().is_some());
    });
}

#[gpui::test]
async fn scheduled_sync_keeps_a_finished_run_s_logs(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut other_run = workflow_run();
    other_run.id = 43;
    for _ in 0..2 {
        api.push_workflow_runs(Ok(vec![workflow_run(), other_run.clone()]));
    }
    api.push_workflow_jobs(Ok(Vec::new()));
    api.push_workflow_logs(Ok("log line".to_string()));
    api.push_workflow_jobs(Ok(Vec::new()));
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |detail, cx| {
        detail.run_scheduled_panel_sync(SyncTarget::SelectedPullRequestWorkflows, cx);
    });
    cx.run_until_parked();

    let calls = api.calls();
    let count = |name: &str| calls.iter().filter(|call| *call == name).count();
    assert_eq!(count("list_workflow_runs_for_head"), 2);
    assert_eq!(count("workflow_run_log"), 1);
    assert_eq!(count("list_workflow_jobs_for_run"), 2);
}

#[gpui::test]
async fn logs_of_a_rerun_run_load_again(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_runs(Ok(vec![workflow_run()]));
    api.push_workflow_jobs(Ok(Vec::new()));
    api.push_workflow_logs(Ok("first attempt".to_string()));
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    let mut rerun = workflow_run();
    rerun.run_attempt = Some(2);
    api.push_rerun_failed_jobs(Ok(()));
    api.push_check_runs(Ok(Vec::new()));
    api.push_workflow_runs(Ok(vec![rerun]));
    api.push_workflow_jobs(Ok(Vec::new()));
    api.push_workflow_logs(Ok("second attempt".to_string()));
    view_entity.update(cx, |detail, cx| {
        detail.run_workflow_action(
            crate::pull_request_detail::WorkflowAction::RerunFailedJobs,
            cx,
        );
    });
    cx.run_until_parked();
    view_entity.update(cx, |detail, cx| detail.select_panel_tab(PanelTab::Logs, cx));
    cx.run_until_parked();

    let calls = api.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|call| *call == "workflow_run_log")
            .count(),
        2
    );
}

#[gpui::test]
async fn rerun_after_a_failed_log_load_loads_the_new_attempt(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_runs(Ok(vec![workflow_run()]));
    api.push_workflow_jobs(Ok(Vec::new()));
    api.push_workflow_logs(Err(GitHubError::Transport("offline".into())));
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    let mut rerun = workflow_run();
    rerun.run_attempt = Some(2);
    api.push_rerun_failed_jobs(Ok(()));
    api.push_check_runs(Ok(Vec::new()));
    api.push_workflow_runs(Ok(vec![rerun]));
    api.push_workflow_jobs(Ok(Vec::new()));
    api.push_workflow_logs(Ok("second attempt".to_string()));
    view_entity.update(cx, |detail, cx| {
        detail.run_workflow_action(
            crate::pull_request_detail::WorkflowAction::RerunFailedJobs,
            cx,
        );
    });
    cx.run_until_parked();
    view_entity.update(cx, |detail, cx| detail.select_panel_tab(PanelTab::Logs, cx));
    cx.run_until_parked();

    assert_eq!(
        api.calls()
            .iter()
            .filter(|call| *call == "workflow_run_log")
            .count(),
        2
    );
}

#[gpui::test]
async fn reopened_logs_of_a_finished_run_are_not_downloaded_again(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_runs(Ok(vec![workflow_run()]));
    for _ in 0..4 {
        api.push_workflow_jobs(Ok(Vec::new()));
    }
    api.push_workflow_logs(Ok("output".to_string()));
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    api.push_workflow_runs(Ok(vec![workflow_run()]));
    api.push_workflow_logs(Ok("output".to_string()));
    view_entity.update(cx, |detail, cx| {
        detail.workflow_log_panel.close();
        detail.run_scheduled_panel_sync(SyncTarget::SelectedPullRequestWorkflows, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.calls()
            .iter()
            .filter(|call| *call == "workflow_run_log")
            .count(),
        1
    );
}

#[gpui::test]
async fn reopened_logs_loaded_without_their_jobs_load_again(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_runs(Ok(vec![workflow_run()]));
    api.push_workflow_jobs(Err(GitHubError::Transport("offline".into())));
    api.push_workflow_logs(Ok("output".to_string()));
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    api.push_workflow_runs(Ok(vec![workflow_run()]));
    for _ in 0..4 {
        api.push_workflow_jobs(Ok(Vec::new()));
    }
    api.push_workflow_logs(Ok("output".to_string()));
    view_entity.update(cx, |detail, cx| {
        detail.workflow_log_panel.close();
        detail.run_scheduled_panel_sync(SyncTarget::SelectedPullRequestWorkflows, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.calls()
            .iter()
            .filter(|call| *call == "workflow_run_log")
            .count(),
        2
    );
}

#[gpui::test]
async fn cached_logs_of_an_earlier_attempt_load_again(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut rerun = workflow_run();
    rerun.run_attempt = Some(2);
    api.push_workflow_jobs(Ok(Vec::new()));
    api.push_workflow_logs(Ok("second attempt".to_string()));
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.selected.detail.replace_workflow_runs(vec![rerun]);
        detail.selected.detail.workflows_load.succeed();
        let mut first_attempt = harbor_logs::parse_workflow_log(42, "first attempt");
        first_attempt.run_attempt = Some(1);
        detail.selected.detail.log_chunk = Some(Arc::new(first_attempt));
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    assert!(api.calls().contains(&"workflow_run_log".to_string()));
}

#[gpui::test]
async fn rerun_of_the_selected_run_keeps_it_selected(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let first = workflow_run();
    let mut second = workflow_run();
    second.id = 43;
    api.push_workflow_runs(Ok(vec![first.clone(), second.clone()]));
    for _ in 0..8 {
        api.push_workflow_jobs(Ok(Vec::new()));
    }
    for _ in 0..3 {
        api.push_workflow_logs(Ok("log line".to_string()));
    }
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();
    view_entity.update(cx, |detail, cx| {
        let logs = detail
            .ensure_workflow_log_view(cx)
            .expect("the logs view is open");
        logs.update(cx, |logs, cx| {
            logs.select_workflow_log_section(43, None, cx)
        });
    });
    cx.run_until_parked();

    let mut rerun = second;
    rerun.run_attempt = Some(2);
    api.push_workflow_runs(Ok(vec![first, rerun]));
    view_entity.update(cx, |detail, cx| {
        detail.run_scheduled_panel_sync(SyncTarget::SelectedPullRequestWorkflows, cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |detail, cx| {
        let logs = detail
            .ensure_workflow_log_view(cx)
            .expect("the logs view is open");
        logs.read_with(cx, |logs, _| {
            assert_eq!(logs.state.selected_run, Some(43));
            assert_eq!(
                logs.state
                    .chunk()
                    .map(|chunk| (chunk.run_id, chunk.run_attempt)),
                Some((43, Some(2)))
            );
        });
    });
}

#[gpui::test]
async fn log_load_in_flight_shows_in_the_status_bar(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_jobs(Ok(Vec::new()));
    let _logs = api.pending_workflow_logs();
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view_entity, cx);
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.selected.detail.workflows_load.succeed();
        detail.selected.detail.apply_details_success();
        detail.selected.detail.files_load.succeed();
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    assert!(
        reports.status().starts_with("Loading logs for"),
        "status was {:?}",
        reports.status()
    );
}

#[gpui::test]
async fn rerun_during_a_log_load_loads_the_new_attempt(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    for _ in 0..4 {
        api.push_workflow_jobs(Ok(Vec::new()));
    }
    let first_attempt_logs = api.pending_workflow_logs();
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.selected.detail.workflows_load.succeed();
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    let mut rerun = workflow_run();
    rerun.run_attempt = Some(2);
    api.push_workflow_runs(Ok(vec![rerun]));
    api.push_workflow_logs(Ok("second attempt".to_string()));
    view_entity.update(cx, |detail, cx| {
        detail.run_scheduled_panel_sync(SyncTarget::SelectedPullRequestWorkflows, cx);
    });
    cx.run_until_parked();

    assert!(
        first_attempt_logs
            .send(Ok("first attempt".to_string()))
            .is_err()
    );
    cx.run_until_parked();
    view_entity.update(cx, |detail, cx| {
        let logs = detail
            .ensure_workflow_log_view(cx)
            .expect("the logs view is open");
        logs.read_with(cx, |logs, _| {
            assert_eq!(
                logs.state
                    .chunk()
                    .map(|chunk| (chunk.run_id, chunk.run_attempt)),
                Some((42, Some(2)))
            );
        });
    });
}

#[gpui::test]
async fn check_with_an_unavailable_run_drops_the_shown_run_s_jobs(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_jobs(Ok(vec![harbor_domain::WorkflowJob {
        id: 1,
        name: "Test".into(),
        status: CheckStatus::Completed,
        conclusion: Some(harbor_domain::CheckConclusion::Failure),
        steps: Vec::new(),
    }]));
    for _ in 0..3 {
        api.push_workflow_jobs(Ok(Vec::new()));
    }
    api.push_workflow_logs(Ok("output".to_string()));
    let (view_entity, cx) = open_detail_view(cx, api.clone());
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.selected.detail.workflows_load.succeed();
        detail.select_panel_tab(PanelTab::Logs, cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |detail, cx| {
        detail.active_tab = PanelTab::Checks;
        detail.open_check_logs(999, "Missing".into(), cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |detail, cx| {
        let logs = detail
            .ensure_workflow_log_view(cx)
            .expect("the logs view is open");
        logs.read_with(cx, |logs, _| {
            assert!(logs.state.error().is_some());
            assert!(logs.state.jobs.is_empty());
        });
    });
}

#[gpui::test]
async fn loads_diff_review_threads_and_defers_other_panel_fetches(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let thread = review_thread(ReviewThreadState::Unresolved);
    api.push_pull_request_detail(Ok(pull_request.clone()));
    api.push_files(Ok(vec![patched_diff_file()]));
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread.clone()]));
    api.push_check_runs(Ok(Vec::new()));
    let (view_entity, cx) = open_detail_view(cx, api.clone());

    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request));
        detail.load_selected_pull_request(cx);
    });
    cx.run_until_parked();

    assert_calls_unordered(
        api.calls(),
        vec![
            "get_pull_request",
            "list_pull_request_files",
            "list_pull_request_file_viewed_states",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
        ],
    );
    view_entity.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.review_threads(), &[thread]);
    });

    view_entity.update(cx, |detail, cx| {
        detail.select_panel_tab(PanelTab::Checks, cx);
    });
    cx.run_until_parked();

    assert_calls_unordered(
        api.calls(),
        vec![
            "get_pull_request",
            "list_pull_request_files",
            "list_pull_request_file_viewed_states",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
            "list_check_runs",
        ],
    );

    view_entity.update(cx, |detail, cx| {
        detail.select_panel_tab(PanelTab::Diff, cx);
        detail.select_panel_tab(PanelTab::Checks, cx);
    });
    cx.run_until_parked();

    assert_calls_unordered(
        api.calls(),
        vec![
            "get_pull_request",
            "list_pull_request_files",
            "list_pull_request_file_viewed_states",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
            "list_check_runs",
        ],
    );
}

#[gpui::test]
async fn shows_review_threads_from_earlier_pages_while_later_pages_load(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let first = review_thread(ReviewThreadState::Unresolved);
    let mut second = review_thread(ReviewThreadState::Unresolved);
    second.id = "thread-2".to_string();
    api.push_pull_request_detail(Ok(pull_request.clone()));
    api.push_files(Ok(vec![patched_diff_file()]));
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_thread_page(vec![first.clone()]);
    let remaining_threads = api.pending_review_threads();
    let (view_entity, cx) = open_detail_view(cx, api.clone());

    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request));
        detail.load_selected_pull_request(cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |detail, _| {
        assert_eq!(
            detail.selected.reviews.review_threads(),
            std::slice::from_ref(&first)
        );
        assert!(detail.selected.reviews.reviews_loading());
    });

    remaining_threads
        .send(Ok(vec![first.clone(), second.clone()]))
        .expect("review threads receiver should be waiting");
    cx.run_until_parked();

    view_entity.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.review_threads(), &[first, second]);
        assert!(!detail.selected.reviews.reviews_loading());
    });
}

#[gpui::test]
async fn overview_loads_review_activity_for_its_timeline(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let thread = review_thread(ReviewThreadState::Unresolved);
    api.push_pull_request_detail(Ok(pull_request.clone()));
    api.push_files(Ok(vec![patched_diff_file()]));
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread.clone()]));
    let (view_entity, cx) = open_detail_view(cx, api.clone());

    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request));
        detail.active_tab = PanelTab::Overview;

        detail.load_selected_pull_request(cx);
    });
    cx.run_until_parked();

    assert_calls_unordered(
        api.calls(),
        vec![
            "get_pull_request",
            "list_pull_request_files",
            "list_pull_request_file_viewed_states",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
        ],
    );
    view_entity.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.review_threads(), &[thread]);
    });
}

#[gpui::test]
async fn actions_tab_loads_repository_workflows_and_runs(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let repository = RepoId::new("acme", "app");
    let workflow = Workflow {
        id: 9,
        name: "CI".to_string(),
        path: ".github/workflows/ci.yml".to_string(),
        state: WorkflowState::Active,
        html_url: "https://github.com/acme/app/blob/main/.github/workflows/ci.yml".to_string(),
        badge_url: None,
        created_at: test_time(),
        updated_at: test_time(),
    };
    let run = workflow_run();
    api.push_workflows(Ok(vec![workflow.clone()]));
    api.push_repository_workflow_runs(Ok(vec![run.clone()]));
    let (view_entity, cx) = open_detail_view(cx, api.clone());

    view_entity.update(cx, |detail, cx| {
        detail.set_context(
            DetailContext {
                configured_repo: Some(repository.clone()),
                ..Default::default()
            },
            cx,
        );
        detail.select_panel_tab(PanelTab::Actions, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.calls(),
        vec!["list_workflows", "list_repository_workflow_runs"]
    );
    view_entity.read_with(cx, |detail, _| {
        assert_eq!(detail.repository_actions_state.workflows(), &[workflow]);
        assert_eq!(detail.repository_actions_state.workflow_runs(), &[run]);
    });

    api.push_workflow_runs_for_workflow(Ok(Vec::new()));
    view_entity.update(cx, |detail, cx| {
        detail.select_repository_actions_workflow(Some(9), cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.calls(),
        vec![
            "list_workflows",
            "list_repository_workflow_runs",
            "list_workflow_runs_for_workflow"
        ]
    );
    view_entity.read_with(cx, |detail, _| {
        assert_eq!(
            detail.repository_actions_state.selected_workflow_id(),
            Some(9)
        );
        assert!(detail.repository_actions_state.workflow_runs().is_empty());
    });
}

#[gpui::test]
async fn loads_more_repository_workflow_runs(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let repository = RepoId::new("acme", "app");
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
    let (view_entity, cx) = open_detail_view(cx, api.clone());

    view_entity.update(cx, |detail, cx| {
        detail.set_context(
            DetailContext {
                configured_repo: Some(repository),
                ..Default::default()
            },
            cx,
        );
        detail.select_panel_tab(PanelTab::Actions, cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |detail, cx| {
        detail.load_more_repository_workflow_runs(cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.calls(),
        vec![
            "list_workflows",
            "list_repository_workflow_runs",
            "list_repository_workflow_runs"
        ]
    );
    view_entity.read_with(cx, |detail, _| {
        assert_eq!(
            detail.repository_actions_state.workflow_runs(),
            &[first_run, second_run]
        );
        assert_eq!(
            detail.repository_actions_state.workflow_run_total_count(),
            Some(2)
        );
        assert_eq!(
            detail.repository_actions_state.next_workflow_run_page(),
            None
        );
        assert_eq!(detail.repository_actions_state.more_runs_load.error(), None);
    });
}
