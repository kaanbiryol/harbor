use std::sync::Arc;

use gpui::TestAppContext;
use harbor_domain::{
    CheckConclusion, CheckStatus, ChecksSummary, MergeState, PullRequestPerson, ReviewDecision,
    ReviewThreadState, checks::CheckRunFilter,
};
use harbor_logs::parse_workflow_log;

use crate::{
    actions::PanelTab,
    diff::parse_files,
    test_fixtures::{check_run, patched_diff_file, pull_request, review_thread, workflow_run},
    workspace::{SelectionChange, test_support::FakeGitHubApi},
};

use super::{init_workspace_service_test, init_workspace_with_inbox};

#[gpui::test]
async fn selected_metadata_refresh_does_not_refetch_files(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut updated_pull_request = pull_request();
    updated_pull_request.title = "Updated title".to_string();
    api.push_pull_request_detail(Ok(updated_pull_request.clone()));
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_pull_request_metadata_only(cx);
        });
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["get_pull_request"]);
    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.pull_request_inbox.pull_requests[0].title,
            "Updated title"
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .files()
                .is_empty()
        );
    });
}

#[gpui::test]
async fn full_refresh_finishes_commits_required_by_overview(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Overview);
        });
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_pull_request(cx);
        });
    });
    cx.run_until_parked();

    assert!(
        api.calls()
            .contains(&"list_pull_request_commits".to_string())
    );
    view_entity.read_with(cx, |view, cx| {
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .commits_load
                .is_finished()
        );
    });
}

#[gpui::test]
async fn commit_diff_files_receive_syntax_highlights(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut file = patched_diff_file();
    file.patch = Some(
        "@@ -1,3 +1,3 @@\n fn main() {\n-let old_value = true;\n+let new_value = false;\n }\n"
            .to_string(),
    );
    api.push_files(Ok(vec![file]));
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.select_commit("commit-sha".to_string(), cx);
        });
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_commit_files"]);
    view_entity.read_with(cx, |view, cx| {
        let diff = view.detail.read(cx).selected_for_test().detail.diffs()[0]
            .as_ref()
            .expect("commit patch should be parsed");
        assert!(
            diff.hunks
                .iter()
                .flat_map(|hunk| &hunk.lines)
                .any(|line| !line.syntax_highlights.is_empty())
        );
    });
}

#[gpui::test]
async fn commit_diff_syntax_highlighting_completes_for_all_files(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let files = (0..8)
        .map(|index| {
            let mut file = patched_diff_file();
            file.path = format!("src/file_{index}.rs");
            file.patch = Some(format!(
                "@@ -1,3 +1,3 @@\n fn main() {{\n-let old_value_{index} = true;\n+let new_value_{index} = false;\n }}\n"
            ));
            file
        })
        .collect();
    api.push_files(Ok(files));
    let (view_entity, cx) = init_workspace_with_inbox(cx, api, vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.select_commit("commit-sha".to_string(), cx);
        });
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, cx| {
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .diffs()
                .iter()
                .all(|diff| {
                    diff.as_ref().is_some_and(|diff| {
                        diff.hunks
                            .iter()
                            .flat_map(|hunk| &hunk.lines)
                            .any(|line| !line.syntax_highlights.is_empty())
                    })
                })
        );
    });
}

#[gpui::test]
async fn ignores_stale_pull_request_detail_results_after_selection_changes(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let first_pull_request = pull_request();
    let mut stale_detail = first_pull_request.clone();
    stale_detail.title = "Stale detail".to_string();
    let mut second_pull_request = pull_request();
    second_pull_request.number = 8;
    second_pull_request.title = "Selected detail".to_string();
    second_pull_request.head_sha = "def456".to_string();
    api.push_pull_request_detail(Ok(stale_detail));
    let (view_entity, cx) = init_workspace_with_inbox(
        cx,
        api,
        vec![first_pull_request, second_pull_request.clone()],
    );

    view_entity.update(cx, |view, cx| {
        let generation_before = view
            .detail
            .read(cx)
            .review_state_for_test()
            .review_data_generation();
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_pull_request(cx);
        });
        assert!(
            view.detail
                .read(cx)
                .review_state_for_test()
                .review_data_generation()
                > generation_before
        );
        view.select_pull_request_row(1, cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, cx| {
        assert_eq!(view.selected_pull_request_index(), Some(1));
        assert_eq!(
            view.pull_request_inbox.pull_requests[1].title,
            "Selected detail"
        );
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
                .reviews
                .review_threads()
                .is_empty()
        );
    });
}

#[gpui::test]
async fn selected_metadata_replace_preserves_cached_row_signals(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut row_pull_request = pull_request();
    row_pull_request.review_decision = Some(ReviewDecision::Approved);
    row_pull_request.merge_state = Some(MergeState::Clean);
    row_pull_request.checks_summary = ChecksSummary {
        total: 3,
        passed: 3,
        failed: 0,
        pending: 0,
        skipped: 0,
    };
    row_pull_request.unresolved_threads = 2;
    let mut metadata = row_pull_request.clone();
    metadata.title = "REST detail".to_string();
    metadata.review_decision = None;
    metadata.merge_state = Some(MergeState::Unknown);
    metadata.checks_summary = ChecksSummary::default();
    metadata.unresolved_threads = 0;
    metadata.created_at = None;
    let (view_entity, cx) = init_workspace_with_inbox(cx, api, vec![row_pull_request.clone()]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.replace_selected_pull_request_preserving_row_fields(metadata, cx);
        });
    });

    view_entity.read_with(cx, |view, _| {
        let selected = &view.pull_request_inbox.pull_requests[0];
        assert_eq!(selected.title, "REST detail");
        assert_eq!(selected.review_decision, Some(ReviewDecision::Approved));
        assert_eq!(selected.merge_state, Some(MergeState::Clean));
        assert_eq!(selected.checks_summary, row_pull_request.checks_summary);
        assert_eq!(selected.unresolved_threads, 2);
        assert_eq!(selected.created_at, row_pull_request.created_at);
    });
}

#[gpui::test]
async fn selecting_uncached_pull_request_clears_previous_detail_state(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let first_pull_request = pull_request();
    let mut second_pull_request = pull_request();
    second_pull_request.number = 8;
    second_pull_request.head_sha = "def456".to_string();
    let (view_entity, cx) =
        init_workspace_with_inbox(cx, api, vec![first_pull_request, second_pull_request]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(vec![patched_diff_file()], vec![None]);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_check_runs(vec![check_run(
                    CheckStatus::Completed,
                    Some(CheckConclusion::Success),
                )]);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .reviews
                .replace_loaded_review_threads(vec![review_thread(ReviewThreadState::Unresolved)]);
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.log_chunk =
                Some(Arc::new(parse_workflow_log(42, "build")));
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .collapsed_file_tree_folders
                .insert("src".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .checks
                .expanded_groups
                .insert("build".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .expanded_diff_file_paths
                .insert("src/lib.rs".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .collapsed_diff_file_paths
                .insert("src/other.rs".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .reviewed_file_paths
                .insert("src/lib.rs".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .excluded_file_type_filters
                .insert("rs".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .show_files_owned_by_current_user = true;
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .owned_file_paths
                .insert("src/lib.rs".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Checks);
        });

        view.select_pull_request(1, cx);

        assert_eq!(view.selected_pull_request_index(), Some(1));
        assert_eq!(view.detail.read(cx).active_tab(), PanelTab::Overview);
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
                .check_runs()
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
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .reviews
                .review_threads()
                .is_empty()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .log_chunk
                .is_none()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .collapsed_file_tree_folders
                .is_empty()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .checks
                .expanded_groups
                .is_empty()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .expanded_diff_file_paths
                .is_empty()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .collapsed_diff_file_paths
                .is_empty()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .reviewed_file_paths
                .is_empty()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .excluded_file_type_filters
                .is_empty()
        );
        assert!(
            !view
                .detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .show_files_owned_by_current_user
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .owned_file_paths
                .is_empty()
        );
        assert!(view.detail.read(cx).diff_list_items_for_test().is_empty());
    });
}

#[gpui::test]
async fn selecting_cached_pull_request_restores_detail_without_refetch(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let first_pull_request = pull_request();
    let mut second_pull_request = pull_request();
    second_pull_request.number = 8;
    second_pull_request.head_sha = "def456".to_string();
    let (view_entity, cx) = init_workspace_with_inbox(
        cx,
        api.clone(),
        vec![first_pull_request, second_pull_request],
    );

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(vec![patched_diff_file()], vec![None]);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_check_runs(vec![check_run(
                    CheckStatus::Completed,
                    Some(CheckConclusion::Success),
                )]);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .reviews
                .replace_loaded_review_threads(vec![review_thread(ReviewThreadState::Unresolved)]);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .apply_details_success();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.files_load.succeed();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.checks_load.succeed();
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .workflows_load
                .succeed();
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .reviews
                .apply_reviews_success();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().set_diff_position(0, 3);
        });
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Checks);
        });
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        view.select_pull_request_row(1, cx);
        view.clear_selected_pull_request_detail_state(cx);
        view.select_pull_request(0, cx);

        assert_eq!(view.selected_pull_request_index(), Some(0));
        assert_eq!(view.detail.read(cx).active_tab(), PanelTab::Checks);
        assert_eq!(
            view.update_detail(cx, |detail, _| detail.active_hunk_index()),
            3
        );
        assert_eq!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .files()
                .len(),
            1
        );
        assert_eq!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .check_runs()
                .len(),
            1
        );
        assert_eq!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .workflow_runs()
                .len(),
            1
        );
        assert_eq!(
            view.detail
                .read(cx)
                .selected_for_test()
                .reviews
                .review_threads()
                .len(),
            1
        );
    });
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.status, "Showing cached PR #7 details");
    });
    cx.run_until_parked();

    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn restoring_cached_pull_request_does_not_keep_previous_selection_ui(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let first_pull_request = pull_request();
    let mut second_pull_request = pull_request();
    second_pull_request.number = 8;
    second_pull_request.head_sha = "def456".to_string();
    let (view_entity, cx) =
        init_workspace_with_inbox(cx, api, vec![first_pull_request, second_pull_request]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .apply_details_success();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.files_load.succeed();
        });
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        view.select_pull_request_row(1, cx);
        view.clear_selected_pull_request_detail_state(cx);
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().checks.filter = CheckRunFilter::Failed;
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().active_commit_sha = Some("def456".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail.open_description_edit_for_test();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().merge_bypass_enabled = true;
        });

        view.select_pull_request(0, cx);
    });
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.status, "Showing cached PR #7 details");
    });
    view_entity.update(cx, |view, cx| {
        assert_eq!(
            view.detail.read(cx).selected_for_test().checks.filter,
            CheckRunFilter::All
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .active_commit_sha
                .is_none()
        );
        assert!(!view.detail.read(cx).description_editing());
        assert!(
            !view
                .detail
                .read(cx)
                .selected_for_test()
                .merge_bypass_enabled
        );
    });
}

#[gpui::test]
async fn skipped_jobs_do_not_request_logs(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_jobs(Ok(vec![harbor_domain::WorkflowJob {
        id: 1,
        name: "Skipped".into(),
        status: CheckStatus::Completed,
        conclusion: Some(CheckConclusion::Skipped),
        steps: vec![],
    }]));
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);
    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
        });
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_workflow_logs(cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(api.calls(), vec!["list_workflow_jobs_for_run"]);
    view_entity.read_with(cx, |view, cx| {
        assert!(
            !view
                .detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .as_ref()
                .unwrap()
                .read(cx)
                .state
                .is_loading()
        );
        assert!(
            view.detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .as_ref()
                .unwrap()
                .read(cx)
                .state
                .error()
                .is_none()
        );
        assert!(
            view.detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .as_ref()
                .unwrap()
                .read(cx)
                .state
                .chunk()
                .unwrap()
                .lines
                .is_empty()
        );
    });
}

#[gpui::test]
async fn switching_accounts_drops_log_loading_and_rejects_its_result(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_jobs(Ok(Vec::new()));
    let old_logs = api.pending_workflow_logs();
    let (view, cx) = init_workspace_with_inbox(cx, api, vec![pull_request()]);
    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
        });
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_workflow_logs(cx);
        });
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| view.clear_authenticated_github_content(cx));
    cx.run_until_parked();
    assert!(old_logs.send(Ok("old account output".into())).is_err());
    view.read_with(cx, |view, cx| {
        assert!(
            view.detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .is_none()
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .log_chunk
                .is_none()
        );
    });
}

#[gpui::test]
async fn failed_job_opens_its_failed_step(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_jobs(Ok(vec![harbor_domain::WorkflowJob {
        id: 1,
        name: "Test".into(),
        status: CheckStatus::Completed,
        conclusion: Some(CheckConclusion::Failure),
        steps: vec![harbor_domain::WorkflowStep {
            number: 2,
            name: "Run tests".into(),
            status: CheckStatus::Completed,
            conclusion: Some(CheckConclusion::Failure),
            started_at: None,
            completed_at: None,
        }],
    }]));
    api.push_workflow_logs(Ok(
        "Test\tSetup\tok\nTest\tRun tests\t::error::failed".into()
    ));
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);
    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
        });
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_workflow_logs(cx);
        });
    });
    cx.run_until_parked();
    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .as_ref()
                .unwrap()
                .read(cx)
                .state
                .selected_section,
            Some(("Test".into(), Some("Run tests".into())))
        );
        assert_eq!(
            *view
                .detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .as_ref()
                .unwrap()
                .read(cx)
                .state
                .visible_lines,
            vec![1]
        );
    });
}

#[gpui::test]
async fn logs_load_checks_from_other_workflows_without_downloading_their_output(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = init_workspace_service_test(cx, api.clone());
    let mut title_run = workflow_run();
    title_run.name = "PR Title".into();
    let mut build_run = title_run.clone();
    build_run.id = 84;
    build_run.name = "PR".into();
    let job = |id, name: &str| harbor_domain::WorkflowJob {
        id,
        name: name.to_string(),
        status: CheckStatus::Completed,
        conclusion: Some(CheckConclusion::Success),
        steps: Vec::new(),
    };
    api.push_workflow_jobs(Ok(vec![job(1, "PR Title")]));
    api.push_workflow_logs(Ok("PR Title\tCheck PR title\ttitle passed".into()));
    view.update(cx, |view, cx| {
        view.set_inbox_rows(vec![pull_request()], cx);
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![title_run, build_run]);
        });
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_workflow_logs(cx);
        });
    });
    cx.run_until_parked();

    let other_jobs = vec![job(2, "Android"), job(3, "iOS")];
    api.push_workflow_jobs(Ok(other_jobs.clone()));
    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| detail.load_workflow_log_navigation(cx))
    });
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        let jobs = view
            .detail
            .read(cx)
            .workflow_log_panel_for_test()
            .view
            .as_ref()
            .unwrap()
            .read(cx)
            .state
            .navigation_jobs
            .get(&84)
            .unwrap()
            .as_ref()
            .unwrap();
        assert_eq!(jobs.as_ref(), &other_jobs);
        assert_eq!(
            view.detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .as_ref()
                .unwrap()
                .read(cx)
                .state
                .chunk()
                .unwrap()
                .run_id,
            42
        );
    });
    assert_eq!(
        api.calls()
            .iter()
            .filter(|call| *call == "workflow_run_log")
            .count(),
        1
    );

    api.push_workflow_jobs(Ok(other_jobs));
    api.push_workflow_logs(Ok(
        "Android\tBuild\tandroid output\niOS\tBuild\tios output".into()
    ));
    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Checks);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .workflows_load
                .succeed();
        });
        view.update_detail(cx, |detail, cx| {
            detail.open_check_logs(84, "Android".into(), cx);
        });
        assert_eq!(view.detail.read(cx).active_tab(), PanelTab::Logs);
    });
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        let state = &view
            .detail
            .read(cx)
            .workflow_log_panel_for_test()
            .view
            .as_ref()
            .unwrap()
            .read(cx)
            .state;
        assert_eq!(state.chunk().unwrap().run_id, 84);
        assert_eq!(state.selected_section, Some(("Android".into(), None)));
        assert_eq!(state.visible_lines.as_ref(), &[0]);
        assert_eq!(state.chunk().unwrap().lines[0].text, "android output");
    });
}

#[gpui::test]
async fn head_change_restarts_in_flight_content(cx: &mut TestAppContext) {
    check_head_change(cx, false);
}

#[gpui::test]
async fn head_change_discards_content_that_finished_before_metadata(cx: &mut TestAppContext) {
    check_head_change(cx, true);
}

fn check_head_change(cx: &mut TestAppContext, files_finish_first: bool) {
    let api = Arc::new(FakeGitHubApi::default());
    let metadata = api.pending_detail();
    let files = api.pending_files();
    let mut new_file = patched_diff_file();
    new_file.path = "new-head.rs".into();
    api.push_files(Ok(vec![new_file]));
    let (view, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);
    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_pull_request(cx);
        });
    });
    cx.run_until_parked();

    let files = if files_finish_first {
        files
            .send(Ok(vec![patched_diff_file()]))
            .expect("deliver old files");
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert!(
                !view
                    .detail
                    .read(cx)
                    .selected_for_test()
                    .detail
                    .files()
                    .is_empty()
            )
        });
        None
    } else {
        Some(files)
    };
    let mut updated = pull_request();
    updated.head_sha = "new-head".into();
    metadata.send(Ok(updated)).expect("deliver changed head");
    cx.run_until_parked();
    if let Some(files) = files {
        assert!(files.send(Ok(vec![patched_diff_file()])).is_err());
    }

    view.read_with(cx, |view, cx| {
        assert_eq!(view.selected_pull_request(cx).unwrap().head_sha, "new-head");
        assert_eq!(
            view.detail.read(cx).selected_for_test().detail.files()[0].path,
            "new-head.rs"
        );
        assert!(
            !view
                .detail
                .read(cx)
                .selected_for_test()
                .detail
                .is_any_loading()
        );
        assert!(
            !view
                .detail
                .read(cx)
                .selected_for_test()
                .reviews
                .reviews_loading()
        );
    });
    assert_eq!(
        api.calls()
            .iter()
            .filter(|call| *call == "list_pull_request_files")
            .count(),
        2
    );
}

#[gpui::test]
async fn selecting_cached_pull_request_clears_selection_scoped_state(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let first_pull_request = pull_request();
    let mut second_pull_request = pull_request();
    second_pull_request.number = 8;
    second_pull_request.head_sha = "def456".to_string();
    let (view_entity, cx) =
        init_workspace_with_inbox(cx, api, vec![first_pull_request, second_pull_request]);

    view_entity.update(cx, |view, cx| {
        view.select_pull_request_row(1, cx);
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(vec![patched_diff_file()], vec![None]);
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .apply_details_success();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.files_load.succeed();
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .reviews
                .apply_reviews_success();
        });
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        view.select_pull_request_row(0, cx);
        view.clear_selected_pull_request_detail_state(cx);
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().active_commit_sha = Some("commit-sha".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail.open_description_edit_for_test();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().merge_bypass_enabled = true;
        });
        view.select_pull_request(1, cx);
    });
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.status, "Showing cached PR #8 details");
    });
    view_entity.update(cx, |view, cx| {
        assert_eq!(
            view.detail.read(cx).selected_for_test().active_commit_sha,
            None
        );
        assert!(!view.detail.read(cx).description_editing());
        assert!(
            !view
                .detail
                .read(cx)
                .selected_for_test()
                .merge_bypass_enabled
        );
    });
}

#[gpui::test]
async fn leaving_a_commit_diff_only_brings_back_the_pull_request_files(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut commit_file = patched_diff_file();
    commit_file.path = "src/commit_only.rs".to_string();
    api.push_files(Ok(vec![commit_file]));
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        let files = vec![patched_diff_file()];
        view.update_detail(cx, |detail, cx| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(files.clone(), parse_files(&files));
            detail
                .selected_mut_for_test()
                .detail
                .apply_details_success();
            detail.selected_mut_for_test().detail.files_load.succeed();
            detail.cache_current_pull_request_detail_snapshot();
            detail.select_commit("commit-sha".to_string(), cx);
        });
    });
    cx.run_until_parked();

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            assert_eq!(
                detail.selected_for_test().detail.files()[0].path,
                "src/commit_only.rs"
            );
            // Loaded while the commit was shown, so the cached snapshot does not have it.
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
            detail.open_description_edit_for_test();

            detail.show_full_pull_request_diff(cx);

            assert!(detail.selected_for_test().active_commit_sha.is_none());
            assert_eq!(
                detail.selected_for_test().detail.files()[0].path,
                "src/lib.rs"
            );
            assert_eq!(detail.selected_for_test().detail.workflow_runs().len(), 1);
            assert!(detail.description_editing());
        });
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_commit_files"]);
}

#[gpui::test]
async fn refreshed_inbox_row_keeps_what_only_the_detail_loaded(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let row = pull_request();
    let mut detail = row.clone();
    detail.body = Some("Full description".to_string());
    detail.requested_reviewers = vec![PullRequestPerson {
        login: "octocat".to_string(),
        avatar_url: None,
    }];
    detail.unresolved_threads = 2;
    detail.labels = vec![harbor_domain::Label {
        name: "bug".to_string(),
        color: Some("d73a4a".to_string()),
    }];
    let mut refreshed_row = row.clone();
    refreshed_row.review_decision = Some(ReviewDecision::Approved);
    refreshed_row.labels.clear();
    let (view_entity, cx) = init_workspace_with_inbox(cx, api, vec![row]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |view_detail, _| {
            view_detail.set_pull_request(Some(detail.clone()));
        });
        view.change_selection(SelectionChange::Keep(Some(refreshed_row)), cx);

        let shown = view
            .selected_pull_request(cx)
            .expect("the pull request stays open");
        assert_eq!(shown.body, detail.body);
        assert_eq!(shown.requested_reviewers, detail.requested_reviewers);
        assert_eq!(shown.unresolved_threads, 2);
        assert_eq!(shown.labels, detail.labels);
        assert_eq!(shown.review_decision, Some(ReviewDecision::Approved));
    });
}

#[gpui::test]
async fn commit_diff_is_not_cached_as_pull_request_detail(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_files(Ok(vec![patched_diff_file()]));
    api.push_files(Ok(Vec::new()));
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.select_commit("commit-sha".to_string(), cx);
        });
    });
    cx.run_until_parked();

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            assert_eq!(detail.selected_for_test().detail.files().len(), 1);
            detail.cache_current_pull_request_detail_snapshot();
            detail.show_full_pull_request_diff(cx);
        });
    });
    cx.run_until_parked();

    // Leaving the commit reloads the pull request's files instead of keeping the commit's.
    assert!(api.calls().contains(&"list_pull_request_files".to_string()));
}

#[gpui::test]
async fn expired_workflow_logs_report_to_the_error_log(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = init_workspace_service_test(cx, api.clone());
    api.push_workflow_jobs(Ok(Vec::new()));
    api.push_workflow_logs(Err(harbor_github::GitHubError::Http {
        status: 410,
        message: "Server Error (HTTP 410)".into(),
    }));
    view.update(cx, |view, cx| {
        view.set_inbox_rows(vec![pull_request()], cx);
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_workflow_runs(vec![workflow_run()]);
        });
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_workflow_logs(cx);
        });
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert!(
            view.status
                .starts_with("Logs for this run are no longer available")
        );
        assert!(
            view.error_log
                .entries()
                .next()
                .is_some_and(|entry| entry.message.starts_with("Logs for this run"))
        );
    });
}

#[gpui::test]
async fn detail_updates_and_errors_reach_the_workspace(cx: &mut TestAppContext) {
    let (view, cx) =
        init_workspace_with_inbox(cx, Arc::new(FakeGitHubApi::default()), vec![pull_request()]);
    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.update_selected_pull_request(
                crate::pull_request_detail::PullRequestPatch::Body(Some("Updated".to_string())),
                cx,
            );
            detail.report_error("approval failed", cx);
        });
    });

    view.read_with(cx, |view, _| {
        assert_eq!(
            view.pull_request_inbox.pull_requests[0].body.as_deref(),
            Some("Updated")
        );
        assert_eq!(view.status, "approval failed");
        assert!(
            view.error_log
                .entries()
                .next()
                .is_some_and(|entry| entry.message == "approval failed")
        );
    });
}
