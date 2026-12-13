use std::sync::Arc;

use gpui::{AppContext, TestAppContext, px, size, test::TestWindowExt};
use harbor_domain::{
    MergeMethod, MergeQueueState, MergeState, PullRequestStack, PullRequestStackMembership,
    StackMergeAction, StackMergeOutcome,
};
use harbor_github::{OpenPullRequestSections, PullRequestPage};

use super::{github_error, init_workspace_service_test, init_workspace_with_inbox};
use crate::{
    actions::{PanelTab, SelectStackDown, SelectStackUp},
    pull_request_detail::PullRequestAction,
    test_fixtures::pull_request,
    workspace::{
        AppView,
        test_support::{FakeGitHubApi, open_workspace_window},
    },
};

fn stack() -> PullRequestStack {
    let mut bottom = pull_request();
    bottom.number = 7;
    bottom.merge_state = Some(MergeState::Clean);
    bottom.merge_capabilities.queue_state = MergeQueueState::Enabled;
    bottom.merge_capabilities.viewer_can_queue = true;
    bottom.stack = Some(PullRequestStackMembership {
        number: 9,
        position: 1,
        size: 2,
        base_ref: "main".into(),
    });
    let mut top = bottom.clone();
    top.number = 8;
    top.stack.as_mut().unwrap().position = 2;
    PullRequestStack {
        number: 9,
        base_ref: "main".into(),
        pull_requests: vec![bottom, top],
    }
}

#[gpui::test]
async fn metadata_loads_native_stack_and_navigation_can_open_a_member_outside_the_inbox(
    cx: &mut TestAppContext,
) {
    let stack = stack();
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_detail(Ok(stack.pull_requests[1].clone()));
    api.push_stack(Ok(stack.clone()));
    let (entity, cx) =
        init_workspace_with_inbox(cx, api.clone(), vec![stack.pull_requests[1].clone()]);
    entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.refresh_selected_pull_request_metadata_only(cx);
        });
    });
    cx.run_until_parked();
    entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .stack
                .as_deref(),
            Some(&stack)
        );
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .stack_load
                .is_loaded()
        );
        assert!(
            view.detail
                .read(cx)
                .pull_request_action_request(PullRequestAction::MergeWhenReady)
                .unwrap_err()
                .contains("stack")
        );
    });
    api.push_pull_request_detail(Ok(stack.pull_requests[0].clone()));
    api.push_stack(Ok(stack.clone()));
    entity.update_in(cx, |view, window, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.select_stack_down(&SelectStackDown, window, cx);
        });
    });
    cx.run_until_parked();
    entity.read_with(cx, |view, cx| {
        assert_eq!(view.selected_pull_request(cx).unwrap().number, 7);
        assert_eq!(view.pull_request_inbox.pull_requests.len(), 1);
        assert_eq!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .stack
                .as_deref(),
            Some(&stack)
        );
    });
    entity.update_in(cx, |view, window, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.select_stack_up(&SelectStackUp, window, cx);
        });
    });
    entity.read_with(cx, |view, cx| {
        assert_eq!(view.selected_pull_request(cx).unwrap().number, 8)
    });
}

#[gpui::test]
async fn stack_load_results_do_not_leak_to_another_selection(cx: &mut TestAppContext) {
    let stack = stack();
    let api = Arc::new(FakeGitHubApi::default());
    let pending = api.pending_stack();
    let (entity, cx) = init_workspace_with_inbox(
        cx,
        api,
        vec![stack.pull_requests[1].clone(), pull_request()],
    );
    entity.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.load_selected_pull_request_stack(cx);
        });
    });
    cx.run_until_parked();
    entity.update(cx, |view, cx| {
        view.select_pull_request(1, cx);
    });
    cx.run_until_parked();
    assert!(pending.send(Ok(stack)).is_err());
    entity.read_with(cx, |view, cx| {
        assert!(
            view.detail
                .read(cx)
                .selected_for_test()
                .detail
                .stack
                .is_none()
        )
    });
}

#[gpui::test]
async fn stack_header_action_submits_the_whole_stack_and_displays_the_result(
    cx: &mut TestAppContext,
) {
    for (action, result, label) in [
        (
            StackMergeAction::Enqueue,
            Ok(StackMergeOutcome::Enqueued),
            "Queue stack (2 PRs)",
        ),
        (
            StackMergeAction::Enqueue,
            Err(github_error("requires approval")),
            "Queue stack (2 PRs)",
        ),
        (
            StackMergeAction::Merge(MergeMethod::Squash),
            Ok(StackMergeOutcome::Merged),
            "Squash and merge stack (2 PRs)",
        ),
    ] {
        let api = Arc::new(FakeGitHubApi::default());
        let should_fail = result.is_err();
        let mut stack = stack();
        if matches!(action, StackMergeAction::Merge(_)) {
            for member in &mut stack.pull_requests {
                member.merge_capabilities.queue_state = MergeQueueState::Disabled;
            }
        }
        let expected_repository = stack.pull_requests[0].repo.clone();
        let expected_head_sha = stack.pull_requests[1].head_sha.clone();
        api.push_stack_merge(result);
        api.push_pull_request_detail(Ok(stack.pull_requests[0].clone()));
        let pending_stack = api.pending_stack();
        let (entity, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx));
            view.update(cx, |view, cx| {
                view.set_inbox_rows(vec![stack.pull_requests[0].clone()], cx);
                view.pull_request_inbox.set_visible(false);
                view.update_detail(cx, |detail, cx| {
                    detail.set_active_tab_for_test(PanelTab::Diff);
                    detail.refresh_selected_pull_request_metadata_only(cx);
                });
            });
            view
        });
        cx.run_until_parked();
        cx.refresh().unwrap();
        assert!(cx.debug_bounds("pull-request-merge-status").is_some());
        assert!(cx.debug_bounds("merge-pull-request-stack").is_none());

        pending_stack.send(Ok(stack)).unwrap();
        cx.run_until_parked();
        cx.simulate_resize(size(px(420.), px(700.)));
        cx.refresh().unwrap();
        for _ in 0..2 {
            cx.update(|window, cx| window.click("pull-request-stack-badge", cx));
            cx.refresh().unwrap();
            assert!(cx.debug_bounds("pull-request-stack-content").is_some());
            cx.update(|window, cx| {
                assert_ne!(
                    window.find("merge-pull-request-stack").disabled(),
                    Some(true)
                );
                window.click("close-pull-request-stack", cx);
            });
        }
        cx.run_until_parked();
        assert_eq!(
            api.calls()
                .iter()
                .filter(|call| *call == "get_pull_request_stack")
                .count(),
            1
        );
        assert!(cx.debug_bounds("pull-request-stack-content").is_none());
        cx.update(|window, cx| {
            let button = window.find("merge-pull-request-stack");
            assert_eq!(button.label(), Some(label));
            assert!(button.bounds().right() <= px(420.));
            window.click("merge-pull-request-stack", cx);
        });
        cx.run_until_parked();
        cx.refresh().unwrap();
        assert_eq!(
            cx.debug_bounds("pull-request-merge-status").is_some(),
            !should_fail
        );
        assert!(
            api.calls()
                .contains(&"merge_pull_request_stack".to_string())
        );
        assert!(
            !api.calls()
                .contains(&"merge_pull_request_when_ready".to_string())
        );
        assert_eq!(
            api.stack_merge_requests(),
            vec![(expected_repository, 8, expected_head_sha, action)]
        );
        entity.read_with(cx, |view, cx| {
            assert!(
                !view
                    .detail
                    .read(cx)
                    .action_runtime_for_test()
                    .pull_request_action_running()
            );
            assert_eq!(
                view.error_log
                    .entries()
                    .any(|entry| entry.message.contains("requires approval")),
                should_fail
            );
        });
    }
}

#[gpui::test]
async fn stack_queue_status_appears_in_the_inbox_and_updates_on_refresh(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let stack = Arc::new(stack());
    let mut standalone = pull_request();
    standalone.number = 10;
    let mut rows = stack.pull_requests.clone();
    rows.push(standalone);
    api.push_stack_merge(Ok(StackMergeOutcome::Enqueued));
    api.push_pull_request_detail(Ok(rows[0].clone()));
    let _stack_refresh = api.pending_stack();
    let inbox_refresh = api.pending_open_pull_request_sections();
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::bind_keys(cx);
        let view = cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx));
        view.update(cx, |view, cx| {
            view.set_configured_repository(rows[0].repo.clone(), cx);
            view.set_inbox_rows(rows.clone(), cx);
            view.update_detail(cx, |detail, _| {
                detail.selected_mut_for_test().detail.stack = Some(stack);
                detail.selected_mut_for_test().detail.stack_load.succeed();
            });
        });
        view
    });
    cx.refresh().unwrap();
    assert!(cx.debug_bounds("pr-queued-7").is_none());
    assert!(cx.debug_bounds("pr-queued-8").is_none());

    view.update(cx, |view, cx| {
        view.pull_request_inbox.set_visible(false);
        view.update_detail(cx, |detail, _| {
            detail.set_active_tab_for_test(PanelTab::Diff)
        });
    });
    cx.refresh().unwrap();
    cx.update(|window, cx| window.click("merge-pull-request-stack", cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.refresh().unwrap();
    assert!(cx.debug_bounds("pr-queued-7").is_some());
    assert!(cx.debug_bounds("pr-queued-8").is_some());
    assert!(cx.debug_bounds("pr-queued-10").is_none());

    for member in &mut rows[..2] {
        member.merge_capabilities.queue_state = MergeQueueState::Queued;
    }
    inbox_refresh
        .send(Ok(OpenPullRequestSections {
            others: PullRequestPage {
                pull_requests: rows.clone(),
                total_count: Some(rows.len()),
                next_cursor: None,
            },
            ..Default::default()
        }))
        .unwrap();
    cx.run_until_parked();
    cx.refresh().unwrap();
    assert!(cx.debug_bounds("pr-queued-7").is_some());
    assert!(cx.debug_bounds("pr-queued-8").is_some());

    rows[1].merge_capabilities.queue_state = MergeQueueState::Enabled;
    rows[2].merge_capabilities.queue_state = MergeQueueState::Queued;
    api.push_open_pull_requests(Ok(rows));
    cx.simulate_keystrokes("cmd-r");
    cx.run_until_parked();
    cx.refresh().unwrap();
    assert_eq!(api.open_inbox_requests().len(), 2);
    assert!(cx.debug_bounds("pr-queued-7").is_some());
    assert!(cx.debug_bounds("pr-queued-8").is_none());
    assert!(cx.debug_bounds("pr-queued-10").is_some());
}

#[gpui::test]
async fn header_removes_queued_pull_requests_and_stacks(cx: &mut TestAppContext) {
    for stacked in [false, true] {
        let api = Arc::new(FakeGitHubApi::default());
        let mut stack = stack();
        stack.pull_requests[0].node_id = "bottom-node".into();
        stack.pull_requests[1].node_id = "top-node".into();
        for member in &mut stack.pull_requests {
            member.merge_capabilities.queue_state = MergeQueueState::Queued;
        }
        let mut selected = stack.pull_requests[1].clone();
        let rows = if stacked {
            vec![selected.clone(), stack.pull_requests[0].clone()]
        } else {
            selected.stack = None;
            vec![selected.clone()]
        };
        api.push_dequeue_pull_request(Err(github_error("requires write access")));
        api.push_dequeue_pull_request(Ok(()));
        let stack_refresh = stacked.then(|| api.pending_stack());
        let inbox_refresh = api.pending_open_pull_request_sections();
        let (view, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx));
            view.update(cx, |view, cx| {
                view.set_configured_repository(selected.repo.clone(), cx);
                view.set_inbox_rows(rows, cx);
                view.pull_request_inbox.set_visible(false);
                view.update_detail(cx, |detail, _| {
                    detail.set_active_tab_for_test(PanelTab::Diff);
                    if stacked {
                        detail.selected_mut_for_test().detail.stack = Some(Arc::new(stack.clone()));
                        detail.selected_mut_for_test().detail.stack_load.succeed();
                    }
                });
            });
            view
        });
        cx.refresh().unwrap();
        assert!(cx.debug_bounds("pull-request-merge-status").is_some());

        for should_fail in [true, false] {
            cx.update(|window, cx| {
                assert_eq!(
                    window.find("pull-request-merge-queue").label(),
                    Some("Queued to merge")
                );
                window.click("pull-request-merge-queue", cx);
            });
            assert_eq!(api.mutations().len(), usize::from(!should_fail));
            cx.update(|window, cx| {
                window.press("down", cx);
                window.press("enter", cx);
            });
            cx.run_until_parked();
            cx.refresh().unwrap();
            assert_eq!(
                cx.debug_bounds("pull-request-merge-status").is_some(),
                should_fail || stacked
            );
            if should_fail {
                view.read_with(cx, |view, _| {
                    assert!(
                        view.error_log
                            .entries()
                            .any(|entry| entry.message.contains("requires write access"))
                    );
                });
            }
        }

        let target = if stacked { "bottom-node" } else { "top-node" };
        assert_eq!(
            api.mutations(),
            vec![format!("dequeue_pull_request{target:?}"); 2]
        );
        view.read_with(cx, |view, _| {
            assert!(
                view.pull_request_inbox
                    .pull_requests
                    .iter()
                    .all(|member| member.merge_capabilities.queue_state != MergeQueueState::Queued)
            );
        });
        assert_eq!(api.open_inbox_requests().len(), 1);
        if let Some(stack_refresh) = stack_refresh {
            for member in &mut stack.pull_requests {
                member.merge_capabilities.queue_state = MergeQueueState::Enabled;
            }
            stack_refresh.send(Ok(stack)).unwrap();
            cx.run_until_parked();
            cx.refresh().unwrap();
            cx.update(|window, _| {
                assert_eq!(
                    window.find("merge-pull-request-stack").label(),
                    Some("Queue stack (2 PRs)")
                );
            });
        }
        drop(inbox_refresh);
    }
}

#[gpui::test]
async fn draft_actions_update_only_the_selected_pull_request(cx: &mut TestAppContext) {
    for stacked in [false, true] {
        let api = Arc::new(FakeGitHubApi::default());
        let mut stack = stack();
        for member in &mut stack.pull_requests {
            member.is_draft = true;
        }
        let mut draft = stack.pull_requests[0].clone();
        if !stacked {
            draft.stack = None;
        }
        let declined = api.pending_set_pull_request_draft();
        let accepted = api.pending_set_pull_request_draft();
        let converted = api.pending_set_pull_request_draft();
        let stale_metadata = api.pending_detail();
        let _updated_metadata = api.pending_detail();
        let _draft_metadata = api.pending_detail();
        let stack_refresh = stacked.then(|| api.pending_stack());
        let _draft_stack_refresh = stacked.then(|| api.pending_stack());
        let _inbox_refresh = api.pending_open_pull_request_sections();
        let _draft_inbox_refresh = api.pending_open_pull_request_sections();
        let (view, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx));
            view.update(cx, |view, cx| {
                view.set_configured_repository(draft.repo.clone(), cx);
                view.set_inbox_rows(vec![draft.clone(), stack.pull_requests[1].clone()], cx);
                view.pull_request_inbox.set_visible(false);
                view.update_detail(cx, |detail, cx| {
                    detail.set_active_tab_for_test(PanelTab::Diff);
                    if stacked {
                        detail.selected_mut_for_test().detail.stack = Some(Arc::new(stack.clone()));
                        detail.selected_mut_for_test().detail.stack_load.succeed();
                    }
                    detail.refresh_selected_pull_request_metadata_only(cx);
                });
            });
            view
        });
        cx.refresh().unwrap();

        cx.update(|window, cx| {
            assert_eq!(
                window.find("mark-ready-for-review").label(),
                Some("Ready for review")
            );
            window.click("mark-ready-for-review", cx);
        });
        cx.run_until_parked();
        cx.refresh().unwrap();
        cx.update(|window, _| {
            assert_eq!(window.find("mark-ready-for-review").disabled(), Some(true));
        });
        declined
            .send(Err(github_error("requires write access")))
            .unwrap();
        cx.run_until_parked();
        cx.refresh().unwrap();
        view.read_with(cx, |view, cx| {
            assert!(view.selected_pull_request(cx).unwrap().is_draft);
            assert!(
                view.error_log
                    .entries()
                    .any(|entry| entry.message.contains("requires write access"))
            );
        });

        cx.update(|window, cx| window.click("mark-ready-for-review", cx));
        accepted.send(Ok(())).unwrap();
        cx.run_until_parked();
        cx.refresh().unwrap();
        assert!(stale_metadata.send(Ok(draft.clone())).is_err());
        assert!(cx.update(|window, _| window.try_find("mark-ready-for-review").is_none()));
        view.read_with(cx, |view, cx| {
            assert!(!view.selected_pull_request(cx).unwrap().is_draft);
            assert!(!view.pull_request_inbox.pull_requests[0].is_draft);
            assert!(view.pull_request_inbox.pull_requests[1].is_draft);
        });
        assert_eq!(api.open_inbox_requests().len(), 1);
        if let Some(stack_refresh) = stack_refresh {
            stack.pull_requests[0].is_draft = false;
            stack_refresh.send(Ok(stack)).unwrap();
            cx.run_until_parked();
            cx.refresh().unwrap();
            cx.update(|window, _| {
                assert_eq!(
                    window.find("merge-pull-request-stack").disabled(),
                    Some(true)
                );
            });
        }

        cx.update(|window, cx| {
            window.click("pull-request-more-actions", cx);
            for _ in 0..3 {
                window.press("down", cx);
            }
            window.press("enter", cx);
        });
        converted.send(Ok(())).unwrap();
        cx.run_until_parked();
        cx.refresh().unwrap();
        cx.update(|window, _| {
            assert_eq!(
                window.find("mark-ready-for-review").label(),
                Some("Ready for review")
            );
        });
        view.read_with(cx, |view, cx| {
            assert!(view.selected_pull_request(cx).unwrap().is_draft);
            assert!(view.pull_request_inbox.pull_requests[0].is_draft);
        });
        assert_eq!(
            api.mutations(),
            [false, false, true].map(|is_draft| format!(
                "set_pull_request_draft{:?}",
                (draft.node_id.as_str(), is_draft)
            ))
        );
    }
}

#[gpui::test]
async fn conflicts_in_a_lower_layer_prevent_enqueueing(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (entity, cx) = init_workspace_service_test(cx, api.clone());
    let mut stack = stack();
    stack.pull_requests[0].merge_state = Some(MergeState::Dirty);
    entity.update(cx, |view, cx| {
        view.set_inbox_rows(vec![stack.pull_requests[1].clone()], cx);
        view.update_detail(cx, |detail, _| {
            detail.selected_mut_for_test().detail.stack = Some(Arc::new(stack));
            detail.selected_mut_for_test().detail.stack_load.succeed();
        });
        view.update_detail(cx, |detail, cx| {
            detail.run_stack_merge(cx);
        });
    });
    entity.read_with(cx, |view, _| {
        assert!(
            view.error_log
                .entries()
                .any(|entry| entry.message.contains("#7 has merge conflicts"))
        );
    });
    assert!(
        !api.calls()
            .contains(&"merge_pull_request_stack".to_string())
    );
}
