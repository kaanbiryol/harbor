use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use harbor_domain::{
    CheckConclusion, CheckStatus, DiffFile, FileStatus, PullRequest, ReviewThreadState,
    checks::CheckRunFilter,
};
use harbor_logs::parse_workflow_log;

use crate::{
    actions::PanelTab,
    diff::parse_files,
    pull_request_detail::{PullRequestDetailView, panels::DiffListItem},
    test_fixtures::{
        check_run, diff_file, patched_diff_file, pull_request, review_thread, workflow_run,
    },
    test_support::{FakeGitHubApi, open_detail_view},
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

fn other_pull_request() -> PullRequest {
    PullRequest {
        number: 8,
        head_sha: "def456".to_string(),
        ..pull_request()
    }
}

fn mark_sections_loaded(detail: &mut PullRequestDetailView) {
    detail.selected.detail.apply_details_success();
    detail.selected.detail.files_load.succeed();
    detail.selected.detail.viewed_states_load.succeed();
    detail.selected.detail.checks_load.succeed();
    detail.selected.detail.workflows_load.succeed();
    detail.selected.reviews.apply_reviews_success();
}

fn load_content(detail: &mut PullRequestDetailView) {
    let selected = &mut detail.selected;
    selected
        .detail
        .replace_diff_files(vec![patched_diff_file()], vec![None]);
    selected.detail.replace_check_runs(vec![check_run(
        CheckStatus::Completed,
        Some(CheckConclusion::Success),
    )]);
    selected.detail.replace_workflow_runs(vec![workflow_run()]);
    selected
        .reviews
        .replace_loaded_review_threads(vec![review_thread(ReviewThreadState::Unresolved)]);
}

fn patched_file(path: &str) -> DiffFile {
    DiffFile {
        path: path.to_string(),
        ..patched_diff_file()
    }
}

fn show_files(detail: &mut PullRequestDetailView, paths: &[&str]) {
    let files = paths.iter().copied().map(patched_file).collect::<Vec<_>>();
    let diffs = parse_files(&files);
    detail.selected.detail.replace_diff_files(files, diffs);
}

fn file_headers(detail: &PullRequestDetailView) -> Vec<usize> {
    detail
        .diff_list_items
        .iter()
        .filter_map(|item| match item {
            DiffListItem::FileHeader { file_index, .. } => Some(*file_index),
            _ => None,
        })
        .collect()
}

fn lists_lines_of(detail: &PullRequestDetailView, index: usize) -> bool {
    detail
        .diff_list_items
        .iter()
        .any(|item| matches!(item, DiffListItem::Line { file_index, .. } if *file_index == index))
}

#[gpui::test]
async fn showing_an_uncached_pull_request_clears_the_previous_state(cx: &mut TestAppContext) {
    let (view, cx) = open_with_pull_request(cx, Arc::new(FakeGitHubApi::default()));

    view.update(cx, |detail, cx| {
        load_content(detail);
        detail.selected.detail.log_chunk = Some(Arc::new(parse_workflow_log(42, "build")));
        detail
            .selected
            .checks
            .expanded_groups
            .insert("build".to_string());
        let changed_files = &mut detail.selected.changed_files;
        changed_files
            .collapsed_file_tree_folders
            .insert("src".to_string());
        changed_files
            .expanded_diff_file_paths
            .insert("src/lib.rs".to_string());
        changed_files
            .collapsed_diff_file_paths
            .insert("src/other.rs".to_string());
        changed_files
            .reviewed_file_paths
            .insert("src/lib.rs".to_string());
        changed_files
            .excluded_file_type_filters
            .insert("rs".to_string());
        changed_files.show_files_owned_by_current_user = true;
        changed_files
            .owned_file_paths
            .insert("src/lib.rs".to_string());
        detail.active_tab = PanelTab::Checks;

        detail.show_pull_request(other_pull_request(), cx);

        assert_eq!(detail.active_tab, PanelTab::Overview);
        let selected = &detail.selected;
        assert!(selected.detail.files().is_empty());
        assert!(selected.detail.check_runs().is_empty());
        assert!(selected.detail.workflow_runs().is_empty());
        assert!(selected.detail.log_chunk.is_none());
        assert!(selected.reviews.review_threads().is_empty());
        assert!(selected.checks.expanded_groups.is_empty());
        let changed_files = &selected.changed_files;
        assert!(changed_files.collapsed_file_tree_folders.is_empty());
        assert!(changed_files.expanded_diff_file_paths.is_empty());
        assert!(changed_files.collapsed_diff_file_paths.is_empty());
        assert!(changed_files.reviewed_file_paths.is_empty());
        assert!(changed_files.excluded_file_type_filters.is_empty());
        assert!(!changed_files.show_files_owned_by_current_user);
        assert!(changed_files.owned_file_paths.is_empty());
        assert!(detail.diff_list_items.is_empty());
    });
}

#[gpui::test]
async fn showing_a_cached_pull_request_restores_it_without_refetch(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());

    view.update(cx, |detail, cx| {
        load_content(detail);
        mark_sections_loaded(detail);
        detail.selected.set_diff_position(0, 3);
        detail.active_tab = PanelTab::Checks;
        detail.cache_current_pull_request_detail_snapshot();

        detail.keep_pull_request(Some(other_pull_request()), cx);
        detail.clear_selected_pull_request_detail_state(cx);
        detail.show_pull_request(pull_request(), cx);

        assert_eq!(detail.active_tab, PanelTab::Checks);
        assert_eq!(detail.active_hunk_index(), 3);
        assert_eq!(detail.selected.detail.files().len(), 1);
        assert_eq!(detail.selected.detail.check_runs().len(), 1);
        assert_eq!(detail.selected.detail.workflow_runs().len(), 1);
        assert_eq!(detail.selected.reviews.review_threads().len(), 1);
    });
    cx.run_until_parked();

    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn showing_a_cached_pull_request_drops_the_previous_one_s_ui_state(cx: &mut TestAppContext) {
    let (view, cx) = open_with_pull_request(cx, Arc::new(FakeGitHubApi::default()));

    view.update(cx, |detail, cx| {
        load_content(detail);
        mark_sections_loaded(detail);
        detail.cache_current_pull_request_detail_snapshot();

        detail.keep_pull_request(Some(other_pull_request()), cx);
        detail.clear_selected_pull_request_detail_state(cx);
        detail.selected.checks.filter = CheckRunFilter::Failed;
        detail.selected.active_commit_sha = Some("commit-sha".to_string());
        detail.open_description_edit_for_test();
        detail.selected.merge_bypass_enabled = true;
        detail.show_pull_request(pull_request(), cx);

        assert_eq!(detail.selected.checks.filter, CheckRunFilter::All);
        assert_eq!(detail.selected.active_commit_sha, None);
        assert!(!detail.description_editing());
        assert!(!detail.selected.merge_bypass_enabled);
    });
}

#[gpui::test]
async fn restoring_keeps_the_diff_position_without_refetch(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());

    view.update(cx, |detail, cx| {
        detail.selected.detail.replace_diff_files(
            vec![
                diff_file("src/a.rs", FileStatus::Modified),
                diff_file("src/b.rs", FileStatus::Modified),
            ],
            vec![None, None],
        );
        let cached_files = detail.selected.detail.shared_files();
        mark_sections_loaded(detail);
        detail.selected.set_diff_position(1, 4);
        detail.active_tab = PanelTab::Diff;
        detail.cache_current_pull_request_detail_snapshot();

        detail.selected.detail.replace_diff_files(
            vec![diff_file("src/other.rs", FileStatus::Modified)],
            vec![None],
        );
        detail.selected.set_diff_position(0, 0);

        assert!(detail.restore_selected_pull_request_detail_snapshot(cx));
        assert!(Arc::ptr_eq(
            &cached_files,
            &detail.selected.detail.shared_files()
        ));
        assert_eq!(detail.active_file_index(), 1);
        assert_eq!(detail.active_hunk_index(), 4);
    });
    cx.run_until_parked();

    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn restoring_rebuilds_the_diff_list(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());

    view.update(cx, |detail, cx| {
        show_files(detail, &["src/a.rs", "src/b.rs"]);
        let reviewed = "src/a.rs".to_string();
        let changed_files = &mut detail.selected.changed_files;
        changed_files.reviewed_file_paths.insert(reviewed);
        mark_sections_loaded(detail);
        detail.active_tab = PanelTab::Diff;
        detail.cache_current_pull_request_detail_snapshot();

        show_files(detail, &["src/other.rs"]);
        detail.selected.changed_files.reviewed_file_paths.clear();
        detail.sync_diff_list_items(cx);
        assert_eq!(file_headers(detail), [0]);

        assert!(detail.restore_selected_pull_request_detail_snapshot(cx));
        assert_eq!(file_headers(detail), [0, 1]);
        assert!(!lists_lines_of(detail, 0));
        assert!(lists_lines_of(detail, 1));
    });
    cx.run_until_parked();

    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn restoring_keeps_expanded_and_collapsed_files(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_with_pull_request(cx, api.clone());

    view.update(cx, |detail, cx| {
        show_files(detail, &["src/a.rs", "src/b.rs"]);
        let [first, second] = ["src/a.rs", "src/b.rs"].map(str::to_string);
        let changed_files = &mut detail.selected.changed_files;
        changed_files.reviewed_file_paths.insert(first.clone());
        changed_files.expanded_diff_file_paths.insert(first.clone());
        changed_files
            .collapsed_diff_file_paths
            .insert(second.clone());
        mark_sections_loaded(detail);
        detail.cache_current_pull_request_detail_snapshot();

        let changed_files = &mut detail.selected.changed_files;
        changed_files.reviewed_file_paths.clear();
        changed_files.expanded_diff_file_paths.clear();
        changed_files.collapsed_diff_file_paths.clear();
        detail.sync_diff_list_items(cx);

        assert!(detail.restore_selected_pull_request_detail_snapshot(cx));
        let changed_files = &detail.selected.changed_files;
        assert!(changed_files.reviewed_file_paths.contains(&first));
        assert!(changed_files.expanded_diff_file_paths.contains(&first));
        assert!(changed_files.collapsed_diff_file_paths.contains(&second));
        assert!(lists_lines_of(detail, 0));
        assert!(!lists_lines_of(detail, 1));
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), ["list_pull_request_commits"]);
}
