use std::sync::Arc;

use crate::gpui_component::Root;
use gpui::{
    AppContext, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, point, px, test::TestWindowExt,
};
use harbor_domain::{
    Label, MergeQueueState, MergeState, PullRequestComment, PullRequestCommit,
    PullRequestMetadataOptions, PullRequestPerson, PullRequestReview, PullRequestReviewState,
    ReviewDecision, ReviewThreadState,
};

use crate::actions::PanelTab;
use crate::test_fixtures::{pull_request, review_thread, test_time};
use crate::workspace::{
    AppView,
    test_support::{FakeGitHubApi, init_test_theme, open_workspace_window},
};

#[gpui::test]
async fn overview_markdown_state_survives_virtual_row_recreation(cx: &mut TestAppContext) {
    init_test_theme(cx);

    let (_, _) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
        view.update(cx, |view, cx| {
            let first = view.update_detail(cx, |detail, cx| {
                detail.ensure_overview_markdown_state("comment:1".to_string(), "first body", cx)
            });
            let reused = view.update_detail(cx, |detail, cx| {
                detail.ensure_overview_markdown_state("comment:1".to_string(), "first body", cx)
            });
            let updated = view.update_detail(cx, |detail, cx| {
                detail.ensure_overview_markdown_state("comment:1".to_string(), "updated body", cx)
            });

            assert_eq!(first.entity_id(), reused.entity_id());
            assert_eq!(first.entity_id(), updated.entity_id());
            assert_eq!(
                view.detail_for_test()
                    .read(cx)
                    .overview_state
                    .markdown_state_source("comment:1"),
                Some("updated body")
            );
        });
        Root::new(view, window, cx)
    });
}

#[gpui::test]
async fn overview_uses_skeletons_until_initial_data_finishes(cx: &mut TestAppContext) {
    let (_view, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let mut pull_request = pull_request();
            pull_request.merge_capabilities.queue_state = MergeQueueState::Disabled;
            view.set_inbox_rows(vec![pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    let description_loading = cx
        .debug_bounds("pull-request-overview-description-loading")
        .expect("description skeleton should render while overview loads");
    let activity_loading = cx
        .debug_bounds("pull-request-overview-activity-loading")
        .expect("activity loader should render");
    assert!(activity_loading.size.height > px(28.0));
    assert!(activity_loading.size.height <= px(112.0));
    assert!(
        activity_loading.origin.y >= description_loading.origin.y + description_loading.size.height
    );
    assert!(
        activity_loading.origin.y
            <= description_loading.origin.y + description_loading.size.height + px(16.0)
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-loading-row-1")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_none()
    );
    assert!(cx.debug_bounds("pull-request-overview-panel").is_some());
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-sidebar-loading")
            .is_some()
    );
    assert!(cx.debug_bounds("pull-request-overview-sidebar").is_some());
    assert!(cx.debug_bounds("pull-request-header-actions").is_some());
    assert!(cx.debug_bounds("approve-pr-shortcut").is_some());
    assert_eq!(
        cx.update(|window, _| window.find("approve-pr-primary").disabled()),
        Some(true)
    );
    assert_eq!(
        cx.update(|window, _| window.find("merge-pr-primary").disabled()),
        Some(true)
    );
    assert!(cx.debug_bounds("pull-request-panel-tabs").is_some());
    assert!(
        cx.debug_bounds("pull-request-overview-comment-input")
            .is_none()
    );
}

#[gpui::test]
async fn overview_waits_for_slow_reviews_and_shows_terminal_errors(cx: &mut TestAppContext) {
    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            view.set_inbox_rows(vec![pull_request()], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.commits_load.succeed();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.reviews.start_reviews_load();
            });
            view.update_detail(cx, |detail, cx| {
                detail.replace_loaded_review_threads(
                    vec![review_thread(ReviewThreadState::Unresolved)],
                    cx,
                );
            });
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh while reviews are still loading");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_some()
    );
    let loading_sidebar = cx.debug_bounds("pull-request-overview-sidebar").unwrap();
    let loading_actions = cx.debug_bounds("pull-request-header-actions").unwrap();
    let loading_metadata = cx.debug_bounds("pull-request-header-metadata").unwrap();
    let loading_logs_tab = cx.debug_bounds("pull-request-panel-tab-Logs").unwrap();
    assert!(cx.debug_bounds("overview-tab-unresolved-count").is_none());

    view_entity.update(cx, |view, cx| {
        view.update_inbox_row(
            0,
            |row| {
                row.merge_capabilities.queue_state = MergeQueueState::Enabled;
                row.merge_capabilities.viewer_can_queue = true;
            },
            cx,
        );
        view.update_detail(cx, |detail, _| {
            detail
                .selected
                .reviews
                .apply_reviews_failure("Failed to load review history");
        });
        cx.notify();
    });
    cx.refresh()
        .expect("test window should refresh after the review load finishes");
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );
    assert_eq!(
        cx.debug_bounds("pull-request-overview-sidebar"),
        Some(loading_sidebar)
    );
    let ready_actions = cx.debug_bounds("pull-request-header-actions").unwrap();
    assert_eq!(ready_actions.right(), loading_actions.right());
    assert_eq!(ready_actions.top(), loading_actions.top());
    assert_eq!(
        cx.debug_bounds("pull-request-header-metadata"),
        Some(loading_metadata)
    );
    assert_eq!(
        cx.debug_bounds("pull-request-panel-tab-Logs"),
        Some(loading_logs_tab)
    );
    assert!(cx.debug_bounds("overview-tab-unresolved-count").is_some());
    assert!(cx.debug_bounds("approve-pr-shortcut").is_some());
    assert_ne!(
        cx.update(|window, _| window.find("approve-pr-primary").disabled()),
        Some(true)
    );
}

#[gpui::test]
async fn overview_reveals_content_together_after_pull_request_switch(cx: &mut TestAppContext) {
    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let mut first_pull_request = pull_request();
            first_pull_request.body = Some("First description".to_string());
            let mut second_pull_request = pull_request();
            second_pull_request.number = 8;
            second_pull_request.head_sha = "def456".to_string();
            view.set_inbox_rows(vec![first_pull_request, second_pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.files_load.succeed();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.commits_load.succeed();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.reviews.apply_reviews_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail.cache_current_pull_request_detail_snapshot();
        });
        view.update_detail(cx, |detail, _| {
            detail.overview_state.cache_current_content();
        });
        view.select_pull_request_row(1, cx);
        view.clear_selected_pull_request_detail_state(cx);
        view.update_detail(cx, |detail, _| {
            detail.selected.detail.details_load.start();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected.detail.files_load.start();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected.detail.commits_load.succeed();
        });
        view.update_detail(cx, |detail, _| {
            detail.selected.reviews.apply_reviews_success();
        });
        cx.notify();
    });

    cx.refresh()
        .expect("test window should refresh after switching pull requests");
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_some()
    );
    assert!(cx.debug_bounds("pull-request-overview-activity").is_some());
    assert!(
        cx.debug_bounds("pull-request-overview-activity-loading-row-1")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-sidebar-loading")
            .is_some()
    );
    assert!(cx.debug_bounds("pull-request-merge-readiness").is_none());

    view_entity.update(cx, |view, cx| {
        view.update_inbox_row(
            1,
            |row| {
                row.body = Some(
                    "## Second description\n\nThis content arrives with pull request metadata."
                        .to_string(),
                );
            },
            cx,
        );
        view.update_detail(cx, |detail, _| {
            detail.selected.detail.apply_details_success();
        });
        cx.notify();
    });

    cx.refresh()
        .expect("test window should refresh after metadata loads");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_none()
    );

    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-sidebar-loading")
            .is_some()
    );

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail.selected.detail.files_load.succeed();
        });
        cx.notify();
    });
    cx.refresh()
        .expect("test window should refresh after changed files load");
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );
    let description = cx
        .debug_bounds("pull-request-overview-description")
        .expect("parsed description should render before activity");
    let activity_header = cx
        .debug_bounds("pull-request-overview-activity-header")
        .expect("activity should render after description parsing");
    assert!(
        activity_header.origin.y >= description.origin.y + description.size.height,
        "activity should start below the fully laid out description"
    );
    assert!(
        cx.debug_bounds("pull-request-overview-sidebar-loading")
            .is_none()
    );
    assert!(cx.debug_bounds("pull-request-merge-readiness").is_some());

    view_entity.update(cx, |view, cx| {
        view.select_pull_request(0, cx);
    });
    cx.refresh()
        .expect("cached overview should render without another parsing turn");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );

    view_entity.update(cx, |view, cx| {
        view.select_pull_request(1, cx);
    });
    cx.refresh()
        .expect("second cached overview should render without another parsing turn");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );
}

#[gpui::test]
async fn long_overview_descriptions_share_the_virtualized_overview_scroll(cx: &mut TestAppContext) {
    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let mut pull_request = pull_request();
            pull_request.body = Some("description paragraph\n\n".repeat(400));
            view.set_inbox_rows(vec![pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.commits_load.succeed();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.reviews.apply_reviews_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");

    assert!(
        cx.debug_bounds("pull-request-overview-description-block-0")
            .is_some(),
        "the first visible markdown block should render"
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description-block-100")
            .is_none(),
        "offscreen markdown blocks should not render"
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_none(),
        "activity should follow the full description in the same list"
    );

    view_entity.update(cx, |view, cx| {
        assert!(
            view.detail_for_test()
                .read(cx)
                .overview_state
                .description_block_count()
                > 100
        );
        view.update_detail(cx, |detail, _| {
            detail
                .overview_state
                .list_state
                .scroll_to(gpui::ListOffset {
                    item_ix: 101,
                    offset_in_item: px(0.0),
                });
        });
        cx.notify();
    });
    cx.refresh()
        .expect("test window should refresh after scrolling the description");

    assert!(
        cx.debug_bounds("pull-request-overview-description-block-100")
            .is_some(),
        "scrolling the overview should reveal later markdown blocks"
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_none(),
        "the description header should leave the viewport with the shared scroll"
    );
}

#[gpui::test]
async fn overview_panel_renders_description_and_editable_metadata(cx: &mut TestAppContext) {
    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let mut pull_request = pull_request();
            pull_request.body = Some("## summary\n\n- Adds a focused fixture".to_string());
            pull_request.unresolved_threads = 5;
            pull_request.labels = vec![Label {
                name: "needs-review".to_string(),
                color: Some("34d399".to_string()),
            }];
            view.set_inbox_rows(vec![pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
            });
            view.update_detail(cx, |detail, _| {
                detail
                    .selected
                    .detail
                    .replace_commits(vec![PullRequestCommit {
                        sha: "abc123".to_string(),
                        message: "Add commit count".to_string(),
                        author: "octocat".to_string(),
                        author_avatar_url: None,
                        authored_at: Some(test_time()),
                    }]);
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.commits_load.succeed();
            });
            let unresolved_thread = review_thread(ReviewThreadState::Unresolved);
            let mut resolved_thread = review_thread(ReviewThreadState::Resolved);
            resolved_thread.id = "thread-resolved".to_string();
            resolved_thread.path = "src/resolved.rs".to_string();
            resolved_thread.comments[0].id = "comment-resolved".to_string();
            view.update_detail(cx, |detail, _| {
                detail.selected.reviews.replace_reviews_and_loaded_threads(
                    vec![
                        PullRequestReview {
                            id: "review-1".to_string(),
                            node_id: Some("review-node-1".to_string()),
                            author: "reviewer".to_string(),
                            author_avatar_url: None,
                            state: PullRequestReviewState::Approved,
                            body: None,
                            submitted_at: Some(test_time()),
                        },
                        PullRequestReview {
                            id: "review-empty".to_string(),
                            node_id: Some("review-node-empty".to_string()),
                            author: "reviewer".to_string(),
                            author_avatar_url: None,
                            state: PullRequestReviewState::Commented,
                            body: None,
                            submitted_at: Some(test_time()),
                        },
                    ],
                    vec![PullRequestComment {
                        id: "comment-1".to_string(),
                        author: "reviewer".to_string(),
                        author_avatar_url: None,
                        body: "Looks good".to_string(),
                        created_at: test_time(),
                        updated_at: None,
                    }],
                    vec![unresolved_thread, resolved_thread],
                );
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.reviews.apply_reviews_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");
    assert!(cx.debug_bounds("pull-request-overview-panel").is_some());
    let description = cx
        .debug_bounds("pull-request-overview-description")
        .expect("overview description should render");
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );
    assert!(cx.debug_bounds("pull-request-overview-sidebar").is_some());
    assert!(cx.debug_bounds("pull-request-overview-timeline").is_some());
    assert!(cx.debug_bounds("overview-review-review-1").is_some());
    assert!(cx.debug_bounds("overview-review-review-empty").is_none());
    assert!(
        cx.debug_bounds("overview-thread-comment-thread-1-0")
            .is_some()
    );
    assert!(
        cx.debug_bounds("overview-thread-comment-thread-resolved-0")
            .is_none()
    );
    let unresolved_thread = cx
        .debug_bounds("overview-thread-card-thread-1")
        .expect("unresolved thread should render");
    assert!(
        unresolved_thread.origin.x + unresolved_thread.size.width
            >= description.origin.x + description.size.width - px(1.0),
        "timeline thread should fill the available content width"
    );
    assert!(cx.debug_bounds("overview-thread-diff-thread-1").is_some());
    let reply_field = cx
        .debug_bounds("overview-reply-field-thread-1")
        .expect("overview reply field should render");
    let toggle_thread = cx
        .debug_bounds("overview-toggle-thread-thread-1")
        .expect("overview resolve action should render");
    assert!(
        reply_field.origin.x >= unresolved_thread.origin.x
            && reply_field.origin.x + reply_field.size.width
                <= unresolved_thread.origin.x + unresolved_thread.size.width,
        "reply field should stay inside the thread card"
    );
    assert!(
        toggle_thread.origin.x + toggle_thread.size.width
            <= unresolved_thread.origin.x + unresolved_thread.size.width,
        "resolve action should stay inside the thread card"
    );
    let thread_node = cx
        .debug_bounds("overview-thread-node-thread-1")
        .expect("overview thread timeline node should render");
    let thread_header = cx
        .debug_bounds("overview-thread-toggle-thread-1")
        .expect("overview thread header should render");
    assert!(
        (thread_node.center().y - thread_header.center().y).abs() <= px(1.0),
        "timeline node should be vertically centered with the file header"
    );
    assert!(cx.debug_bounds("add-reaction-trigger-comment-1").is_some());
    cx.simulate_click(reply_field.center(), Modifiers::none());
    cx.refresh()
        .expect("test window should refresh after opening reply");
    assert!(
        cx.debug_bounds("overview-submit-thread-reply-thread-1")
            .is_some()
    );
    let cancel_reply = cx
        .debug_bounds("overview-cancel-thread-reply-thread-1")
        .expect("overview reply cancel button should render");
    cx.simulate_click(cancel_reply.center(), Modifiers::none());
    cx.refresh()
        .expect("test window should refresh after cancelling reply");
    assert!(cx.debug_bounds("overview-reply-field-thread-1").is_some());
    let unresolved_thread = cx
        .debug_bounds("overview-thread-toggle-thread-1")
        .expect("unresolved thread should remain visible");
    cx.simulate_click(unresolved_thread.center(), Modifiers::none());
    cx.refresh()
        .expect("test window should refresh after collapsing");
    assert!(
        cx.debug_bounds("overview-thread-comment-thread-1-0")
            .is_none()
    );
    let resolved_thread = cx
        .debug_bounds("overview-thread-toggle-thread-resolved")
        .expect("resolved thread summary should render");
    cx.simulate_click(resolved_thread.center(), Modifiers::none());
    cx.refresh()
        .expect("test window should refresh after toggle");
    assert!(
        cx.debug_bounds("overview-thread-comment-thread-resolved-0")
            .is_some()
    );
    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail_for_test().read(cx).active_tab,
            PanelTab::Overview
        );
    });
    assert!(
        cx.debug_bounds("pull-request-overview-comment-composer")
            .is_some()
    );
    let comment_input = cx
        .debug_bounds("pull-request-overview-comment-input")
        .expect("overview comment input should render");
    assert!(comment_input.size.height > px(36.));
    assert!(comment_input.size.height < px(160.));
    assert!(cx.debug_bounds("pull-request-merge-readiness").is_some());
    assert!(
        cx.debug_bounds("pull-request-unresolved-conversations-row")
            .is_some()
    );
    assert!(cx.debug_bounds("overview-tab-unresolved-count").is_some());
    assert!(cx.debug_bounds("commits-tab-count").is_some());
    let author_chip = cx
        .debug_bounds("pull-request-person-octocat")
        .expect("pull request author chip should render");
    assert!(author_chip.size.width > px(40.));
    assert!(cx.debug_bounds("pull-request-person-reviewer").is_some());
    assert!(
        cx.debug_bounds("pull-request-review-status-reviewer")
            .is_some()
    );
    let label_chip = cx
        .debug_bounds("pull-request-label-needs-review")
        .expect("pull request label chip should render");
    assert!(label_chip.size.width > px(40.));
    assert!(cx.debug_bounds("add-reviewer-control").is_some());
    assert!(cx.debug_bounds("add-assignee-control").is_some());
    assert!(cx.debug_bounds("add-label-control").is_some());
    assert!(cx.debug_bounds("changed-files-sidebar").is_none());
}

#[gpui::test]
async fn assignee_picker_fits_long_names_and_selects_a_search_result(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_metadata_options(Ok(PullRequestMetadataOptions {
        assignees: vec![
            PullRequestPerson {
                login: "octocat".into(),
                avatar_url: None,
            },
            PullRequestPerson {
                login: "linus".into(),
                avatar_url: None,
            },
        ],
        ..Default::default()
    }));
    api.push_add_pull_request_assignee(Ok(()));
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| {
            let mut view = AppView::new_with_github_api(api, window, cx);
            let mut pull_request = pull_request();
            pull_request.assignees = vec![PullRequestPerson {
                login: "very-long-github-assignee-name-with-hyphens".into(),
                avatar_url: None,
            }];
            view.set_inbox_rows(vec![pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
                detail.selected.detail.commits_load.succeed();
                detail.selected.reviews.apply_reviews_success();
            });
            view
        })
    });
    cx.refresh().expect("assignee row should render");
    let assignee = cx
        .debug_bounds("pull-request-person-very-long-github-assignee-name-with-hyphens")
        .expect("long assignee should render");
    let trigger = cx
        .debug_bounds("add-assignee-control")
        .expect("assignee picker trigger");
    assert!(assignee.right() < trigger.left());

    cx.update(|window, cx| window.click("open-add-assignee", cx));
    cx.run_until_parked();
    cx.refresh().expect("assignee picker should render");
    assert!(cx.debug_bounds("add-assignee-menu").is_some());
    cx.simulate_input("linus");
    cx.refresh().expect("filtered assignees should render");
    cx.update(|window, cx| window.click("metadata-assignee-choice-0", cx));
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        let pull_request = view.selected_pull_request(cx).expect("selected PR");
        assert!(
            pull_request
                .assignees
                .iter()
                .any(|person| person.login == "linus")
        );
    });
}

#[gpui::test]
async fn overview_description_and_activity_scroll_together(cx: &mut TestAppContext) {
    let (_view, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            view.set_inbox_rows(vec![pull_request()], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.replace_commits(
                    (0..24)
                        .map(|index| PullRequestCommit {
                            sha: format!("commit-{index}"),
                            message: format!("Timeline commit {index}"),
                            author: "octocat".to_string(),
                            author_avatar_url: None,
                            authored_at: Some(test_time()),
                        })
                        .collect(),
                );
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.commits_load.succeed();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.reviews.apply_reviews_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    let timeline = cx
        .debug_bounds("pull-request-overview-timeline")
        .expect("overview timeline should render");
    let description_before_scroll = cx
        .debug_bounds("pull-request-overview-description")
        .expect("overview description should render");

    cx.simulate_event(ScrollEvent {
        position: timeline.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-400.0))),
        ..Default::default()
    });
    cx.refresh()
        .expect("test window should refresh after scrolling the timeline");

    let description_after_scroll = cx.debug_bounds("pull-request-overview-description");
    assert!(
        description_after_scroll.is_none_or(|description| {
            description.origin.y < description_before_scroll.origin.y
        }),
        "scrolling activity should also move the description"
    );
}

#[gpui::test]
async fn overview_merge_checklist_stays_on_one_line_per_row(cx: &mut TestAppContext) {
    let (_view, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| {
            let mut view =
                AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx);
            let mut pull_request = pull_request();
            pull_request.merge_state = Some(MergeState::Behind);
            pull_request.review_decision = Some(ReviewDecision::ChangesRequested);
            pull_request.checks_summary.pending = 2;
            pull_request.checks_summary.total = 3;
            pull_request.unresolved_threads = 5;
            pull_request.merge_capabilities.queue_state = MergeQueueState::Queued;
            pull_request.base_ref = format!("release/{}", "long-branch-name-".repeat(8));
            view.set_inbox_rows(vec![pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
                detail.selected.detail.commits_load.succeed();
                detail.selected.reviews.apply_reviews_success();
                detail.active_tab = PanelTab::Overview;
            });
            view
        })
    });

    cx.refresh().expect("merge checklist should render");
    for (selector, label_selector, value_selector) in [
        (
            "pull-request-review-readiness-row",
            "pull-request-review-readiness-row-label",
            "pull-request-review-readiness-row-value",
        ),
        (
            "pull-request-checks-summary-row",
            "pull-request-checks-summary-row-label",
            "pull-request-checks-summary-row-value",
        ),
        (
            "pull-request-conflicts-summary-row",
            "pull-request-conflicts-summary-row-label",
            "pull-request-conflicts-summary-row-value",
        ),
        (
            "pull-request-unresolved-conversations-row",
            "pull-request-unresolved-conversations-row-label",
            "pull-request-unresolved-conversations-row-value",
        ),
        (
            "pull-request-merge-readiness-row",
            "pull-request-merge-readiness-row-label",
            "pull-request-merge-readiness-row-value",
        ),
        (
            "pull-request-merge-queue-summary-row",
            "pull-request-merge-queue-summary-row-label",
            "pull-request-merge-queue-summary-row-value",
        ),
    ] {
        let row = cx.debug_bounds(selector).expect(selector);
        let label = cx.debug_bounds(label_selector).expect(label_selector);
        let value = cx.debug_bounds(value_selector).expect(value_selector);
        assert!(label.size.width > px(0.0), "{selector} label is hidden");
        assert!(value.size.width > px(0.0), "{selector} value is hidden");
        assert!(label.right() < value.left(), "{selector} text overlaps");
        assert!(value.right() <= row.right(), "{selector} value overflows");
        assert!(
            label.size.height <= row.size.height,
            "{selector} label wraps"
        );
        assert_eq!(
            value.size.height, label.size.height,
            "{selector} value wraps"
        );
    }
}

#[gpui::test]
async fn overview_sidebar_scrolls_independently(cx: &mut TestAppContext) {
    let (_view, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let mut pull_request = pull_request();
            pull_request.unresolved_threads = 5;
            pull_request.labels = (0..24)
                .map(|index| Label {
                    name: format!("sidebar-overflow-{index}"),
                    color: None,
                })
                .collect();
            view.set_inbox_rows(vec![pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.commits_load.succeed();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.reviews.apply_reviews_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    let sidebar = cx
        .debug_bounds("pull-request-overview-sidebar")
        .expect("overview sidebar should render");
    let people_before_scroll = cx
        .debug_bounds("pull-request-people-card")
        .expect("people card should render");
    let description_before_scroll = cx
        .debug_bounds("pull-request-overview-description")
        .expect("overview description should render");

    cx.simulate_event(ScrollEvent {
        position: sidebar.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-400.0))),
        ..Default::default()
    });
    cx.refresh()
        .expect("test window should refresh after scrolling the sidebar");

    let people_after_scroll = cx
        .debug_bounds("pull-request-people-card")
        .expect("people card should remain rendered after scrolling");
    let description_after_scroll = cx
        .debug_bounds("pull-request-overview-description")
        .expect("overview description should remain rendered after scrolling");
    assert!(
        people_after_scroll.origin.y < people_before_scroll.origin.y,
        "scrolling over the overview sidebar should move its cards"
    );
    assert_eq!(
        description_after_scroll.origin.y, description_before_scroll.origin.y,
        "scrolling over the overview sidebar should not move the timeline"
    );
}

// Inline code renders without its backticks, so `[ ]` shows a checkbox that is no task in
// the description text.
#[gpui::test]
async fn description_task_toggle_refuses_checkboxes_the_text_does_not_have(
    cx: &mut TestAppContext,
) {
    let body = "- `[ ]` marks an open item\n- [ ] Ship it";
    let api = Arc::new(FakeGitHubApi::default());
    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx));
        view.update(cx, |view, cx| {
            let mut pull_request = pull_request();
            pull_request.body = Some(body.to_string());
            view.set_inbox_rows(vec![pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
                detail.selected.detail.commits_load.succeed();
                detail.selected.reviews.apply_reviews_success();
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });
    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();

    view_entity.update_in(cx, |view, window, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.toggle_pull_request_description_task(0, 2..5, true, window, cx);
        });
    });
    cx.run_until_parked();

    assert!(api.calls().is_empty(), "{:?}", api.calls());
    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail_for_test()
                .read(cx)
                .selected_pull_request()
                .and_then(|pull_request| pull_request.body.as_deref()),
            Some(body)
        );
    });
}

#[gpui::test]
async fn description_task_toggles_save_revert_on_failure_and_keep_newer_github_edits(
    cx: &mut TestAppContext,
) {
    let body = "Intro\n\n- [ ] first\n- [ ] second";
    let checked_body = "Intro\n\n- [ ] first\n- [x] second";
    let on_github = |body: &str| {
        let mut pull_request = pull_request();
        pull_request.body = Some(body.to_string());
        Ok(pull_request)
    };
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_detail(on_github(body));
    api.push_update_pull_request_body(Ok(()));
    api.push_pull_request_detail(on_github(checked_body));
    api.push_update_pull_request_body(Err(harbor_github::GitHubError::Transport(
        "offline".to_string(),
    )));
    let edited_on_github = "Intro\n\n- [ ] first\n- [x] second\n- [ ] third";
    api.push_pull_request_detail(on_github(edited_on_github));
    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx));
        view.update(cx, |view, cx| {
            let mut pull_request = pull_request();
            pull_request.body = Some(body.to_string());
            view.set_inbox_rows(vec![pull_request], cx);
            view.pull_request_inbox_mut_for_test().set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.apply_details_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.commits_load.succeed();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.reviews.apply_reviews_success();
            });
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Overview;
            });
            cx.notify();
        });
        view
    });
    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();

    let second_marker = "- [ ] first\n- ".len();
    let toggle = |checked: bool, cx: &mut gpui::VisualTestContext| {
        view_entity.update_in(cx, |view, window, cx| {
            assert_eq!(
                view.detail_for_test()
                    .read(cx)
                    .overview_state
                    .description_block_count(),
                2
            );
            view.update_detail(cx, |detail, cx| {
                detail.toggle_pull_request_description_task(
                    1,
                    second_marker..second_marker + 3,
                    checked,
                    window,
                    cx,
                );
            });
            view.detail_for_test()
                .read(cx)
                .selected_pull_request()
                .and_then(|pull_request| pull_request.body.clone())
        })
    };

    assert_eq!(toggle(true, cx).as_deref(), Some(checked_body));
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after saving");
    cx.run_until_parked();

    assert_eq!(toggle(false, cx).as_deref(), Some(body));
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.pull_request_inbox_for_test().pull_requests[0]
                .body
                .as_deref(),
            Some(checked_body)
        );
    });

    toggle(false, cx);
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.pull_request_inbox_for_test().pull_requests[0]
                .body
                .as_deref(),
            Some(edited_on_github)
        );
    });
    assert_eq!(
        api.calls(),
        vec![
            "get_pull_request",
            "update_pull_request_body",
            "get_pull_request",
            "update_pull_request_body",
            "get_pull_request",
        ]
    );
}
