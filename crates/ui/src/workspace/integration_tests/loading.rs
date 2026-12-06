use std::sync::Arc;

use gpui::TestAppContext;
use harbor_domain::{PullRequestEnrichment, RepoId, ReviewThreadState, Workflow, WorkflowState};
use harbor_github::{ConditionalFetch, WorkflowRunPage};

use crate::{
    actions::PanelTab,
    test_fixtures::{patched_diff_file, pull_request, review_thread, test_time, workflow_run},
    workspace::test_support::FakeGitHubApi,
};

use super::{enqueue_successful_detail_load, init_workspace_service_test};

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
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.pull_request_inbox.pull_requests = vec![pull_request];
        view.selection_state.reset_pull_request_index();
        view.load_selected_pull_request(cx);
    });
    cx.run_until_parked();

    super::assert_calls_unordered(
        api.calls(),
        vec![
            "get_pull_request",
            "list_pull_request_files",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
        ],
    );
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.review_state.review_threads(), &[thread]);
    });

    view_entity.update(cx, |view, cx| {
        view.select_panel_tab(PanelTab::Checks, cx);
    });
    cx.run_until_parked();

    super::assert_calls_unordered(
        api.calls(),
        vec![
            "get_pull_request",
            "list_pull_request_files",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
            "list_check_runs",
        ],
    );

    view_entity.update(cx, |view, cx| {
        view.select_panel_tab(PanelTab::Diff, cx);
        view.select_panel_tab(PanelTab::Checks, cx);
    });
    cx.run_until_parked();

    super::assert_calls_unordered(
        api.calls(),
        vec![
            "get_pull_request",
            "list_pull_request_files",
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
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.pull_request_inbox.pull_requests = vec![pull_request];
        view.selection_state.reset_pull_request_index();
        view.load_selected_pull_request(cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.review_state.review_threads(),
            std::slice::from_ref(&first)
        );
        assert!(view.review_state.reviews_loading());
    });

    remaining_threads
        .send(Ok(vec![first.clone(), second.clone()]))
        .expect("review threads receiver should be waiting");
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.review_state.review_threads(), &[first, second]);
        assert!(!view.review_state.reviews_loading());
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
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.pull_request_inbox.pull_requests = vec![pull_request];
        view.active_tab = PanelTab::Overview;
        view.load_selected_pull_request(cx);
    });
    cx.run_until_parked();

    super::assert_calls_unordered(
        api.calls(),
        vec![
            "get_pull_request",
            "list_pull_request_files",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
        ],
    );
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.review_state.review_threads(), &[thread]);
    });
}

#[gpui::test]
async fn typed_repository_lookup_loads_pull_requests_after_validation(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let repository = RepoId::new("acme", "app");
    let pull_request = pull_request();
    api.push_repository_lookup(Ok(repository.clone()));
    api.push_light_pull_requests(Ok(ConditionalFetch::Modified {
        value: vec![pull_request.clone()],
        validator: None,
    }));
    api.push_pull_request_enrichments(Ok(vec![PullRequestEnrichment {
        node_id: pull_request.node_id.clone(),
        review_decision: pull_request.review_decision,
        merge_state: pull_request.merge_state,
        checks_summary: pull_request.checks_summary,
        merge_capabilities: pull_request.merge_capabilities,
    }]));
    enqueue_successful_detail_load(&api, &pull_request);
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.open_typed_repository_from_switcher(repository.clone(), cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.current_repository(), Some(&repository));
        assert_eq!(view.pull_request_inbox.pull_requests.len(), 1);
        assert!(!view.repository_state.is_loading());
    });
    super::assert_calls_unordered(
        api.calls(),
        vec![
            "get_repository",
            "list_repository_pull_requests_light",
            "enrich_pull_requests_by_node_ids",
            "get_pull_request",
            "list_pull_request_files",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
        ],
    );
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
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state.select_repository(repository.clone());
        view.select_panel_tab(PanelTab::Actions, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.calls(),
        vec!["list_workflows", "list_repository_workflow_runs"]
    );
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.repository_actions_state.workflows(), &[workflow]);
        assert_eq!(view.repository_actions_state.workflow_runs(), &[run]);
    });

    api.push_workflow_runs_for_workflow(Ok(Vec::new()));
    view_entity.update(cx, |view, cx| {
        view.select_repository_actions_workflow(Some(9), cx);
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
    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.repository_actions_state.selected_workflow_id(),
            Some(9)
        );
        assert!(view.repository_actions_state.workflow_runs().is_empty());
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
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state.select_repository(repository);
        view.select_panel_tab(PanelTab::Actions, cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |view, cx| {
        view.load_more_repository_workflow_runs(cx);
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
    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.repository_actions_state.workflow_runs(),
            &[first_run, second_run]
        );
        assert_eq!(
            view.repository_actions_state.workflow_run_total_count(),
            Some(2)
        );
        assert_eq!(view.repository_actions_state.next_workflow_run_page(), None);
        assert_eq!(view.repository_actions_state.more_runs_load.error(), None);
    });
}
