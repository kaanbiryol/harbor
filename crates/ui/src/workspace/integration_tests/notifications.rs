use std::sync::Arc;

use gpui::{SystemNotificationResponse, TestAppContext};
use harbor_domain::{ChecksSummary, MergeState, PullRequest, ReviewDecision};
use harbor_github::ConditionalFetch;

use crate::{
    test_fixtures::pull_request,
    workspace::{PullRequestInboxMode, test_support::FakeGitHubApi},
};

use super::{
    enqueue_successful_detail_load, init_workspace_service_test, init_workspace_with_inbox,
};

#[gpui::test]
async fn clicking_pull_request_notification_selects_that_pull_request(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let first_pull_request = pull_request();
    let mut second_pull_request = pull_request();
    second_pull_request.number = 8;
    second_pull_request.node_id = "pr-node-8".to_string();
    let mut refreshed_second_pull_request = second_pull_request.clone();
    refreshed_second_pull_request.head_sha = "def456".to_string();
    let refreshed = vec![
        first_pull_request.clone(),
        refreshed_second_pull_request.clone(),
    ];
    api.push_open_pull_requests(Ok(refreshed.clone()));
    enqueue_successful_detail_load(&api, &refreshed_second_pull_request);
    cx.update(|cx| cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor"));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(first_pull_request.repo.clone(), cx);
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.set_inbox_rows(
            vec![first_pull_request.clone(), second_pull_request.clone()],
            cx,
        );
        view.refresh_pull_requests_light(first_pull_request.repo.clone(), cx);
    });
    cx.run_until_parked();

    let recorded = cx.shown_system_notifications();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].title, "Pull request updated #8");
    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.selected_pull_request(cx)
                .map(|pull_request| pull_request.number),
            Some(first_pull_request.number)
        );
    });

    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: recorded[0].tag.clone(),
        action_id: None,
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.selected_pull_request(cx)
                .map(|pull_request| pull_request.number),
            Some(8)
        );
    });
}

#[gpui::test]
async fn involved_pull_request_check_notifies_about_other_repositories(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut other_repository = pull_request();
    other_repository.repo = harbor_domain::RepoId::new("acme", "api");
    let mut failed = other_repository.clone();
    failed.checks_summary.failed = 1;
    api.push_involved_pull_requests(Ok(vec![other_repository]));
    api.push_involved_pull_requests(Ok(vec![failed]));
    api.push_review_request_count(Ok(3));
    api.push_review_request_count(Ok(0));
    let badges = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    cx.update(|cx| {
        cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor");
        let badges = badges.clone();
        cx.set_global(crate::DockBadge::new(move |count| {
            badges.borrow_mut().push(count)
        }));
    });
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
    cx.run_until_parked();
    assert!(cx.shown_system_notifications().is_empty());
    assert_eq!(*badges.borrow(), vec![Some(3)]);

    view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
    cx.run_until_parked();

    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title, "Checks failed #7");
    assert_eq!(*badges.borrow(), vec![Some(3), None]);
    assert_eq!(
        api.calls(),
        vec![
            "list_involved_pull_requests",
            "count_review_requests",
            "list_involved_pull_requests",
            "count_review_requests",
        ]
    );
}

/// The titles of the notifications posted while the involved pull requests go through `states`.
fn notification_titles(states: Vec<PullRequest>, cx: &mut TestAppContext) -> Vec<String> {
    let api = Arc::new(FakeGitHubApi::default());
    let checks = states.len();
    for state in states {
        api.push_involved_pull_requests(Ok(vec![state]));
        api.push_review_request_count(Ok(0));
    }
    cx.update(|cx| cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor"));
    let (view_entity, cx) = init_workspace_service_test(cx, api);
    for _ in 0..checks {
        view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
        cx.run_until_parked();
    }
    cx.shown_system_notifications()
        .iter()
        .map(|notification| notification.title.to_string())
        .collect()
}

#[gpui::test]
async fn an_approval_after_new_commits_notifies_again(cx: &mut TestAppContext) {
    let with = |head_sha: &str, review_decision| PullRequest {
        head_sha: head_sha.to_string(),
        review_decision: Some(review_decision),
        ..pull_request()
    };

    let titles = notification_titles(
        vec![
            with("first", ReviewDecision::ReviewRequired),
            with("first", ReviewDecision::Approved),
            with("second", ReviewDecision::ReviewRequired),
            with("second", ReviewDecision::Approved),
        ],
        cx,
    );

    let approvals = titles
        .iter()
        .filter(|title| title.contains("approved"))
        .count();
    assert_eq!(approvals, 2, "{titles:?}");
}

#[gpui::test]
async fn a_rerun_that_ends_the_same_way_notifies_again(cx: &mut TestAppContext) {
    let with = |passed, failed, pending| {
        let mut pull_request = pull_request();
        pull_request.checks_summary = ChecksSummary {
            total: 3,
            passed,
            failed,
            pending,
            ..ChecksSummary::default()
        };
        pull_request
    };

    let titles = notification_titles(
        vec![
            with(2, 0, 1),
            with(2, 1, 0),
            with(2, 0, 1),
            with(2, 1, 0),
            with(2, 0, 1),
            with(3, 0, 0),
            with(2, 0, 1),
            with(3, 0, 0),
        ],
        cx,
    );

    assert_eq!(
        titles,
        [
            "Checks failed #7",
            "Checks failed #7",
            "Checks passed #7",
            "Checks passed #7"
        ]
    );
}

#[gpui::test]
async fn an_approval_both_lists_see_at_different_heads_notifies_once(cx: &mut TestAppContext) {
    let requested = PullRequest {
        review_decision: Some(ReviewDecision::ReviewRequired),
        ..pull_request()
    };
    let approved = PullRequest {
        review_decision: Some(ReviewDecision::Approved),
        ..pull_request()
    };
    let pushed = PullRequest {
        head_sha: "pushed".to_string(),
        ..approved.clone()
    };
    let api = Arc::new(FakeGitHubApi::default());
    cx.update(|cx| cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor"));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());
    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(pull_request().repo, cx);
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
    });
    for (involved, inbox) in [(&requested, &requested), (&approved, &pushed)] {
        api.push_involved_pull_requests(Ok(vec![involved.clone()]));
        api.push_review_request_count(Ok(0));
        view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
        cx.run_until_parked();
        api.push_open_pull_requests(Ok(vec![inbox.clone()]));
        view_entity.update(cx, |view, cx| {
            view.refresh_pull_requests_light(pull_request().repo, cx)
        });
        cx.run_until_parked();
    }

    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title, "Pull request approved #7");
}

#[gpui::test]
async fn an_inbox_change_from_before_the_involved_list_had_it_notifies(cx: &mut TestAppContext) {
    let mut failed = pull_request();
    failed.checks_summary.failed = 1;
    let api = Arc::new(FakeGitHubApi::default());
    cx.update(|cx| cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor"));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());
    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(pull_request().repo, cx);
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
    });
    for (involved, inbox) in [
        (None, pull_request()),
        (Some(failed.clone()), failed.clone()),
    ] {
        api.push_involved_pull_requests(Ok(involved.into_iter().collect()));
        api.push_review_request_count(Ok(0));
        view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
        cx.run_until_parked();
        api.push_open_pull_requests(Ok(vec![inbox]));
        view_entity.update(cx, |view, cx| {
            view.refresh_pull_requests_light(pull_request().repo, cx)
        });
        cx.run_until_parked();
    }

    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title, "Checks failed #7");
}

#[gpui::test]
async fn a_merge_state_github_recomputes_is_not_a_change(cx: &mut TestAppContext) {
    let with = |merge_state| PullRequest {
        merge_state: Some(merge_state),
        ..pull_request()
    };

    let titles = notification_titles(
        vec![
            with(MergeState::Clean),
            with(MergeState::Unknown),
            with(MergeState::Clean),
            with(MergeState::Unknown),
            with(MergeState::Dirty),
        ],
        cx,
    );

    assert_eq!(titles, ["Merge state changed #7"]);
}

#[gpui::test]
async fn the_inbox_keeps_a_merge_state_github_recomputes(cx: &mut TestAppContext) {
    let with = |merge_state| PullRequest {
        merge_state: Some(merge_state),
        ..pull_request()
    };
    let api = Arc::new(FakeGitHubApi::default());
    cx.update(|cx| cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor"));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());
    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(pull_request().repo, cx);
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.set_inbox_rows(vec![with(MergeState::Clean)], cx);
    });

    for (incoming, shown) in [
        (MergeState::Unknown, MergeState::Clean),
        (MergeState::Clean, MergeState::Clean),
        (MergeState::Dirty, MergeState::Dirty),
    ] {
        api.push_open_pull_requests(Ok(vec![with(incoming)]));
        view_entity.update(cx, |view, cx| {
            view.refresh_pull_requests_light(pull_request().repo, cx)
        });
        cx.run_until_parked();
        view_entity.read_with(cx, |view, _| {
            assert_eq!(view.pull_request_inbox.rows()[0].merge_state, Some(shown));
        });
    }

    let titles = cx
        .shown_system_notifications()
        .iter()
        .map(|notification| notification.title.to_string())
        .collect::<Vec<_>>();
    assert_eq!(titles, ["Merge state changed #7"]);
}

#[gpui::test]
async fn view_checks_notification_action_opens_the_checks_panel(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    enqueue_successful_detail_load(&api, &pull_request);
    let (view_entity, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request.clone()]);

    view_entity.update(cx, |view, cx| {
        view.account.notification_state.click_targets.insert(
            "failed".into(),
            crate::workspace::notifications::NotificationPullRequest {
                repo: pull_request.repo.clone(),
                number: pull_request.number,
                failed_checks: true,
            },
        );
        view.open_notification_pull_request("failed", Some("view-checks"), cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.selected_pull_request(cx)
                .map(|pull_request| pull_request.number),
            Some(pull_request.number)
        );
        assert_eq!(
            view.detail.read(cx).active_tab(),
            crate::actions::PanelTab::Checks
        );
        assert!(view.account.notification_state.click_targets.is_empty());
    });
}

#[gpui::test]
async fn clicking_notification_for_another_repository_opens_it_in_harbor(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let current = pull_request();
    let mut inbox_row = pull_request();
    inbox_row.repo = harbor_domain::RepoId::new("acme", "api");
    inbox_row.number = 1;
    inbox_row.node_id = "pr-node-1".to_string();
    let mut target = inbox_row.clone();
    target.number = 42;
    target.node_id = "pr-node-42".to_string();
    let mut failed = target.clone();
    failed.checks_summary.failed = 1;
    api.push_involved_pull_requests(Ok(vec![target.clone()]));
    api.push_involved_pull_requests(Ok(vec![failed.clone()]));
    api.push_open_pull_requests(Ok(vec![inbox_row.clone()]));
    enqueue_successful_detail_load(&api, &failed);
    cx.update(|cx| cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor"));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(current.repo.clone(), cx);
        view.set_inbox_rows(vec![current.clone()], cx);
        view.check_involved_pull_requests(cx);
    });
    cx.run_until_parked();
    view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
    cx.run_until_parked();
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);

    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: shown[0].tag.clone(),
        action_id: None,
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.repository_state.configured_repo(),
            Some(&harbor_domain::RepoId::new("acme", "api"))
        );
        assert_eq!(
            view.selected_pull_request(cx)
                .map(|pull_request| pull_request.number),
            Some(42)
        );
    });
}

#[gpui::test]
async fn viewing_checks_in_another_repository_does_not_wait_for_its_inbox(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let current = pull_request();
    let mut target = pull_request();
    target.repo = harbor_domain::RepoId::new("acme", "api");
    target.number = 42;
    target.node_id = "pr-node-42".to_string();
    api.push_involved_pull_requests(Ok(vec![target.clone()]));
    api.push_open_pull_requests(Err(crate::test_support::github_error("offline")));
    enqueue_successful_detail_load(&api, &target);
    let (view_entity, cx) = init_workspace_service_test(cx, api);
    view_entity.update(cx, |view, cx| {
        view.set_configured_repository(current.repo.clone(), cx);
        view.set_inbox_rows(vec![current.clone()], cx);
        view.check_involved_pull_requests(cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |view, cx| {
        view.open_pull_request_target(
            crate::workspace::notifications::NotificationPullRequest {
                repo: target.repo.clone(),
                number: target.number,
                failed_checks: true,
            },
            true,
            cx,
        );
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, cx| {
        assert!(view.is_pull_request_open());
        assert_eq!(view.selected_pull_request_number(), Some(42));
        assert_eq!(
            view.detail.read(cx).active_tab(),
            crate::actions::PanelTab::Checks
        );
    });
}

#[gpui::test]
async fn notification_inbox_check_notifies_about_new_mentions(cx: &mut TestAppContext) {
    use harbor_domain::notifications::{
        NotificationReason, NotificationSubject, NotificationThread,
    };

    let thread = |id: &str, reason, minute| NotificationThread {
        id: id.to_string(),
        reason,
        repo: harbor_domain::RepoId::new("acme", "api"),
        subject: NotificationSubject::PullRequest(12),
        title: "Fix login".to_string(),
        updated_at: chrono::TimeZone::with_ymd_and_hms(&chrono::Utc, 2026, 5, 1, 10, minute, 0)
            .single()
            .expect("valid test time"),
        unread: true,
    };
    let api = Arc::new(FakeGitHubApi::default());
    let earlier = thread("1", NotificationReason::Mention, 0);
    let modified = |threads| {
        Ok(ConditionalFetch::Modified {
            value: threads,
            validator: None,
        })
    };
    api.push_notification_threads(modified(vec![earlier.clone()]));
    api.push_notification_threads(modified(vec![
        earlier,
        thread("2", NotificationReason::Mention, 5),
        thread("3", NotificationReason::Other, 5),
    ]));
    api.push_notification_threads(Err(harbor_github::GitHubError::Http {
        status: 403,
        message: "Resource not accessible by personal access token".to_string(),
    }));
    for _ in 0..3 {
        api.push_involved_pull_requests(Ok(Vec::new()));
        api.push_review_request_count(Ok(0));
    }
    cx.update(|cx| cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor"));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
    cx.run_until_parked();
    assert!(cx.shown_system_notifications().is_empty());

    view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
    cx.run_until_parked();
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title, "You were mentioned in api#12");

    view_entity.update(cx, |view, cx| view.check_involved_pull_requests(cx));
    cx.run_until_parked();
    view_entity.read_with(cx, |view, cx| {
        assert!(view.notification_inbox.read(cx).is_unavailable());
    });
}

#[gpui::test]
async fn notification_inbox_actions_update_the_list_and_github(cx: &mut TestAppContext) {
    use harbor_domain::notifications::{
        NotificationReason, NotificationSubject, NotificationThread, NotificationThreadAction,
    };

    let loaded_at = chrono::Utc::now();
    let thread = |id: &str| NotificationThread {
        id: id.to_string(),
        reason: NotificationReason::ReviewRequested,
        repo: harbor_domain::RepoId::new("acme", "api"),
        subject: NotificationSubject::Issue(3),
        title: "Crash on start".to_string(),
        updated_at: loaded_at - chrono::TimeDelta::minutes(id.parse().unwrap_or(0)),
        unread: true,
    };
    let api = Arc::new(FakeGitHubApi::default());
    api.push_notification_threads(Ok(ConditionalFetch::Modified {
        value: vec![thread("1"), thread("2"), thread("3")],
        validator: None,
    }));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    let inbox = view_entity.read_with(cx, |view, _| view.notification_inbox.clone());
    inbox.update(cx, |inbox, cx| inbox.refresh(cx));
    cx.run_until_parked();
    inbox.update(cx, |inbox, cx| {
        assert_eq!(inbox.unread_count(), 3);
        inbox.update_thread("1".to_string(), NotificationThreadAction::MarkDone, cx);
        inbox.open_thread("2", cx);
    });
    cx.run_until_parked();

    inbox.update(cx, |inbox, cx| {
        let ids = inbox
            .threads()
            .into_iter()
            .flatten()
            .map(|thread| (thread.id.as_str().to_string(), thread.unread))
            .collect::<Vec<_>>();
        assert_eq!(ids, vec![("2".to_string(), false), ("3".to_string(), true)]);
        inbox.mark_all_read(cx);
        assert_eq!(inbox.unread_count(), 0);
    });
    cx.run_until_parked();
    assert_eq!(
        api.calls(),
        vec![
            "list_notifications",
            "update_notification_thread:1:MarkDone",
            "update_notification_thread:2:MarkRead",
            // Only what the list showed: thread 2 is the newest left.
            &format!(
                "mark_all_notifications_read:{}",
                (loaded_at - chrono::TimeDelta::minutes(2)).to_rfc3339()
            ),
        ]
    );
}

#[gpui::test]
async fn turning_notification_checks_off_stops_github_requests(cx: &mut TestAppContext) {
    use harbor_domain::preferences::RefreshInterval;

    let api = Arc::new(FakeGitHubApi::default());
    api.push_notification_threads(Ok(ConditionalFetch::Modified {
        value: Vec::new(),
        validator: None,
    }));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());
    let inbox = view_entity.read_with(cx, |view, _| view.notification_inbox.clone());
    inbox.update(cx, |inbox, cx| inbox.refresh(cx));
    cx.run_until_parked();

    view_entity.update(cx, |view, cx| {
        view.account.notification_state.review_request_count = Some(2);
        view.update_preferences(
            |preferences| preferences.notifications.check_interval = RefreshInterval::Manual,
            cx,
        );
        assert_eq!(view.account.notification_state.review_request_count, None);
    });
    inbox.update(cx, |inbox, cx| {
        assert!(inbox.threads().is_none());
        inbox.refresh(cx);
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_notifications"]);
}
