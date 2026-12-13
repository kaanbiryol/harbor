use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use harbor_domain::{DiffFile, FileViewedState};

use crate::{
    diff::parse_files,
    pull_request_detail::{PullRequestDetailView, panels::DiffListItem},
    test_fixtures::{patched_diff_file, pull_request},
    test_support::{DetailReports, FakeGitHubApi, github_error, open_detail_view},
};

/// Opens a pull request whose changed files are `files`.
fn open_with_files(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
    files: Vec<DiffFile>,
) -> (Entity<PullRequestDetailView>, &mut VisualTestContext) {
    let (view, cx) = open_detail_view(cx, api);
    view.update(cx, |detail, _| {
        detail.set_pull_request(Some(pull_request()));
        let diffs = parse_files(&files);
        detail.selected.detail.replace_diff_files(files, diffs);
    });
    (view, cx)
}

#[gpui::test]
async fn marking_changed_file_reviewed_syncs_to_github(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_mark_file_viewed(Ok(()));
    let (view, cx) = open_with_files(cx, api.clone(), vec![patched_diff_file()]);

    view.update(cx, |detail, cx| {
        detail.toggle_changed_file_reviewed(0, cx);

        assert!(detail.reviewed_file_paths().contains("src/lib.rs"));
        assert_eq!(
            detail.selected.detail.files()[0].viewed_state,
            FileViewedState::Viewed
        );
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["mark_pull_request_file_viewed"]);
}

#[gpui::test]
async fn unmarking_changed_file_reviewed_syncs_to_github(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_unmark_file_viewed(Ok(()));
    let mut file = patched_diff_file();
    file.viewed_state = FileViewedState::Viewed;
    let (view, cx) = open_with_files(cx, api.clone(), vec![file]);

    view.update(cx, |detail, cx| {
        detail.sync_reviewed_file_paths_from_files();
        detail.toggle_changed_file_reviewed(0, cx);

        assert!(!detail.reviewed_file_paths().contains("src/lib.rs"));
        assert_eq!(
            detail.selected.detail.files()[0].viewed_state,
            FileViewedState::Unviewed
        );
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["unmark_pull_request_file_viewed"]);
}

#[gpui::test]
async fn failed_mark_changed_file_reviewed_rolls_back(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_mark_file_viewed(Err(github_error("viewed state update failed")));
    let (view, cx) = open_with_files(cx, api.clone(), vec![patched_diff_file()]);
    let reports = DetailReports::record(&view, cx);

    view.update(cx, |detail, cx| {
        detail.toggle_changed_file_reviewed(0, cx);
        assert!(detail.reviewed_file_paths().contains("src/lib.rs"));
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.reviewed_file_paths().contains("src/lib.rs"));
        assert_eq!(
            detail.selected.detail.files()[0].viewed_state,
            FileViewedState::Unviewed
        );
    });
    assert!(
        reports
            .status()
            .contains("Failed to mark src/lib.rs as reviewed")
    );
    assert_eq!(api.calls(), vec!["mark_pull_request_file_viewed"]);
}

#[gpui::test]
async fn toggling_diff_file_section_does_not_select_file_or_sync_reviewed_state(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);

    view.update(cx, |detail, cx| {
        let mut first_file = patched_diff_file();
        first_file.path = "src/a.rs".to_string();
        let mut second_file = patched_diff_file();
        second_file.path = "src/b.rs".to_string();
        let files = vec![first_file, second_file];
        let diffs = parse_files(&files);
        detail.selected.detail.replace_diff_files(files, diffs);
        detail.selected.set_diff_position(1, 0);
        detail.sync_diff_list_items(cx);

        detail.toggle_diff_file_section(0, cx);

        assert_eq!(detail.active_file_index(), 1);
        assert!(
            detail
                .selected
                .changed_files
                .collapsed_diff_file_paths
                .contains("src/a.rs")
        );
        assert!(!detail.reviewed_file_paths().contains("src/a.rs"));
        assert!(
            !detail
                .diff_list_items
                .iter()
                .any(|item| matches!(item, DiffListItem::Line { file_index: 0, .. }))
        );
    });
    assert_eq!(reports.status(), "Collapsed src/a.rs");
    cx.run_until_parked();

    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn loading_files_selects_the_first_file_in_the_tree(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let files = [".gitignore", "src/lib.rs"].map(|path| {
        let mut file = patched_diff_file();
        file.path = path.to_string();
        file
    });
    let (view, cx) = open_with_files(cx, api, files.to_vec());

    view.update(cx, |detail, cx| {
        detail.select_first_visible_file(cx);
        assert_eq!(detail.active_file_index(), 1);
    });
}
