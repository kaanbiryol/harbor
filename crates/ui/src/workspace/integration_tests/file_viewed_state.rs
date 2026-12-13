use std::sync::Arc;

use gpui::TestAppContext;

use crate::{
    diff::parse_files,
    test_fixtures::{patched_diff_file, pull_request, pull_request_numbered},
    workspace::test_support::FakeGitHubApi,
};

use super::{github_error, init_workspace_with_inbox};

#[gpui::test]
async fn failed_mark_changed_file_reviewed_is_reported_after_the_selection_moved(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_mark_file_viewed(Err(github_error("viewed state update failed")));
    let (view_entity, cx) = init_workspace_with_inbox(
        cx,
        api.clone(),
        vec![pull_request(), pull_request_numbered(8)],
    );

    view_entity.update(cx, |view, cx| {
        let files = vec![patched_diff_file()];
        view.update_detail(cx, |detail, cx| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(files.clone(), parse_files(&files));
            detail.toggle_changed_file_reviewed(0, cx);
        });
        view.select_pull_request(1, cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert!(view.error_log.entries().any(|entry| {
            entry
                .message
                .contains("Failed to mark src/lib.rs as reviewed")
        }));
    });
}
