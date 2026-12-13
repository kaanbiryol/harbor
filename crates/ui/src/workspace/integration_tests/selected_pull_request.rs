use std::sync::Arc;

use gpui::TestAppContext;
use harbor_domain::{
    CheckConclusion, CheckStatus, ChecksSummary, MergeState, PullRequestPerson, ReviewDecision,
    ReviewThreadState, checks::CheckRunFilter,
};
use harbor_logs::parse_workflow_log;

use crate::{
    actions::PanelTab,
    test_fixtures::{check_run, patched_diff_file, pull_request, review_thread, workflow_run},
    workspace::{SelectionChange, test_support::FakeGitHubApi},
};

use super::init_workspace_with_inbox;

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
        assert_eq!(view.pull_request_inbox.rows()[0].title, "Updated title");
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
        assert_eq!(view.pull_request_inbox.rows()[1].title, "Selected detail");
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
        let selected = &view.pull_request_inbox.rows()[0];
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
            view.pull_request_inbox.rows()[0].body.as_deref(),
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

#[gpui::test]
async fn arrow_keys_move_between_files_in_the_diff_tab(cx: &mut TestAppContext) {
    use gpui::{AppContext as _, test::TestWindowExt};

    use crate::{
        diff::parse_files,
        workspace::{AppView, test_support::open_workspace_window},
    };

    let api = Arc::new(FakeGitHubApi::default());
    let selected = pull_request();
    let mut next = pull_request();
    next.number = selected.number + 1;
    let files = ["src/a.rs", "src/b.rs"].map(|path| {
        let mut file = patched_diff_file();
        file.path = path.to_string();
        file
    });
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::bind_keys(cx);
        let view = cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx));
        view.update(cx, |view, cx| {
            view.set_inbox_rows(vec![selected.clone(), next], cx);
            view.pull_request_inbox.set_visible(false);
            view.update_detail(cx, |detail, cx| {
                let files = files.to_vec();
                let diffs = parse_files(&files);
                detail
                    .selected_mut_for_test()
                    .detail
                    .replace_diff_files(files, diffs);
                detail.set_active_tab_for_test(PanelTab::Diff);
                detail.sync_diff_list_items(cx);
            });
        });
        view
    });
    cx.refresh().expect("render diff tab");

    cx.update(|window, cx| window.press("down", cx));
    view.update(cx, |view, cx| {
        assert_eq!(
            view.update_detail(cx, |detail, _| detail.active_file_index()),
            1
        );
        assert_eq!(view.selected_pull_request_number(), Some(selected.number));
    });

    cx.update(|window, cx| window.press("up", cx));
    view.update(cx, |view, cx| {
        assert_eq!(
            view.update_detail(cx, |detail, _| detail.active_file_index()),
            0
        );
    });
}
