use crate::actions::PanelTab;
use crate::workspace::Overlay;
use std::sync::Arc;

use super::*;
use crate::gpui_component::{Root, WindowExt};
use crate::workspace::inbox::{inbox_mode_empty_message, inbox_mode_label};
use crate::{
    actions::{ClosePanel, ToggleRepositorySwitcher},
    test_fixtures::pull_request,
    workspace::test_support::{
        FakeGitHubApi, init_test_theme, init_workspace_service_test, init_workspace_with_inbox,
        open_workspace_window,
    },
};
use gpui::{AppContext, ScrollDelta, ScrollEvent, TestAppContext, point, px};
use harbor_domain::pull_request_signals::PullRequestInboxGroup;

/// Measures what one `cx.notify()` on `AppView` costs, since every panel shares its render
/// scope. Run with `--release` for meaningful numbers.
#[gpui::test]
#[ignore = "manual CPU benchmark: script/test -p harbor-ui --release benchmark_workspace_frame -- --ignored --nocapture"]
async fn benchmark_workspace_frame(cx: &mut TestAppContext) {
    use std::time::Instant;

    const FRAMES: u32 = 50;

    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| AppView::new_without_startup_tasks(window, cx))
    });

    view_entity.update(cx, |view, cx| {
        let repository = RepoId::new("harbor", "harbor-fixtures");
        view.auth.status = GitHubAuthStatus::SignedIn {
            login: Some("octocat".to_string()),
            source: GitHubAuthSource::GhCli,
        };
        view.set_configured_repository(repository, cx);
        view.set_inbox_rows(
            (1..=500)
                .map(|number| {
                    let mut pull_request = pull_request();
                    pull_request.number = number;
                    pull_request
                })
                .collect(),
            cx,
        );
        let patch = std::iter::once("@@ -1,200 +1,200 @@".to_string())
            .chain((0..200).map(|line| format!("+let value_{line} = compute({line});")))
            .collect::<Vec<_>>()
            .join("\n");
        let files = (0..300)
            .map(|index| {
                let mut file = crate::test_fixtures::diff_file(
                    &format!("src/module_{index}.rs"),
                    harbor_domain::FileStatus::Modified,
                );
                file.patch = Some(patch.clone());
                file
            })
            .collect::<Vec<_>>();
        let diffs = crate::diff::parse_files(&files);
        view.update_detail(cx, |detail, _| {
            detail
                .selected_mut_for_test()
                .detail
                .replace_diff_files(files, diffs);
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
        view.update_detail(cx, |detail, cx| {
            detail.sync_diff_list_items(cx);
        });
    });

    let frames = std::env::var("HARBOR_BENCH_FRAMES")
        .ok()
        .and_then(|frames| frames.parse().ok())
        .unwrap_or(FRAMES);
    for tab in [PanelTab::Overview, PanelTab::Diff, PanelTab::Checks] {
        view_entity.update(cx, |view, cx| {
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(tab);
            });
            cx.notify();
        });
        cx.refresh().expect("workspace should render");

        let started_at = Instant::now();
        for _ in 0..frames {
            view_entity.update(cx, |_, cx| cx.notify());
            cx.refresh().expect("workspace should render");
        }
        println!(
            "{tab:?}: {:?} per AppView frame",
            started_at.elapsed() / frames
        );
    }
}

#[test]
fn defaults_pull_request_inbox_to_open_mode() {
    assert_eq!(PullRequestInboxMode::default(), PullRequestInboxMode::Open);
    assert_eq!(inbox_mode_label(PullRequestInboxMode::Open), "All open");
    assert_eq!(inbox_mode_label(PullRequestInboxMode::Closed), "Closed");
    assert_eq!(inbox_mode_label(PullRequestInboxMode::Drafts), "Drafts");
    assert_eq!(
        inbox_mode_empty_message(PullRequestInboxMode::Closed),
        "No closed pull requests"
    );
}

#[gpui::test]
#[ignore = "manual CPU benchmark: cargo test -p harbor-ui benchmark_scroll_pull_request_inbox -- --ignored --nocapture"]
fn benchmark_scroll_pull_request_inbox(cx: &mut TestAppContext) {
    use std::{time::Duration, time::Instant};

    let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| AppView::new_without_startup_tasks(window, cx))
    });
    view_entity.update(cx, |view, cx| {
        let repository = RepoId::new("harbor", "harbor-fixtures");
        view.auth.status = GitHubAuthStatus::SignedIn {
            login: Some("octocat".to_string()),
            source: GitHubAuthSource::GhCli,
        };
        view.set_configured_repository(repository, cx);
        let mut reviews: Vec<_> = (1..=59)
            .map(|number| {
                let mut pull_request = pull_request();
                pull_request.number = number;
                pull_request.node_id = format!("fixture-pr-{number}");
                pull_request.author = format!("fixture-user-{number}");
                pull_request.title = format!(
                    "[BATS-{number}] Place the shipping address below the Save button on the account page"
                );
                pull_request.head_ref = format!("fix/BATS-{number}-account-page-shipping-address");
                pull_request.is_draft = number % 3 == 0;
                pull_request
            })
            .collect();
        let mut authored = reviews.split_off(10);
        let others = authored.split_off(24);
        view.pull_request_inbox.install_open_sections(
            harbor_github::OpenPullRequestSections {
                review_requested: harbor_github::PullRequestPage { pull_requests: reviews, total_count: Some(10), next_cursor: None },
                authored: harbor_github::PullRequestPage { pull_requests: authored, total_count: Some(24), next_cursor: None },
                others: harbor_github::PullRequestPage {
                    pull_requests: others, total_count: Some(60),
                    next_cursor: Some(harbor_github::PullRequestPageCursor::GraphQl("next".into())),
                },
            },
            Default::default(),
        );
        view.pull_request_inbox.show_open_sections(Default::default());
        let key = view.current_pull_request_inbox_key().unwrap();
        view.account
            .inbox_cache
            .mark_rows_enriched(&key, view.pull_request_inbox.rows());
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let viewport = cx.debug_bounds("pull-request-inbox-list").unwrap();

    let frames = std::env::var("HARBOR_BENCH_FRAMES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|frames| *frames > 0)
        .unwrap_or(1_000);
    let scroll = |frame, cx: &mut gpui::VisualTestContext| {
        let delta = if frame % 100 < 50 { -24. } else { 24. };
        cx.simulate_event(ScrollEvent {
            position: viewport.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
    };
    scroll(0, cx);
    view_entity.read_with(cx, |view, _| {
        assert!(view.inbox_ui.list_scroll.0.borrow().base_handle.offset().y < px(0.));
    });
    for frame in 0..100 {
        scroll(frame, cx);
    }

    for (label, refreshing) in [
        ("scroll", false),
        ("refresh", true),
        ("refresh and scroll", true),
    ] {
        view_entity.update(cx, |view, cx| {
            if refreshing {
                view.pull_request_inbox.start_loading();
            }
            cx.notify();
        });
        let mut samples = Vec::with_capacity(frames);
        for frame in 0..frames {
            let start = Instant::now();
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            if label != "refresh" {
                scroll(frame, cx);
            }
            samples.push(start.elapsed());
        }
        samples.sort_unstable();
        println!(
            "{label}, {frames} frames: mean {:?}, p50 {:?}, p95 {:?}, p99 {:?}",
            samples.iter().sum::<Duration>() / frames as u32,
            samples[frames / 2],
            samples[frames * 95 / 100],
            samples[frames * 99 / 100]
        );
    }
}

#[gpui::test]
async fn initial_panel_loads_use_skeleton_rows(cx: &mut TestAppContext) {
    init_test_theme(cx);

    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
        view_entity = Some(view.clone());
        view.update(cx, |view, cx| {
            let repository = RepoId::new("harbor", "harbor-fixtures");
            view.auth.status = GitHubAuthStatus::SignedIn {
                login: Some("octocat".to_string()),
                source: GitHubAuthSource::GhCli,
            };
            view.set_configured_repository(repository.clone(), cx);
            view.repository_actions.reset_for_repository(repository);
            view.repository_actions.workflows_load.start();
            view.repository_actions.runs_load.start();
            view.set_inbox_rows(vec![pull_request()], cx);
            view.show_open_pull_request(cx);
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.files_load.start();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.checks_load.start();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.commits_load.start();
            });
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.workflows_load.start();
            });
            view.update_detail(cx, |detail, cx| {
                detail
                    .ensure_workflow_log_view(cx)
                    .unwrap()
                    .update(cx, |logs, cx| {
                        logs.state.start_loading();
                        cx.notify();
                    });
            });
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().reviews.start_reviews_load();
            });
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Diff);
            });
            cx.notify();
        });
        Root::new(view, window, cx)
    });
    let view_entity = view_entity.expect("test AppView should be created");

    cx.refresh().expect("diff loading state should render");
    assert!(cx.debug_bounds("diff-loading-skeleton").is_some());
    assert!(cx.debug_bounds("changed-files-loading-skeleton").is_some());

    for (tab, selector) in [
        (PanelTab::Checks, "checks-loading-skeleton"),
        (PanelTab::Commits, "commits-loading-skeleton"),
        (PanelTab::Logs, "logs-loading"),
    ] {
        view_entity.update(cx, |view, cx| {
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(tab);
            });
            cx.notify();
        });
        cx.refresh().expect("panel loading state should render");
        assert!(
            cx.debug_bounds(selector).is_some(),
            "{selector} should render on the {tab:?} tab"
        );
    }

    view_entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Actions);
        });
        cx.notify();
    });
    cx.refresh().expect("Actions loading state should render");
    assert!(
        cx.debug_bounds("pull-request-workflow-runs-loading-skeleton")
            .is_some()
    );

    view_entity.update(cx, |view, cx| {
        view.show_list();
        view.main_view = MainView::Actions;
        cx.notify();
    });
    cx.refresh()
        .expect("repository Actions loading state should render");
    assert!(
        cx.debug_bounds("workflow-sidebar-loading-skeleton")
            .is_some()
    );
    assert!(cx.debug_bounds("workflow-runs-loading-skeleton").is_some());
}

#[gpui::test]
async fn repository_switcher_starts_closed(cx: &mut TestAppContext) {
    init_test_theme(cx);

    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
        view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    view_entity
        .expect("test AppView should be created")
        .read_with(cx, |view, _| {
            assert!(!view.is_overlay_open(Overlay::RepositorySwitcher));
        });
}

#[gpui::test]
async fn app_view_starts_before_storage_is_ready(cx: &mut TestAppContext) {
    init_test_theme(cx);

    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new(Arc::new(FakeGitHubApi::default()), window, cx));
        view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    view_entity
        .expect("test AppView should be created")
        .read_with(cx, |view, _| {
            assert!(view.storage().is_none());
            assert!(view.repository_state.error().is_none());
            assert!(view.repository_state.is_loading());
        });

    cx.refresh()
        .expect("workspace should render before storage is ready");
    assert!(cx.debug_bounds("pull-request-inbox-loading").is_some());
    assert!(cx.debug_bounds("repository-sidebar").is_some());
}

#[gpui::test]
async fn repository_switcher_does_not_open_while_auth_gate_is_visible(cx: &mut TestAppContext) {
    init_test_theme(cx);

    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
        view.update(cx, |view, cx| {
            view.auth.status = GitHubAuthStatus::SignedOut;
            view.toggle_repository_switcher(&ToggleRepositorySwitcher, window, cx);
            assert!(!view.is_overlay_open(Overlay::RepositorySwitcher));
        });
        view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    view_entity
        .expect("test AppView should be created")
        .read_with(cx, |view, _| {
            assert!(!view.is_overlay_open(Overlay::RepositorySwitcher));
        });
}

#[gpui::test]
async fn workflow_output_scrolls_both_axes_and_stays_visible_during_refresh(
    cx: &mut TestAppContext,
) {
    init_test_theme(cx);
    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new_without_startup_tasks(window, cx));
        view_entity = Some(view.clone());
        view.update(cx, |view, cx| {
            view.auth.status = GitHubAuthStatus::SignedIn {
                login: Some("octocat".into()),
                source: GitHubAuthSource::GhCli,
            };
            view.set_inbox_rows(vec![pull_request()], cx);
            view.show_open_pull_request(cx);
            view.update_detail(cx, |detail, _| {
                detail
                    .selected_mut_for_test()
                    .detail
                    .replace_workflow_runs(vec![crate::test_fixtures::workflow_run()]);
            });
            let output = format!(
                "short\n{}",
                format!("{}\n", "wide output ".repeat(100)).repeat(500)
            );
            let mut chunk = harbor_logs::parse_workflow_log(42, &output);
            chunk.run_attempt = Some(1);
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.log_chunk = Some(Arc::new(chunk));
            });
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Logs);
            });
            view.update_detail(cx, |detail, cx| {
                detail.ensure_workflow_log_view(cx);
            });
        });
        Root::new(view, window, cx)
    });
    let view = view_entity.unwrap();
    cx.run_until_parked();
    cx.refresh().unwrap();
    let viewport = cx
        .debug_bounds("workflow-log-viewport")
        .expect("log viewport is visible");
    assert!(viewport.size.height > px(0.));
    view.read_with(cx, |view, cx| {
        let scroll = &view
            .detail
            .read(cx)
            .workflow_log_panel_for_test()
            .view
            .as_ref()
            .unwrap()
            .read(cx)
            .state
            .list_scroll
            .0
            .borrow()
            .base_handle;
        assert!(
            scroll.max_offset().x > px(0.),
            "long lines must contribute to scroll width"
        );
        assert!(
            scroll.max_offset().y > px(0.),
            "output must have a bounded viewport"
        );
    });
    cx.simulate_event(ScrollEvent {
        position: viewport.center(),
        delta: ScrollDelta::Pixels(point(px(-400.), px(0.))),
        ..Default::default()
    });
    cx.refresh().unwrap();
    cx.simulate_event(ScrollEvent {
        position: viewport.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
        ..Default::default()
    });
    cx.refresh().unwrap();
    let offset = view.read_with(cx, |view, cx| {
        view.detail
            .read(cx)
            .workflow_log_panel_for_test()
            .view
            .as_ref()
            .unwrap()
            .read(cx)
            .state
            .list_scroll
            .0
            .borrow()
            .base_handle
            .offset()
    });
    assert!(offset.x < px(0.), "horizontal wheel input scrolls output");
    assert!(offset.y < px(0.), "vertical wheel input scrolls output");
    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail
                .ensure_workflow_log_view(cx)
                .unwrap()
                .update(cx, |logs, cx| {
                    logs.state.start_loading();
                    cx.notify();
                });
        });
        cx.notify();
    });
    cx.refresh().unwrap();
    assert_eq!(cx.debug_bounds("workflow-log-viewport"), Some(viewport));
    view.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .as_ref()
                .unwrap()
                .read(cx)
                .state
                .list_scroll
                .0
                .borrow()
                .base_handle
                .offset(),
            offset
        );
        assert_eq!(
            view.detail
                .read(cx)
                .workflow_log_panel_for_test()
                .view
                .as_ref()
                .unwrap()
                .read(cx)
                .state
                .visible_lines
                .len(),
            501
        );
    });
    assert!(cx.debug_bounds("logs-loading").is_none());
}

#[gpui::test]
async fn opening_the_review_dialog_closes_workspace_popovers(cx: &mut TestAppContext) {
    let (view, cx) =
        init_workspace_with_inbox(cx, Arc::new(FakeGitHubApi::default()), vec![pull_request()]);
    view.update(cx, |view, cx| view.open_overlay(Overlay::InboxFilters, cx));

    cx.update(|window, cx| {
        let detail = view.read(cx).detail.clone();
        detail.update(cx, |detail, cx| {
            detail.open_approve_comment_dialog(
                &crate::actions::OpenApproveCommentDialog,
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();

    assert!(!view.read_with(cx, |view, _| view.is_overlay_open(Overlay::InboxFilters)));
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui::test]
async fn filter_menu_arrows_move_the_highlight_and_enter_toggles_it(cx: &mut TestAppContext) {
    use gpui::test::TestWindowExt;
    use harbor_domain::pull_request_filters::PullRequestFilterMenuRow;

    let (view, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| AppView::new_without_startup_tasks(window, cx))
    });
    view.update(cx, |view, cx| {
        let first = pull_request();
        let mut second = first.clone();
        second.number += 1;
        second.author = "hubot".to_string();
        view.auth.status = GitHubAuthStatus::SignedIn {
            login: Some("octocat".to_string()),
            source: GitHubAuthSource::GhCli,
        };
        view.set_configured_repository(first.repo.clone(), cx);
        view.set_inbox_rows(vec![first, second], cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.click("filter-pull-request-inbox", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("pull-request-filter-menu").is_some());
    let second_option = view.read_with(cx, |view, cx| {
        view.pull_request_filter_menu_rows(cx)
            .iter()
            .filter_map(PullRequestFilterMenuRow::option)
            .nth(1)
            .cloned()
            .expect("the menu should list both authors")
    });

    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert_eq!(view.inbox_ui.filter_selection, 1);
        assert!(
            view.inbox_ui
                .filters
                .selected(second_option.facet, &second_option.value)
        );
        assert_eq!(view.pull_request_filter_count(), 1);
    });
}

#[gpui::test]
async fn command_palette_runs_the_confirmed_workspace_action(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::actions::bind_keys(cx);
        cx.new(|cx| {
            let mut view = AppView::new_without_startup_tasks(window, cx);
            view.set_inbox_rows(vec![pull_request()], cx);
            view
        })
    });
    cx.run_until_parked();

    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.is_overlay_open(Overlay::CommandPalette)));
    assert!(cx.debug_bounds("command-palette").is_some());

    cx.simulate_input("go to checks");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert!(!view.read_with(cx, |view, _| view.is_overlay_open(Overlay::CommandPalette)));
    view.read_with(cx, |view, cx| {
        assert_eq!(view.detail.read(cx).active_tab(), PanelTab::Checks)
    });
}

#[gpui::test]
async fn approving_from_the_command_palette_asks_first(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::actions::bind_keys(cx);
        cx.new(|cx| {
            let mut view = AppView::new_with_github_api(api.clone(), window, cx);
            view.set_inbox_rows(vec![pull_request()], cx);
            view
        })
    });
    cx.run_until_parked();

    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.is_overlay_open(Overlay::CommandPalette)));
    cx.simulate_input("approve");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(api.mutations().is_empty());
}

#[gpui::test]
async fn escape_closes_the_command_palette_and_pull_request_search(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::actions::bind_keys(cx);
        cx.new(|cx| {
            let mut view = AppView::new_without_startup_tasks(window, cx);
            view.auth.status = GitHubAuthStatus::SignedIn {
                login: Some("octocat".to_string()),
                source: GitHubAuthSource::GhCli,
            };
            view.set_configured_repository(pull_request().repo, cx);
            view.set_inbox_rows(vec![pull_request()], cx);
            view
        })
    });
    cx.run_until_parked();

    for (shortcut, overlay) in [
        ("cmd-p", Overlay::PullRequestSearch),
        ("cmd-k", Overlay::CommandPalette),
    ] {
        for query in ["", "review"] {
            cx.simulate_keystrokes(shortcut);
            cx.run_until_parked();
            assert!(view.read_with(cx, |view, _| view.is_overlay_open(overlay)));

            cx.simulate_input(query);
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(
                !view.read_with(cx, |view, _| view.is_overlay_open(overlay)),
                "escape should close {shortcut} with query {query:?}"
            );
        }
    }
}

#[gpui::test]
async fn reported_errors_show_one_toast_per_message(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| AppView::new_without_startup_tasks(window, cx))
    });
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        view.report_error("Failed to open repository", cx);
        view.report_error("Failed to open repository", cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert_eq!(view.status, "Failed to open repository")
    });
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
}

#[gpui::test]
async fn workspace_actions_stay_available_after_focused_element_unmounts(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| AppView::new_without_startup_tasks(window, cx))
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.auth.status = GitHubAuthStatus::SignedIn {
                login: Some("octocat".to_string()),
                source: GitHubAuthSource::GhCli,
            };
            view.open_overlay(Overlay::RepositorySwitcher, cx);
            view.repository_state
                .repository_search_input
                .update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        })
    });
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        view.close_overlay(Overlay::RepositorySwitcher);
        cx.notify();
    });
    cx.run_until_parked();

    cx.update(|window, cx| {
        assert!(
            window.is_action_available(&crate::actions::OpenSettings, cx),
            "menu and keyboard actions should still reach the workspace"
        );
    });
}

#[gpui::test]
fn inbox_groups_rows_and_opens_pull_requests_list_first(cx: &mut TestAppContext) {
    cx.update(crate::gpui_component::init);
    let (view, cx) = cx.add_window_view(AppView::new_without_startup_tasks);

    view.update(cx, |view, cx| {
        let in_review = pull_request();
        let mut failing = pull_request();
        failing.number = 2;
        failing.checks_summary.failed = 1;
        view.set_inbox_rows(vec![in_review, failing], cx);
        view.show_list();

        assert_eq!(
            view.pull_request_inbox_list_rows(),
            [
                PullRequestInboxListRow::Group(PullRequestInboxGroup::FailingChecks, 1),
                PullRequestInboxListRow::PullRequest(1),
                PullRequestInboxListRow::Group(PullRequestInboxGroup::ReadyToMerge, 1),
                PullRequestInboxListRow::PullRequest(0),
            ]
        );
        assert_eq!(view.visible_pull_request_indices(), [1, 0]);
    });

    view.update(cx, |view, cx| view.open_pull_request(1, cx));
    view.read_with(cx, |view, _| {
        assert_eq!(view.selected_pull_request_index(), Some(1));
        assert!(!view.pull_request_inbox.is_visible());
    });

    view.update_in(cx, |view, window, cx| {
        view.close_panel(&ClosePanel, window, cx)
    });
    view.read_with(cx, |view, _| {
        assert!(view.pull_request_inbox.is_visible());
        assert_eq!(view.selected_pull_request_index(), Some(1));
    });
}

#[gpui::test]
async fn status_messages_leave_on_their_own_but_progress_stays(cx: &mut TestAppContext) {
    let (view_entity, cx) = init_workspace_service_test(cx, Arc::new(FakeGitHubApi::default()));

    view_entity.update(cx, |view, cx| view.set_status("Copied link", cx));
    cx.executor().advance_clock(STATUS_DURATION / 2);
    view_entity.update(cx, |view, cx| view.set_status("Copied branch", cx));
    cx.executor().advance_clock(STATUS_DURATION / 2);
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| assert_eq!(view.status, "Copied branch"));

    cx.executor().advance_clock(STATUS_DURATION);
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| assert_eq!(view.status, ""));

    view_entity.update(cx, |view, cx| {
        view.set_status("Copied link", cx);
        view.set_progress_status("Preparing PR #7 worktree", cx);
    });
    cx.executor().advance_clock(STATUS_DURATION * 2);
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.status, "Preparing PR #7 worktree");
    });
}
