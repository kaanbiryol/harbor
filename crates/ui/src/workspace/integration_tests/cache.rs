use std::sync::Arc;

use gpui::{Context, TestAppContext};
use harbor_domain::{FileStatus, PullRequestStackMembership, RepoId};
use harbor_sync::SyncTarget;

use crate::{
    actions::PanelTab,
    diff::parse_files,
    pull_request_detail::{PendingReviewSession, panels::DiffListItem},
    test_fixtures::{diff_file, patched_diff_file, pull_request},
    workspace::{AppView, PullRequestInboxMode, test_support::FakeGitHubApi},
};

use super::{init_workspace_service_test, init_workspace_with_inbox};

#[gpui::test]
async fn cached_detail_keeps_the_inbox_stack_membership(cx: &mut TestAppContext) {
    let (view, cx) =
        init_workspace_with_inbox(cx, Arc::new(FakeGitHubApi::default()), vec![pull_request()]);
    view.update(cx, |view, cx| {
        mark_detail_sections_loaded(view, cx);
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        let membership = PullRequestStackMembership {
            number: 41,
            position: 2,
            size: 4,
            base_ref: "main".into(),
        };
        view.update_inbox_row(0, |row| row.stack = Some(membership.clone()), cx);
        assert!(view.update_detail(cx, |detail, cx| {
            detail.restore_selected_pull_request_detail_snapshot(cx)
        }));
        assert_eq!(
            view.selected_pull_request(cx)
                .and_then(|pr| pr.stack.as_ref()),
            Some(&membership)
        );
    });
}

#[gpui::test]
async fn cached_detail_takes_a_row_refreshed_after_it(cx: &mut TestAppContext) {
    let (view, cx) =
        init_workspace_with_inbox(cx, Arc::new(FakeGitHubApi::default()), vec![pull_request()]);
    view.update(cx, |view, cx| {
        mark_detail_sections_loaded(view, cx);
        view.update_inbox_row(
            0,
            |row| {
                row.body = Some("Description".to_string());
                row.unresolved_threads = 2;
            },
            cx,
        );
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        view.update_inbox_row(
            0,
            |row| {
                row.title = "Refreshed title".to_string();
                row.body = None;
                row.unresolved_threads = 0;
                row.updated_at =
                    Some(row.updated_at.unwrap_or_default() + chrono::TimeDelta::hours(1));
            },
            cx,
        );
        assert!(view.update_detail(cx, |detail, cx| {
            detail.restore_selected_pull_request_detail_snapshot(cx)
        }));

        let shown = view
            .selected_pull_request(cx)
            .expect("the pull request stays open");
        assert_eq!(shown.title, "Refreshed title");
        assert_eq!(shown.body.as_deref(), Some("Description"));
        assert_eq!(shown.unresolved_threads, 2);
        assert_eq!(
            view.pull_request_inbox.pull_requests[0].title,
            "Refreshed title"
        );
    });
}

#[gpui::test]
async fn cached_detail_restore_clears_previous_selection_state(cx: &mut TestAppContext) {
    let (view, cx) =
        init_workspace_with_inbox(cx, Arc::new(FakeGitHubApi::default()), vec![pull_request()]);
    view.update(cx, |view, cx| {
        mark_detail_sections_loaded(view, cx);
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        view.sync_runtime
            .mark_success(SyncTarget::SelectedPullRequestChecks);
        view.sync_runtime.mark_success(SyncTarget::ActiveInbox);

        assert!(view.update_detail(cx, |detail, cx| {
            detail.restore_selected_pull_request_detail_snapshot(cx)
        }));
    });
    view.read_with(cx, |view, _| {
        assert!(
            view.sync_runtime
                .sync_state(SyncTarget::SelectedPullRequestChecks)
                .is_none()
        );
        assert!(
            view.sync_runtime
                .sync_state(SyncTarget::ActiveInbox)
                .is_some()
        );
    });
}

#[gpui::test]
async fn cached_detail_restore_preserves_diff_position_without_refetch(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.replace_diff_files(
                vec![
                    diff_file("src/a.rs", FileStatus::Modified),
                    diff_file("src/b.rs", FileStatus::Modified),
                ],
                vec![None, None],
            );
        });
        let cached_files = view
            .detail
            .read(cx)
            .selected_for_test()
            .detail
            .shared_files();
        mark_detail_sections_loaded(view, cx);
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().set_diff_position(1, 4);
        });
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Diff);
        });
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.replace_diff_files(
                vec![diff_file("src/other.rs", FileStatus::Modified)],
                vec![None],
            );
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().set_diff_position(0, 0);
        });
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Checks);
        });

        assert!(view.update_detail(cx, |detail, cx| {
            detail.restore_selected_pull_request_detail_snapshot(cx)
        }));
        assert!(Arc::ptr_eq(
            &cached_files,
            &view
                .detail
                .read(cx)
                .selected_for_test()
                .detail
                .shared_files()
        ));
        assert_eq!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .files()
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            vec!["src/a.rs", "src/b.rs"]
        );
        assert_eq!(
            view.update_detail(cx, |detail, _| detail.active_file_index()),
            1
        );
        assert_eq!(
            view.update_detail(cx, |detail, _| detail.active_hunk_index()),
            4
        );
        assert_eq!(view.detail.read(cx).active_tab(), PanelTab::Diff);
    });
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.status, "Showing cached PR #7 details");
    });
    cx.run_until_parked();

    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn cached_detail_restore_rebuilds_diff_list_items(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        let files = vec![patched_file("src/a.rs"), patched_file("src/b.rs")];
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(files.clone(), parse_files(&files));
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .reviewed_file_paths
                .insert("src/a.rs".to_string());
        });
        mark_detail_sections_loaded(view, cx);
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Diff);
        });
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        let stale_files = vec![patched_file("src/other.rs")];
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(stale_files.clone(), parse_files(&stale_files));
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .reviewed_file_paths
                .clear();
        });
        view.update_detail(cx, |detail, cx| {
            detail.sync_diff_list_items(cx);
        });
        assert_eq!(
            file_headers(view.detail.read(cx).diff_list_items_for_test()),
            vec![0]
        );

        assert!(view.update_detail(cx, |detail, cx| {
            detail.restore_selected_pull_request_detail_snapshot(cx)
        }));
        assert_eq!(
            file_headers(view.detail.read(cx).diff_list_items_for_test()),
            vec![0, 1]
        );
        assert!(
            !view
                .detail
                .read(cx)
                .diff_list_items_for_test()
                .iter()
                .any(|item| matches!(item, DiffListItem::Line { file_index: 0, .. }))
        );
        assert!(
            view.detail
                .read(cx)
                .diff_list_items_for_test()
                .iter()
                .any(|item| matches!(item, DiffListItem::Line { file_index: 1, .. }))
        );
    });
    cx.run_until_parked();

    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn cached_detail_restore_preserves_diff_section_overrides(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

    view_entity.update(cx, |view, cx| {
        let files = vec![patched_file("src/a.rs"), patched_file("src/b.rs")];
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(files.clone(), parse_files(&files));
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .reviewed_file_paths
                .insert("src/a.rs".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .expanded_diff_file_paths
                .insert("src/a.rs".to_string());
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .collapsed_diff_file_paths
                .insert("src/b.rs".to_string());
        });
        mark_detail_sections_loaded(view, cx);
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });

        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .reviewed_file_paths
                .clear();
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .expanded_diff_file_paths
                .clear();
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .collapsed_diff_file_paths
                .clear();
        });
        view.update_detail(cx, |detail, cx| {
            detail.sync_diff_list_items(cx);
        });

        assert!(view.update_detail(cx, |detail, cx| {
            detail.restore_selected_pull_request_detail_snapshot(cx)
        }));
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .reviewed_file_paths
                .contains("src/a.rs")
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .expanded_diff_file_paths
                .contains("src/a.rs")
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .changed_files
                .collapsed_diff_file_paths
                .contains("src/b.rs")
        );
        assert!(
            view.detail
                .read(cx)
                .diff_list_items_for_test()
                .iter()
                .any(|item| matches!(item, DiffListItem::Line { file_index: 0, .. }))
        );
        assert!(
            !view
                .detail
                .read(cx)
                .diff_list_items_for_test()
                .iter()
                .any(|item| matches!(item, DiffListItem::Line { file_index: 1, .. }))
        );
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_pull_request_commits"]);
}

#[gpui::test]
async fn cached_inbox_restore_brings_back_selection_without_refetch(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(pull_request.repo.clone(), cx);
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.set_inbox_rows(vec![pull_request.clone()], cx);
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(vec![patched_diff_file()], vec![None]);
        });
        mark_detail_sections_loaded(view, cx);
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().set_diff_position(7, 2);
        });

        let key = view
            .current_pull_request_inbox_key()
            .expect("configured repository should produce inbox cache key");
        view.cache_current_pull_request_inbox_snapshot(cx);
        assert_eq!(view.account.inbox_cache.snapshot_count(&key), Some(1));

        view.pull_request_inbox.pull_requests.clear();
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.clear_diff_files();
        });
        view.select_pull_request_row(3, cx);
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().set_diff_position(3, 0);
        });

        assert!(view.restore_pull_request_inbox_snapshot(key, cx));
        assert_eq!(view.pull_request_inbox.pull_requests.len(), 1);
        assert_eq!(view.selected_pull_request_index(), Some(0));
        assert_eq!(view.selected_pull_request_number(), Some(7));
        assert_eq!(
            view.update_detail(cx, |detail, _| detail.active_file_index()),
            0
        );
        assert_eq!(
            view.update_detail(cx, |detail, _| detail.active_hunk_index()),
            2
        );
        assert_eq!(
            view.status,
            "Showing cached open pull requests from acme/app"
        );
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_pull_request_commits"]);
}

#[gpui::test]
async fn cached_inbox_restore_shows_changes_made_to_the_cached_detail(cx: &mut TestAppContext) {
    let pull_request = pull_request();
    let (view_entity, cx) = init_workspace_service_test(cx, Arc::new(FakeGitHubApi::default()));

    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(pull_request.repo.clone(), cx);
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.set_inbox_rows(vec![pull_request.clone()], cx);
        mark_detail_sections_loaded(view, cx);
        let key = view
            .current_pull_request_inbox_key()
            .expect("configured repository should produce inbox cache key");
        view.cache_current_pull_request_inbox_snapshot(cx);

        // A late mutation result only reaches the detail cache, after the inbox was cached.
        let pending_review = PendingReviewSession {
            node_id: "review-node".into(),
            comment_count: 2,
        };
        view.update_detail(cx, |detail, _| {
            let detail_key = detail
                .selected_pull_request_detail_key()
                .expect("selected pull request");
            detail
                .account_mut_for_test()
                .detail_cache
                .set_pending_review(&detail_key, pending_review.clone());
        });

        assert!(view.restore_pull_request_inbox_snapshot(key, cx));
        assert_eq!(
            view.detail
                .read(cx)
                .selected_for_test()
                .reviews
                .pending_review(),
            Some(&pending_review)
        );
    });
}

#[gpui::test]
async fn cached_inbox_restore_rebuilds_diff_list_items(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(pull_request.repo.clone(), cx);
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.set_inbox_rows(vec![pull_request.clone()], cx);
        let files = vec![patched_file("src/a.rs"), patched_file("src/b.rs")];
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(files.clone(), parse_files(&files));
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .reviewed_file_paths
                .insert("src/a.rs".to_string());
        });
        mark_detail_sections_loaded(view, cx);

        let key = view
            .current_pull_request_inbox_key()
            .expect("configured repository should produce inbox cache key");
        view.cache_current_pull_request_inbox_snapshot(cx);

        view.pull_request_inbox.pull_requests.clear();
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.clear_diff_files();
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .changed_files
                .reviewed_file_paths
                .clear();
        });
        view.update_detail(cx, |detail, cx| {
            detail.sync_diff_list_items(cx);
        });
        assert!(view.detail.read(cx).diff_list_items_for_test().is_empty());

        assert!(view.restore_pull_request_inbox_snapshot(key, cx));
        assert_eq!(
            file_headers(view.detail.read(cx).diff_list_items_for_test()),
            vec![0, 1]
        );
        assert!(
            !view
                .detail
                .read(cx)
                .diff_list_items_for_test()
                .iter()
                .any(|item| matches!(item, DiffListItem::Line { file_index: 0, .. }))
        );
        assert!(
            view.detail
                .read(cx)
                .diff_list_items_for_test()
                .iter()
                .any(|item| matches!(item, DiffListItem::Line { file_index: 1, .. }))
        );
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_pull_request_commits"]);
}

#[gpui::test]
async fn repository_load_restores_in_memory_snapshot_before_refresh(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let cached_pull_request = pull_request();
    let mut refreshed_pull_request = cached_pull_request.clone();
    refreshed_pull_request.title = "Updated pull request".to_string();
    api.push_open_pull_requests(Ok(vec![refreshed_pull_request.clone()]));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(cached_pull_request.repo.clone(), cx);
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.set_inbox_rows(vec![cached_pull_request.clone()], cx);
        mark_detail_sections_loaded(view, cx);
        view.cache_current_pull_request_inbox_snapshot(cx);

        view.set_configured_repository(RepoId::new("acme", "other"), cx);
        view.pull_request_inbox
            .set_mode(PullRequestInboxMode::Closed);
        view.pull_request_inbox.pull_requests.clear();

        view.load_repository_pull_requests_from_cache(
            cached_pull_request.repo.clone(),
            PullRequestInboxMode::Open,
            cx,
        );

        assert_eq!(
            view.pull_request_inbox.pull_requests,
            vec![cached_pull_request.clone()]
        );
        assert!(view.pull_request_inbox.load.is_loading());
        assert_eq!(
            view.status,
            "Showing cached open pull requests from acme/app"
        );
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.pull_request_inbox.pull_requests,
            vec![refreshed_pull_request.clone()]
        );
        assert_eq!(view.status, "Loaded 1 open pull requests from acme/app");
        assert!(!view.pull_request_inbox.load.is_loading());
    });
    assert_eq!(
        api.calls(),
        vec![
            "list_pull_request_commits",
            "list_open_pull_request_sections",
        ]
    );
}

fn mark_detail_sections_loaded(view: &mut AppView, cx: &mut Context<AppView>) {
    view.update_detail(cx, |detail, _| {
        detail
            .selected_mut_for_test()
            .detail
            .apply_details_success();
        detail.selected_mut_for_test().detail.files_load.succeed();
        detail.selected_mut_for_test().detail.checks_load.succeed();
        detail
            .selected_mut_for_test()
            .detail
            .workflows_load
            .succeed();
        detail
            .selected_mut_for_test()
            .reviews
            .apply_reviews_success();
    });
}

fn patched_file(path: &str) -> harbor_domain::DiffFile {
    let mut file = patched_diff_file();
    file.path = path.to_string();
    file
}

fn file_headers(items: &[DiffListItem]) -> Vec<usize> {
    items
        .iter()
        .filter_map(|item| match item {
            DiffListItem::FileHeader { file_index, .. } => Some(*file_index),
            DiffListItem::Line { .. }
            | DiffListItem::ReviewComposer { .. }
            | DiffListItem::ReviewThread { .. }
            | DiffListItem::DiffUnavailable { .. } => None,
        })
        .collect()
}
