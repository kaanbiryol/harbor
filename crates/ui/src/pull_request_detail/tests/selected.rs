use std::{collections::HashMap, sync::Arc};

use gpui::{Entity, TestAppContext, VisualTestContext};
use harbor_domain::{CheckConclusion, CheckStatus, FileViewedState, WorkflowJob, WorkflowStep};

use crate::{
    actions::PanelTab,
    diff::parse_files,
    pull_request_detail::{PullRequestDetailCacheKey, PullRequestDetailView},
    test_fixtures::{patched_diff_file, pull_request, pull_request_numbered, workflow_run},
    test_support::{DetailReports, FakeGitHubApi, github_error, open_detail_view},
    workflow_logs::WorkflowLogView,
};

fn open_with_pull_request(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
) -> (Entity<PullRequestDetailView>, &mut VisualTestContext) {
    let (view, cx) = open_detail_view(cx, api);
    view.update(cx, |detail, _| {
        detail.set_pull_request(Some(pull_request()))
    });
    (view, cx)
}

fn log_view(detail: &PullRequestDetailView) -> &Entity<WorkflowLogView> {
    detail
        .workflow_log_panel
        .view
        .as_ref()
        .expect("the log view is open")
}

fn completed_job(id: u64, name: &str, conclusion: CheckConclusion) -> WorkflowJob {
    WorkflowJob {
        id,
        name: name.to_string(),
        status: CheckStatus::Completed,
        conclusion: Some(conclusion),
        steps: Vec::new(),
    }
}

#[gpui::test]
async fn full_refresh_finishes_commits_required_by_overview(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());

    view.update(cx, |detail, cx| {
        detail.active_tab = PanelTab::Overview;
        detail.refresh_selected_pull_request(cx);
    });
    cx.run_until_parked();

    assert!(
        api.calls()
            .contains(&"list_pull_request_commits".to_string())
    );
    view.read_with(cx, |detail, _| {
        assert!(detail.selected.detail.commits_load.is_finished());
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
    let (view, cx) = open_with_pull_request(cx, api.clone());

    view.update(cx, |detail, cx| {
        detail.select_commit("commit-sha".to_string(), cx)
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_commit_files"]);
    view.read_with(cx, |detail, _| {
        let diff = detail.selected.detail.diffs()[0]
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
    let (view, cx) = open_with_pull_request(cx, api);

    view.update(cx, |detail, cx| {
        detail.select_commit("commit-sha".to_string(), cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(detail.selected.detail.diffs().iter().all(|diff| {
            diff.as_ref().is_some_and(|diff| {
                diff.hunks
                    .iter()
                    .flat_map(|hunk| &hunk.lines)
                    .any(|line| !line.syntax_highlights.is_empty())
            })
        }));
    });
}

#[gpui::test]
async fn skipped_jobs_do_not_request_logs(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_jobs(Ok(vec![completed_job(
        1,
        "Skipped",
        CheckConclusion::Skipped,
    )]));
    let (view, cx) = open_with_pull_request(cx, api.clone());
    view.update(cx, |detail, cx| {
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.refresh_selected_workflow_logs(cx);
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_workflow_jobs_for_run"]);
    view.read_with(cx, |detail, cx| {
        let state = &log_view(detail).read(cx).state;
        assert!(!state.is_loading());
        assert!(state.error().is_none());
        assert!(state.chunk().unwrap().lines.is_empty());
    });
}

#[gpui::test]
async fn failed_job_opens_its_failed_step(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut job = completed_job(1, "Test", CheckConclusion::Failure);
    job.steps = vec![WorkflowStep {
        number: 2,
        name: "Run tests".into(),
        status: CheckStatus::Completed,
        conclusion: Some(CheckConclusion::Failure),
        started_at: None,
        completed_at: None,
    }];
    api.push_workflow_jobs(Ok(vec![job]));
    api.push_workflow_logs(Ok(
        "Test\tSetup\tok\nTest\tRun tests\t::error::failed".into()
    ));
    let (view, cx) = open_with_pull_request(cx, api);
    view.update(cx, |detail, cx| {
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.refresh_selected_workflow_logs(cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        let state = &log_view(detail).read(cx).state;
        assert_eq!(
            state.selected_section,
            Some(("Test".into(), Some("Run tests".into())))
        );
        assert_eq!(*state.visible_lines, vec![1]);
    });
}

#[gpui::test]
async fn logs_load_checks_from_other_workflows_without_downloading_their_output(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut title_run = workflow_run();
    title_run.name = "PR Title".into();
    let mut build_run = title_run.clone();
    build_run.id = 84;
    build_run.name = "PR".into();
    let job = |id, name: &str| completed_job(id, name, CheckConclusion::Success);
    api.push_workflow_jobs(Ok(vec![job(1, "PR Title")]));
    api.push_workflow_logs(Ok("PR Title\tCheck PR title\ttitle passed".into()));
    let (view, cx) = open_with_pull_request(cx, api.clone());
    view.update(cx, |detail, cx| {
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![title_run, build_run]);
        detail.refresh_selected_workflow_logs(cx);
    });
    cx.run_until_parked();

    let other_jobs = vec![job(2, "Android"), job(3, "iOS")];
    api.push_workflow_jobs(Ok(other_jobs.clone()));
    view.update(cx, |detail, cx| detail.load_workflow_log_navigation(cx));
    cx.run_until_parked();
    view.read_with(cx, |detail, cx| {
        let state = &log_view(detail).read(cx).state;
        let jobs = state.navigation_jobs.get(&84).unwrap().as_ref().unwrap();
        assert_eq!(jobs.as_ref(), &other_jobs);
        assert_eq!(state.chunk().unwrap().run_id, 42);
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
    view.update(cx, |detail, cx| {
        detail.active_tab = PanelTab::Checks;
        detail.selected.detail.workflows_load.succeed();
        detail.open_check_logs(84, "Android".into(), cx);
        assert_eq!(detail.active_tab(), PanelTab::Logs);
    });
    cx.run_until_parked();
    view.read_with(cx, |detail, cx| {
        let state = &log_view(detail).read(cx).state;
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
    let (view, cx) = open_with_pull_request(cx, api.clone());
    view.update(cx, |detail, cx| detail.refresh_selected_pull_request(cx));
    cx.run_until_parked();

    let files = if files_finish_first {
        files
            .send(Ok(vec![patched_diff_file()]))
            .expect("deliver old files");
        cx.run_until_parked();
        view.read_with(cx, |detail, _| {
            assert!(!detail.selected.detail.files().is_empty())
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

    view.read_with(cx, |detail, _| {
        assert_eq!(detail.selected_pull_request().unwrap().head_sha, "new-head");
        assert_eq!(detail.selected.detail.files()[0].path, "new-head.rs");
        assert!(!detail.selected.detail.is_any_loading());
        assert!(!detail.selected.reviews.reviews_loading());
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
async fn files_show_before_their_viewed_states_arrive(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut new_file = patched_diff_file();
    new_file.path = "src/new.rs".to_string();
    api.push_files(Ok(vec![patched_diff_file(), new_file]));
    let viewed_states = api.pending_file_viewed_states();
    let (view, cx) = open_with_pull_request(cx, api.clone());
    view.update(cx, |detail, cx| {
        let mut shown = patched_diff_file();
        shown.viewed_state = FileViewedState::Viewed;
        let files = vec![shown];
        detail
            .selected
            .detail
            .replace_diff_files(files.clone(), parse_files(&files));
        detail.spawn_pull_request_files_loader(
            PullRequestDetailCacheKey::for_pull_request(&pull_request()),
            cx,
        );
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            file_viewed_states(detail),
            [
                ("src/lib.rs".to_string(), FileViewedState::Viewed),
                ("src/new.rs".to_string(), FileViewedState::Unviewed),
            ]
        );
        assert!(!detail.selected.detail.files_load.is_loading());
    });

    viewed_states
        .send(Ok(HashMap::from([(
            "src/new.rs".to_string(),
            FileViewedState::Viewed,
        )])))
        .expect("viewed states receiver should be waiting");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            file_viewed_states(detail),
            [
                ("src/lib.rs".to_string(), FileViewedState::Unviewed),
                ("src/new.rs".to_string(), FileViewedState::Viewed),
            ]
        );
        assert_eq!(detail.reviewed_file_count(), 1);
    });
}

#[gpui::test]
async fn viewed_states_load_again_when_the_pull_request_was_left_before_they_arrived(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());
    let _never_arrives = show_files_without_viewed_states(&view, &api, cx);
    let viewed = |api: &FakeGitHubApi| {
        api.pending_file_viewed_states()
            .send(Ok(HashMap::from([(
                "src/lib.rs".to_string(),
                FileViewedState::Viewed,
            )])))
            .expect("viewed states receiver should be waiting");
    };

    view.update(cx, |detail, cx| {
        detail.show_pull_request(pull_request_numbered(8), cx);
    });
    cx.run_until_parked();
    viewed(&api);
    view.update(cx, |detail, cx| {
        detail.show_pull_request(pull_request(), cx)
    });
    cx.run_until_parked();
    view.read_with(cx, |detail, _| assert_eq!(detail.reviewed_file_count(), 1));

    // The same goes for a commit's diff that was open when they arrived.
    let arrives_over_commit = show_files_without_viewed_states(&view, &api, cx);
    view.update(cx, |detail, cx| {
        detail.select_commit("commit-sha".to_string(), cx);
    });
    cx.run_until_parked();
    arrives_over_commit
        .send(Ok(HashMap::new()))
        .expect("viewed states receiver should be waiting");
    cx.run_until_parked();
    viewed(&api);
    view.update(cx, |detail, cx| detail.show_full_pull_request_diff(cx));
    cx.run_until_parked();
    view.read_with(cx, |detail, _| assert_eq!(detail.reviewed_file_count(), 1));
}

#[gpui::test]
async fn a_file_marked_before_older_viewed_states_arrive_stays_marked(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());
    let viewed_states = show_files_without_viewed_states(&view, &api, cx);
    api.push_mark_file_viewed(Ok(()));

    view.update(cx, |detail, cx| detail.toggle_changed_file_reviewed(0, cx));
    viewed_states
        .send(Ok(HashMap::new()))
        .expect("viewed states receiver should be waiting");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| assert_eq!(detail.reviewed_file_count(), 1));
}

/// Loads the open pull request with one file, whose viewed states wait for the returned sender.
fn show_files_without_viewed_states(
    view: &Entity<PullRequestDetailView>,
    api: &FakeGitHubApi,
    cx: &mut VisualTestContext,
) -> futures::channel::oneshot::Sender<harbor_github::Result<HashMap<String, FileViewedState>>> {
    api.push_files(Ok(vec![patched_diff_file()]));
    let viewed_states = api.pending_file_viewed_states();
    view.update(cx, |detail, cx| {
        detail.selected.detail.reset_for_selection();
        detail.selected.detail.apply_details_success();
        detail.selected.detail.stack_load.succeed();
        detail.spawn_pull_request_files_loader(
            PullRequestDetailCacheKey::for_pull_request(&pull_request()),
            cx,
        );
    });
    cx.run_until_parked();
    viewed_states
}

fn file_viewed_states(detail: &PullRequestDetailView) -> Vec<(String, FileViewedState)> {
    detail
        .selected
        .detail
        .files()
        .iter()
        .map(|file| (file.path.clone(), file.viewed_state))
        .collect()
}

#[gpui::test]
async fn leaving_a_commit_diff_only_brings_back_the_pull_request_files(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut commit_file = patched_diff_file();
    commit_file.path = "src/commit_only.rs".to_string();
    api.push_files(Ok(vec![commit_file]));
    let (view, cx) = open_with_pull_request(cx, api.clone());

    view.update(cx, |detail, cx| {
        let files = vec![patched_diff_file()];
        detail
            .selected
            .detail
            .replace_diff_files(files.clone(), parse_files(&files));
        detail.selected.detail.apply_details_success();
        detail.selected.detail.files_load.succeed();
        detail.selected.detail.viewed_states_load.succeed();
        detail.cache_current_pull_request_detail_snapshot();
        detail.select_commit("commit-sha".to_string(), cx);
    });
    cx.run_until_parked();

    view.update(cx, |detail, cx| {
        assert_eq!(detail.selected.detail.files()[0].path, "src/commit_only.rs");
        // Loaded while the commit was shown, so the cached snapshot does not have it.
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.open_description_edit_for_test();

        detail.show_full_pull_request_diff(cx);

        assert!(detail.selected.active_commit_sha.is_none());
        assert_eq!(detail.selected.detail.files()[0].path, "src/lib.rs");
        assert_eq!(detail.selected.detail.workflow_runs().len(), 1);
        assert!(detail.description_editing());
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_commit_files"]);
}

#[gpui::test]
async fn commit_diff_is_not_cached_as_pull_request_detail(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_files(Ok(vec![patched_diff_file()]));
    api.push_files(Ok(Vec::new()));
    let (view, cx) = open_with_pull_request(cx, api.clone());

    view.update(cx, |detail, cx| {
        detail.select_commit("commit-sha".to_string(), cx)
    });
    cx.run_until_parked();

    view.update(cx, |detail, cx| {
        assert_eq!(detail.selected.detail.files().len(), 1);
        detail.cache_current_pull_request_detail_snapshot();
        detail.show_full_pull_request_diff(cx);
    });
    cx.run_until_parked();

    // Leaving the commit reloads the pull request's files instead of keeping the commit's.
    assert!(api.calls().contains(&"list_pull_request_files".to_string()));
}

#[gpui::test]
async fn expired_workflow_logs_report_an_error(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_workflow_jobs(Ok(Vec::new()));
    api.push_workflow_logs(Err(harbor_github::GitHubError::Http {
        status: 410,
        message: "Server Error (HTTP 410)".into(),
    }));
    let (view, cx) = open_with_pull_request(cx, api);
    let reports = DetailReports::record(&view, cx);
    view.update(cx, |detail, cx| {
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);
        detail.refresh_selected_workflow_logs(cx);
    });
    cx.run_until_parked();

    assert!(
        reports
            .errors()
            .first()
            .is_some_and(|error| error.starts_with("Logs for this run are no longer available"))
    );
}

fn show_files_with_viewed_states(
    view: &Entity<PullRequestDetailView>,
    api: &FakeGitHubApi,
    cx: &mut VisualTestContext,
) {
    show_files_without_viewed_states(view, api, cx)
        .send(Ok(HashMap::new()))
        .expect("states receiver");
    cx.run_until_parked();
    view.update(cx, |detail, _| {
        detail.cache_current_pull_request_detail_snapshot()
    });
}

fn mark_first_file(view: &Entity<PullRequestDetailView>, cx: &mut VisualTestContext) {
    view.update(cx, |detail, cx| detail.toggle_changed_file_reviewed(0, cx));
}

fn leave_and_return(view: &Entity<PullRequestDetailView>, cx: &mut VisualTestContext) {
    for shown in [pull_request_numbered(8), pull_request()] {
        view.update(cx, |detail, cx| {
            detail.cache_current_pull_request_detail_snapshot();
            detail.show_pull_request(shown, cx);
        });
        cx.run_until_parked();
    }
}

#[gpui::test]
async fn a_mark_made_before_leaving_during_a_refresh_is_kept(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());
    show_files_with_viewed_states(&view, &api, cx);
    api.push_mark_file_viewed(Ok(()));

    mark_first_file(&view, cx);
    let _threads = api.pending_review_threads();
    view.update(cx, |detail, cx| detail.load_selected_review_data(cx));
    cx.run_until_parked();
    leave_and_return(&view, cx);

    view.read_with(cx, |detail, _| assert_eq!(detail.reviewed_file_count(), 1));
}

#[gpui::test]
async fn a_mark_made_in_a_commit_diff_is_kept(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());
    show_files_with_viewed_states(&view, &api, cx);
    api.push_files(Ok(vec![patched_diff_file()]));
    api.push_mark_file_viewed(Ok(()));

    view.update(cx, |detail, cx| detail.select_commit("c".to_string(), cx));
    cx.run_until_parked();
    mark_first_file(&view, cx);
    cx.run_until_parked();
    view.update(cx, |detail, cx| detail.show_full_pull_request_diff(cx));
    cx.run_until_parked();

    view.read_with(cx, |detail, _| assert_eq!(detail.reviewed_file_count(), 1));
}

#[gpui::test]
async fn a_mark_that_fails_after_leaving_is_taken_back(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());
    show_files_with_viewed_states(&view, &api, cx);
    api.push_mark_file_viewed(Err(github_error("mark failed")));

    mark_first_file(&view, cx);
    leave_and_return(&view, cx);

    view.read_with(cx, |detail, _| assert_eq!(detail.reviewed_file_count(), 0));
}

#[gpui::test]
async fn viewed_states_newer_than_the_snapshot_load_again_after_a_commit(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());
    let states = show_files_without_viewed_states(&view, &api, cx);
    let viewed = || {
        Ok(HashMap::from([(
            patched_diff_file().path,
            FileViewedState::Viewed,
        )]))
    };
    let _threads = api.pending_review_threads();
    view.update(cx, |detail, cx| {
        // Left before the states arrived.
        detail.selected.detail.viewed_states_load.reset();
        detail.cache_current_pull_request_detail_snapshot();
        detail.selected.detail.start_viewed_states_load();
        detail.load_selected_review_data(cx);
    });
    states.send(viewed()).expect("states receiver");
    cx.run_until_parked();

    api.push_files(Ok(vec![patched_diff_file()]));
    view.update(cx, |detail, cx| detail.select_commit("c".to_string(), cx));
    cx.run_until_parked();
    api.pending_file_viewed_states()
        .send(viewed())
        .expect("states receiver");
    view.update(cx, |detail, cx| detail.show_full_pull_request_diff(cx));
    cx.run_until_parked();

    view.read_with(cx, |detail, _| assert_eq!(detail.reviewed_file_count(), 1));
}
