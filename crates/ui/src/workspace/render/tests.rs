use crate::pull_request_detail::DetailOverlay;
use std::sync::Arc;

use gpui::{
    AppContext, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use harbor_domain::{PullRequestCommit, PullRequestStackMembership, RepoId};

use super::*;
use crate::{
    gpui_component::Root,
    test_fixtures::{pull_request, test_time},
    workspace::{
        GitHubAuthSource, GitHubAuthStatus,
        test_support::{FakeGitHubApi, init_test_theme, open_workspace_window},
    },
};

#[gpui::test]
async fn pull_request_header_spans_details_and_panel(cx: &mut TestAppContext) {
    init_test_theme(cx);

    let window = cx.open_window(size(px(1012.), px(700.)), |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let mut pull_request = pull_request();
            pull_request.title =
                "Keep a deliberately long pull request title compact across narrow workspace layouts"
                    .to_string();
            pull_request.head_ref =
                "test/verify-long-pull-request-header-layout-across-narrow-workspaces".to_string();
            pull_request.base_ref = "refactor/keep-stacked-pull-request-target-branches-readable-across-narrow-workspaces".into();
            pull_request.stack = Some(PullRequestStackMembership {
                number: 41,
                position: 2,
                size: 4,
                base_ref: "main".into(),
            });
            view.set_inbox_rows(vec![pull_request], cx);
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Diff);
            });
            view.pull_request_inbox.set_visible(false);
            cx.notify();
        });
        Root::new(view, window, cx)
    });
    let mut visual_context = VisualTestContext::from_window(window.into(), cx);
    visual_context.run_until_parked();
    let cx = &mut visual_context;

    cx.refresh().expect("test window should refresh");

    let header = cx
        .debug_bounds("pull-request-workspace-header")
        .expect("pull request header should render");
    let details = cx
        .debug_bounds("changed-files-sidebar")
        .expect("changed files should render on the diff tab");
    let changed_files_title = cx
        .debug_bounds("changed-files-title")
        .expect("changed files title should render");
    let panel = cx
        .debug_bounds("pull-request-panel")
        .expect("pull request panel should render");
    let tabs = cx
        .debug_bounds("pull-request-panel-tabs")
        .expect("pull request tabs should render");
    let metadata = cx
        .debug_bounds("pull-request-header-metadata")
        .expect("pull request metadata should render");

    assert_eq!(header.origin.x, details.origin.x);
    assert!(header.size.width > details.size.width);
    assert!(changed_files_title.size.width > px(80.));
    assert!(
        header.origin.x + header.size.width >= panel.origin.x + panel.size.width,
        "header should reach across the active panel"
    );
    assert!(
        // At this narrow width the actions beside the title squeeze the chips, which wrap.
        header.size.height < px(220.),
        "pull request header should stay compact, got {:?}",
        header.size.height
    );
    assert!(
        cx.debug_bounds("pull-request-header-metadata").is_some(),
        "the repository line should render above the title"
    );
    assert!(
        tabs.origin.y + tabs.size.height <= panel.origin.y,
        "tabs should render in the header above the active panel"
    );
    assert!(
        tabs.origin.y > metadata.origin.y + metadata.size.height,
        "tabs should sit under the repository line and title"
    );

    for viewport_width in [1012., 420.] {
        cx.simulate_resize(size(px(viewport_width), px(700.)));
        cx.refresh()
            .expect("header chips should render after resize");
        let metadata = cx.debug_bounds("pull-request-header-metadata").unwrap();
        let author = cx.debug_bounds("pull-request-author-chip").unwrap();
        let stack = cx.debug_bounds("pull-request-stack-badge").unwrap();
        let branches = cx.debug_bounds("pull-request-branch-chip").unwrap();
        assert_eq!(stack.size.height, author.size.height);
        assert_eq!(branches.size.height, author.size.height);
        assert!(branches.size.width < px(370.));
        assert!(branches.right() <= metadata.right());
    }
}

#[gpui::test]
async fn queued_pull_request_keeps_admin_bypass_in_the_actions_menu(cx: &mut TestAppContext) {
    use gpui::test::TestWindowExt;
    use harbor_domain::{MergeQueueState, ReviewDecision};

    let (entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let mut pull_request = pull_request();
            pull_request.review_decision = Some(ReviewDecision::Approved);
            pull_request.merge_capabilities.queue_state = MergeQueueState::Queued;
            pull_request.merge_capabilities.viewer_can_merge_as_admin = true;
            view.set_inbox_rows(vec![pull_request], cx);
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Diff);
            });
            view.pull_request_inbox.set_visible(false);
            cx.notify();
        });
        view
    });

    cx.refresh()
        .expect("queued pull request header should render");
    assert!(cx.debug_bounds("pull-request-merge-status").is_some());
    cx.update(|window, cx| {
        assert!(
            window
                .try_find("pull-request-merge-options-trigger")
                .is_none()
        );
        assert!(window.try_find("merge-pr-primary").is_none());
        window.click("pull-request-more-actions", cx);
        for _ in 0..3 {
            window.press("down", cx);
        }
        window.press("enter", cx);
    });
    entity.read_with(cx, |view, cx| {
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .merge_bypass_enabled
        )
    });
    cx.refresh().expect("bypass merge action should render");
    assert!(cx.debug_bounds("pull-request-merge-status").is_none());
    cx.update(|window, _| {
        assert!(window.try_find("merge-pr-primary").is_some());
    });
}

#[gpui::test]
async fn panel_tab_height_stays_stable_when_counts_load(cx: &mut TestAppContext) {
    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            view.set_inbox_rows(vec![pull_request()], cx);
            view.pull_request_inbox.set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Overview);
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    let initial_height = cx
        .debug_bounds("pull-request-panel-tabs")
        .expect("pull request tabs should render")
        .size
        .height;

    view_entity.update(cx, |view, cx| {
        view.update_inbox_row(0, |row| row.unresolved_threads = 1, cx);
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .apply_details_success();
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .reviews
                .apply_reviews_success();
        });
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_commits(vec![PullRequestCommit {
                    sha: "abc123".to_string(),
                    message: "Add stable tab count layout".to_string(),
                    author: "octocat".to_string(),
                    author_avatar_url: None,
                    authored_at: Some(test_time()),
                }]);
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.commits_load.succeed();
        });
        cx.notify();
    });
    cx.refresh()
        .expect("test window should refresh after counts load");
    assert!(cx.debug_bounds("commits-tab-count").is_some());
    let loaded_height = cx
        .debug_bounds("pull-request-panel-tabs")
        .expect("pull request tabs should remain rendered")
        .size
        .height;

    assert_eq!(initial_height, loaded_height);
}

#[gpui::test]
async fn changed_files_column_resizes_horizontally(cx: &mut TestAppContext) {
    let (_view, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            view.set_inbox_rows(vec![pull_request()], cx);
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Diff);
            });
            view.pull_request_inbox.set_visible(false);
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");

    let changed_files_before = cx
        .debug_bounds("changed-files-sidebar")
        .expect("changed files should render");
    let changed_files_splitter = point(
        changed_files_before.right(),
        changed_files_before.center().y,
    );
    let wider_changed_files_splitter = point(
        changed_files_splitter.x + px(80.0),
        changed_files_splitter.y,
    );
    cx.simulate_mouse_down(changed_files_splitter, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(
            changed_files_splitter.x + px(10.0),
            changed_files_splitter.y,
        ),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(
        wider_changed_files_splitter,
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        wider_changed_files_splitter,
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.refresh()
        .expect("test window should refresh after resizing changed files");

    let changed_files_after = cx
        .debug_bounds("changed-files-sidebar")
        .expect("changed files should remain rendered");
    assert!(
        changed_files_after.size.width > changed_files_before.size.width + px(60.0),
        "dragging the changed-files splitter should increase its width"
    );
}

#[gpui::test]
async fn non_diff_panel_uses_full_workspace_width(cx: &mut TestAppContext) {
    let (_view, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            view.set_inbox_rows(vec![pull_request()], cx);
            view.pull_request_inbox.set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Checks);
            });
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");

    let header = cx
        .debug_bounds("pull-request-workspace-header")
        .expect("pull request header should render");
    let panel = cx
        .debug_bounds("pull-request-panel")
        .expect("pull request panel should render");

    assert!(cx.debug_bounds("changed-files-sidebar").is_none());
    assert_eq!(header.origin.x, panel.origin.x);
    assert_eq!(header.size.width, panel.size.width);
}

#[gpui::test]
async fn fullscreen_repository_heading_keeps_left_inset(cx: &mut TestAppContext) {
    let (_view, cx) = open_workspace_window(cx, |window, cx| {
        window.toggle_fullscreen();
        let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
        view.update(cx, |view, cx| {
            view.auth.status = GitHubAuthStatus::SignedIn {
                login: Some("octocat".to_string()),
                source: GitHubAuthSource::GhCli,
            };
            view.set_configured_repository(RepoId::new("harbor", "harbor-fixtures"), cx);
            cx.notify();
        });
        view
    });

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();

    let bounds = cx
        .debug_bounds("repository-sidebar-heading")
        .expect("repository sidebar heading should render");
    assert!(
        bounds.origin.x >= px(8.),
        "fullscreen repository heading should keep a visible left inset"
    );
}

#[gpui::test]
async fn stack_popover_reveals_current_and_blocking_members(cx: &mut TestAppContext) {
    use gpui::test::TestWindowExt;
    use harbor_domain::{
        MergeQueueState, MergeState, PullRequestStack, PullRequestStackMembership,
    };
    let api = Arc::new(FakeGitHubApi::default());
    let _adjacent_detail = api.pending_detail();
    let _keyboard_detail = api.pending_detail();
    let _blocker_detail = api.pending_detail();
    let (entity, cx) = open_workspace_window(cx, |window, cx| {
        bind_keys(cx);
        let view = cx.new(|cx| AppView::new_with_github_api(api, window, cx));
        view.update(cx, |view, cx| {
            let members = (1..=100)
                .map(|number| {
                    let mut member = pull_request();
                    member.number = number;
                    member.stack = Some(PullRequestStackMembership {
                        number: 101,
                        position: number as usize,
                        size: 100,
                        base_ref: "main".into(),
                    });
                    member.merge_capabilities.queue_state = MergeQueueState::Enabled;
                    member.merge_capabilities.viewer_can_queue = true;
                    member.merge_state = Some(if number == 1 {
                        MergeState::Dirty
                    } else {
                        MergeState::Clean
                    });
                    member
                })
                .collect::<Vec<_>>();
            view.set_inbox_rows(vec![members[49].clone()], cx);
            view.pull_request_inbox.set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.stack = Some(Arc::new(PullRequestStack {
                    number: 101,
                    base_ref: "main".into(),
                    pull_requests: members,
                }));
            });
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.stack_load.succeed();
            });
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Overview);
            });
            cx.notify();
        });
        view
    });
    cx.refresh().expect("stack badge should render");
    let actions = cx.debug_bounds("pull-request-header-actions").unwrap();
    let merge = cx.debug_bounds("merge-pull-request-stack").unwrap();
    assert!(merge.origin.x >= actions.origin.x && merge.right() <= actions.right());
    assert_eq!(
        cx.update(|window, _| window.find("merge-pull-request-stack").disabled()),
        Some(true)
    );

    cx.update(|window, cx| window.click("pull-request-stack-badge", cx));
    cx.refresh().expect("stack popover should render");
    let content = cx
        .debug_bounds("pull-request-stack-content")
        .expect("native stack popover should be visible");
    assert!(
        content.size.height < px(800.),
        "100 stack members should render in a bounded virtual list"
    );
    assert!(content.size.width <= px(520.));
    assert!(cx.debug_bounds("stack-pr-row-50").is_some());
    assert!(cx.debug_bounds("stack-pr-row-1").is_none());
    assert_eq!(
        cx.update(|window, _| window.find_all("merge-pull-request-stack").len()),
        1
    );

    cx.update(|window, cx| window.click("stack-navigate-up", cx));
    entity.read_with(cx, |view, cx| {
        assert_eq!(view.selected_pull_request_number(), Some(51));
        assert!(view.detail.read(cx).is_overlay_open(DetailOverlay::Stack));
    });
    cx.update(|window, cx| window.press("shift-j", cx));
    entity.read_with(cx, |view, cx| {
        assert_eq!(view.selected_pull_request_number(), Some(50));
        assert!(view.detail.read(cx).is_overlay_open(DetailOverlay::Stack));
    });

    cx.update(|window, cx| window.click("stack-blocker", cx));
    cx.refresh()
        .expect("stack popover should keep the blocker in view");
    assert!(cx.debug_bounds("stack-pr-row-1").is_some());
    entity.read_with(cx, |view, cx| {
        assert_eq!(view.selected_pull_request_number(), Some(1));
        assert!(view.detail.read(cx).is_overlay_open(DetailOverlay::Stack));
    });
}

#[gpui::test]
async fn stack_rows_keep_titles_and_statuses_inside_the_popover(cx: &mut TestAppContext) {
    use harbor_domain::{MergeQueueState, PullRequestStack, PullRequestStackMembership};
    let (_entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let members = (1..=2).map(|number| {
                let mut member = pull_request();
                member.number = number;
                member.title = if number == 2 { "Replace ImmediateClock".into() } else { "Fix the Share map first-fix test flaking on loaded CI runners and retain determinism across all of the supported configurations".into() };
                member.head_ref = "fix/long-branch-name-that-must-truncate-without-moving-the-readiness-label".into();
                member.stack = Some(PullRequestStackMembership { number: 3, position: number as usize, size: 2, base_ref: "main".into() });
                member.merge_capabilities.queue_state = MergeQueueState::Enabled;
                member.checks_summary.failed = 1;
                member
            }).collect::<Vec<_>>();
            view.set_inbox_rows(vec![members[1].clone()], cx);
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.stack = Some(Arc::new(PullRequestStack { number: 3, base_ref: "main".into(), pull_requests: members }));
            });
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.stack_load.succeed();
            });
            view.update_detail(cx, |detail, cx| detail.open_overlay(DetailOverlay::Stack, cx));
            view.pull_request_inbox.set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Overview);
            });
            cx.notify();
        });
        view
    });
    for viewport_width in [900., 420.] {
        cx.simulate_resize(size(px(viewport_width), px(700.)));
        cx.refresh().expect("stack popover should render");
        let content = cx.debug_bounds("pull-request-stack-content").unwrap();
        let first = cx.debug_bounds("stack-pr-row-2").unwrap();
        let second = cx.debug_bounds("stack-pr-row-1").unwrap();
        let first_status = cx.debug_bounds("stack-pr-status-2").unwrap();
        let second_status = cx.debug_bounds("stack-pr-status-1").unwrap();
        let long_title = cx.debug_bounds("stack-pr-title-1").unwrap();
        assert_eq!(
            first.size.width, second.size.width,
            "stack row widths must not depend on their titles"
        );
        assert!(
            first.size.width >= content.size.width - px(20.),
            "selection must span the popover width: {first:?}, {content:?}"
        );
        assert_eq!(
            first_status.right(),
            second_status.right(),
            "readiness labels must align"
        );
        assert!(
            second_status.right() <= content.right() - px(8.),
            "readiness must stay inside the popover"
        );
        assert!(
            long_title.right() < second_status.origin.x,
            "long titles must truncate before readiness labels"
        );
        assert!(
            content.origin.x >= px(0.) && content.right() <= px(viewport_width),
            "stack popover must fit inside the window: {content:?}"
        );
    }
}

#[gpui::test]
async fn stack_rows_show_long_pull_request_numbers_in_full(cx: &mut TestAppContext) {
    use harbor_domain::PullRequestStack;
    let (_entity, cx) = open_workspace_window(cx, |window, cx| {
        window.set_rem_size(px(20.));
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            let mut member = pull_request();
            member.number = 12_345_678;
            member.stack = Some(PullRequestStackMembership {
                number: 12_345_678,
                position: 1,
                size: 1,
                base_ref: "main".into(),
            });
            view.set_inbox_rows(vec![member.clone()], cx);
            view.update_detail(cx, |detail, cx| {
                let selected = detail.selected_mut_for_test();
                selected.detail.stack = Some(Arc::new(PullRequestStack {
                    number: 12_345_678,
                    base_ref: "main".into(),
                    pull_requests: vec![member],
                }));
                selected.detail.stack_load.succeed();
                detail.open_overlay(DetailOverlay::Stack, cx);
                detail.set_active_tab_for_test(PanelTab::Overview);
            });
            view.pull_request_inbox.set_visible(false);
            cx.notify();
        });
        view
    });
    cx.refresh().expect("stack popover should render");

    let number = cx.debug_bounds("stack-pr-number-12345678").unwrap();
    assert!(
        number.size.width > px(44.) && number.size.height < px(30.),
        "#12345678 should show in full on one line, got {number:?}"
    );
}

#[gpui::test]
async fn clicking_the_commit_chip_copies_the_head_sha(cx: &mut TestAppContext) {
    let (entity, cx) = open_workspace_window(cx, |window, cx| {
        let view = cx
            .new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx));
        view.update(cx, |view, cx| {
            view.set_inbox_rows(vec![pull_request()], cx);
            view.pull_request_inbox.set_visible(false);
            cx.notify();
        });
        view
    });
    cx.refresh().expect("pull request header should render");

    let head_sha = entity.read_with(cx, |view, cx| {
        view.selected_pull_request(cx)
            .map(|pull_request| pull_request.head_sha.clone())
            .expect("selected pull request")
    });
    let chip = cx
        .debug_bounds("pull-request-commit-chip")
        .expect("commit chip should render");
    cx.simulate_click(chip.center(), Modifiers::none());

    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard text");
    assert_eq!(copied, head_sha);
    entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail.read(cx).header_copy_for_test().copied,
            Some(crate::pull_request_detail::HeaderCopyTarget::Commit)
        )
    });
}

#[gpui::test]
async fn long_diffs_scroll_horizontally_and_return_to_wrapping(cx: &mut TestAppContext) {
    use crate::{
        actions::{CloseSettings, OpenSettings, PanelTab},
        pull_request_detail::panels::diff_line_height,
        test_fixtures::{diff_file, pull_request},
        workspace::test_support::{FakeGitHubApi, open_workspace_window},
    };
    use gpui::test::TestWindowExt;
    use harbor_domain::FileStatus;
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx))
    });
    let patch = format!(
        "@@ -0,0 +1,10000 @@\n{}",
        format!("+{}\n", "long line ".repeat(40)).repeat(10_000)
    );
    let parsed = crate::diff::parse_unified_diff(&patch);
    let started = std::time::Instant::now();
    let width_task = view.update(cx, |view, cx| {
        view.set_inbox_rows(vec![pull_request()], cx);
        view.pull_request_inbox.set_visible(false);
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Diff);
        });
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.replace_diff_files(
                vec![diff_file("src/lib.rs", FileStatus::Added)],
                vec![Some(parsed)],
            );
        });
        assert!(view.preferences.value.wrap_diff_lines);
        view.preferences.value.wrap_diff_lines = false;
        view.sync_detail_context(cx);
        view.update_detail(cx, |detail, cx| {
            detail.sync_diff_list_items(cx);
        });
        cx.notify();
        view.update_detail(cx, |detail, _| {
            detail
                .diff_display_mut_for_test()
                .width_task
                .take()
                .expect("background width task")
        })
    });
    width_task.await;
    eprintln!(
        "10k-line horizontal diff preparation: {:?}",
        started.elapsed()
    );
    cx.refresh().expect("render horizontal diff");
    let viewport = cx
        .debug_bounds("diff-horizontal-viewport")
        .expect("diff viewport");
    view.read_with(cx, |view, cx| {
        assert!(
            view.detail
                .read(cx)
                .diff_display_for_test()
                .horizontal_scroll
                .max_offset()
                .x
                > px(0.0)
        )
    });
    for horizontal_delta in [0.0, -8.0] {
        cx.simulate_event(gpui::ScrollEvent {
            position: viewport.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(horizontal_delta), px(-120.0))),
            touch_phase: gpui::TouchPhase::Started,
            ..Default::default()
        });
        cx.refresh().expect("scroll vertically");
        view.read_with(cx, |view, cx| {
            assert!(
                view.detail
                    .read(cx)
                    .diff_list_state_for_test()
                    .logical_scroll_top()
                    .item_ix
                    > 0
            );
            assert_eq!(
                view.detail
                    .read(cx)
                    .diff_display_for_test()
                    .horizontal_scroll
                    .offset()
                    .x,
                px(0.0)
            );
        });
    }

    cx.simulate_event(gpui::ScrollEvent {
        position: viewport.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(-200.0), px(0.0))),
        touch_phase: gpui::TouchPhase::Started,
        ..Default::default()
    });
    cx.refresh().expect("scroll horizontal diff");
    view.read_with(cx, |view, cx| {
        assert!(
            view.detail
                .read(cx)
                .diff_display_for_test()
                .horizontal_scroll
                .offset()
                .x
                < px(0.0)
        )
    });
    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail
                .diff_list_state_for_test()
                .scroll_to(gpui::ListOffset {
                    item_ix: 500,
                    offset_in_item: px(0.0),
                });
        });
        cx.notify();
    });
    cx.refresh().expect("scroll to review position");
    view.update(cx, |view, cx| {
        view.update_preferences(|preferences| preferences.code_font_size = 18.0, cx)
    });
    cx.refresh().expect("resize code font");
    view.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail
                .read(cx)
                .diff_list_state_for_test()
                .logical_scroll_top()
                .item_ix,
            500
        )
    });

    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        view.update(cx, |view, cx| view.open_settings(&OpenSettings, window, cx));
    });
    cx.refresh().expect("render settings");
    let wrap_switch = cx.update(|window, _| window.find("settings-wrap-diff-lines"));
    assert_eq!(wrap_switch.checked(), Some(false));
    cx.simulate_click(wrap_switch.bounds().center(), Modifiers::none());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.close_settings(&CloseSettings, window, cx)
        });
    });
    cx.refresh().expect("render wrapped diff");
    view.read_with(cx, |view, cx| {
        assert!(view.preferences.value.wrap_diff_lines);
        assert_eq!(
            view.detail
                .read(cx)
                .diff_list_state_for_test()
                .logical_scroll_top()
                .item_ix,
            500
        );
        assert_eq!(
            view.detail
                .read(cx)
                .diff_display_for_test()
                .horizontal_scroll
                .offset()
                .x,
            px(0.0)
        );
        assert_eq!(
            view.detail
                .read(cx)
                .diff_display_for_test()
                .horizontal_scroll
                .max_offset()
                .x,
            px(0.0)
        );
        let line = view
            .detail
            .read(cx)
            .diff_list_state_for_test()
            .bounds_for_item(500)
            .expect("wrapped line");
        assert!(line.size.height > diff_line_height(view.preferences.value.code_font_size));
    });
}
