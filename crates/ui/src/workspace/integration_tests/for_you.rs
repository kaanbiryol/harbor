use std::sync::Arc;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext, test::TestWindowExt};
use harbor_domain::{
    MergeState, PullRequest, PullRequestState, RepoId, ReviewDecision,
    notifications::{NotificationReason, NotificationSubject, NotificationThread},
    preferences::ForYouLayout,
    pull_request_signals::PullRequestInboxGroup,
};
use harbor_github::{ConditionalFetch, GitHubError};

use crate::{
    gpui_component::WindowExt,
    test_fixtures::{pull_request, pull_request_numbered},
    test_support::github_error,
    workspace::{
        AppView, GitHubAuthSource, GitHubAuthStatus, MainView,
        for_you::RepositorySignals,
        test_support::{FakeGitHubApi, init_workspace_service_test, open_workspace_window},
    },
};

fn pull_request_in(repository: &str, number: u64) -> PullRequest {
    PullRequest {
        repo: RepoId::new("acme", repository),
        ..pull_request_numbered(number)
    }
}

fn notification(
    id: &str,
    reason: NotificationReason,
    subject: NotificationSubject,
) -> NotificationThread {
    NotificationThread {
        id: id.to_string(),
        reason,
        repo: RepoId::new("acme", "api"),
        subject,
        title: format!("Notification {id}"),
        updated_at: chrono::Utc::now(),
        unread: true,
    }
}

fn push_notifications(api: &FakeGitHubApi, threads: Vec<NotificationThread>) {
    api.push_notification_threads(Ok(ConditionalFetch::Modified {
        value: threads,
        validator: None,
    }));
}

/// The listed rows, by pull request number or notification id.
fn listed_rows(view: &AppView) -> Vec<(PullRequestInboxGroup, String)> {
    view.account
        .for_you
        .rows()
        .iter()
        .map(|row| {
            let name = match (row.pull_request(), row.notification()) {
                (Some(pull_request), _) => pull_request.number.to_string(),
                (None, Some(thread)) => thread.id.clone(),
                (None, None) => String::new(),
            };
            (row.group, name)
        })
        .collect()
}

/// A window on the inbox of `pull_request()`'s repository, with the shortcuts bound.
fn open_inbox(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
) -> (Entity<AppView>, &mut VisualTestContext) {
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::actions::bind_keys(cx);
        cx.new(|cx| {
            let mut view = AppView::new_with_github_api(api, window, cx);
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
    (view, cx)
}

fn has_dialog(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

fn load_count(api: &FakeGitHubApi) -> usize {
    api.calls()
        .iter()
        .filter(|call| *call == "list_viewer_pull_requests")
        .count()
}

fn listed_numbers(view: &AppView) -> Vec<u64> {
    view.account
        .for_you
        .rows()
        .iter()
        .filter_map(|row| Some(row.pull_request()?.number))
        .collect()
}

#[gpui::test]
async fn sidebar_counts_failing_pull_requests_whatever_else_they_need(cx: &mut TestAppContext) {
    let failing = |number| {
        let mut pull_request = pull_request_in("api", number);
        pull_request.checks_summary.failed = 1;
        pull_request
    };
    let conflicting = PullRequest {
        merge_state: Some(MergeState::Dirty),
        ..failing(7)
    };
    let changes_requested = PullRequest {
        review_decision: Some(ReviewDecision::ChangesRequested),
        ..failing(8)
    };
    let draft = PullRequest {
        is_draft: true,
        ..failing(9)
    };
    let merged = PullRequest {
        state: PullRequestState::Merged,
        ..failing(10)
    };
    let api = Arc::new(FakeGitHubApi::default());
    api.push_viewer_pull_requests(Ok((
        Vec::new(),
        vec![conflicting, changes_requested, draft, merged],
    )));
    let (view, cx) = init_workspace_service_test(cx, api);

    view.update(cx, |view, cx| view.refresh_for_you(cx));
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert_eq!(
            view.account
                .for_you
                .repository_signals(&RepoId::new("acme", "api")),
            RepositorySignals {
                failing: 3,
                ..Default::default()
            }
        );
    });
}

#[gpui::test]
async fn sidebar_signals_come_from_the_for_you_load(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut failing = pull_request_in("api", 9);
    failing.checks_summary.failed = 1;
    api.push_viewer_pull_requests(Ok((
        vec![
            pull_request_in("app", 7),
            pull_request_in("app", 8),
            pull_request_in("api", 10),
        ],
        vec![failing],
    )));
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update(cx, |view, cx| view.refresh_for_you(cx));
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        let signals = |repository| {
            view.account
                .for_you
                .repository_signals(&RepoId::new("acme", repository))
        };
        assert_eq!(
            signals("app"),
            RepositorySignals {
                review_requests: 2,
                ..Default::default()
            }
        );
        assert_eq!(
            signals("api"),
            RepositorySignals {
                review_requests: 1,
                failing: 1,
                ready: 0,
            }
        );
        assert_eq!(signals("web"), RepositorySignals::default());
    });
    assert!(
        !api.calls()
            .contains(&"count_repository_pull_requests".to_string())
    );
}

#[gpui::test]
async fn for_you_groups_what_needs_the_viewer_across_repositories(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let ready = pull_request_in("api", 20);
    let mut failing = pull_request_in("web", 21);
    failing.checks_summary.failed = 1;
    let mut commented = pull_request_in("api", 23);
    commented.unresolved_threads = 2;
    let mut waiting = pull_request_in("web", 22);
    waiting.review_decision = Some(ReviewDecision::ReviewRequired);
    api.push_viewer_pull_requests(Ok((
        // A team review request can name the viewer's own pull request.
        vec![pull_request_in("docs", 30), waiting.clone()],
        vec![ready, commented, failing, waiting],
    )));
    let (view, cx) = open_inbox(cx, api);

    let item = cx
        .debug_bounds("main-view-For you")
        .expect("the sidebar should list the main views");
    cx.simulate_click(item.center(), gpui::Modifiers::default());
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert!(view.is_main_view_open(MainView::ForYou));
        let rows = view
            .account
            .for_you
            .rows()
            .iter()
            .filter_map(|row| Some((row.group, row.pull_request()?.number)))
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            vec![
                (PullRequestInboxGroup::NeedsYourReview, 30),
                (PullRequestInboxGroup::FailingChecks, 21),
                (PullRequestInboxGroup::CommentsToAddress, 23),
                (PullRequestInboxGroup::ReadyToMerge, 20),
            ]
        );
    });
    assert!(cx.debug_bounds("pr-number-30").is_some());
}

#[gpui::test]
async fn opening_a_row_switches_repository_and_going_back_reloads_the_list(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let first = pull_request_in("api", 20);
    let second = pull_request_in("web", 21);
    api.push_viewer_pull_requests(Ok((vec![first.clone(), second.clone()], Vec::new())));
    api.push_viewer_pull_requests(Ok((vec![first.clone()], Vec::new())));
    api.push_open_pull_requests(Ok(Vec::new()));
    api.push_open_pull_requests(Ok(Vec::new()));
    let (view, cx) = open_inbox(cx, api.clone());
    view.update(cx, |view, cx| view.show_main_view(MainView::ForYou, cx));
    cx.run_until_parked();

    // With no row highlighted, these would act on the pull request hidden behind the list.
    for shortcut in ["m", "a"] {
        cx.simulate_keystrokes(shortcut);
        cx.run_until_parked();
        assert!(!has_dialog(cx));
    }

    cx.simulate_keystrokes("j enter");
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.is_pull_request_open());
        assert_eq!(view.selected_pull_request_number(), Some(20));
        assert_eq!(view.current_repository(), Some(&first.repo));
    });

    // The next pull request is the next one on the list, not in the inbox behind it.
    cx.simulate_keystrokes("j");
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.is_pull_request_open());
        assert_eq!(view.selected_pull_request_number(), Some(21));
        assert_eq!(view.current_repository(), Some(&second.repo));
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.is_main_view_open(MainView::ForYou));
        assert_eq!(listed_numbers(view), vec![20]);
    });
    assert_eq!(load_count(&api), 2);

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.is_main_view_open(MainView::PullRequests)));
}

#[gpui::test]
async fn the_sidebar_count_refreshes_behind_other_views_and_survives_a_failure(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_viewer_pull_requests(Ok((vec![pull_request_in("api", 20)], Vec::new())));
    api.push_viewer_pull_requests(Err(github_error("server error")));
    let (view, cx) = open_inbox(cx, api.clone());
    assert!(cx.debug_bounds("for-you-count-1").is_none());

    for _ in 0..2 {
        view.update(cx, |view, cx| {
            assert!(view.is_main_view_open(MainView::PullRequests));
            view.sync_runtime
                .mark_stale(harbor_sync::SyncTarget::ForYou);
            view.run_scheduled_sync(harbor_sync::SyncTarget::ForYou, cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("for-you-count-1").is_some());
    }

    assert_eq!(load_count(&api), 2);
    assert!(view.read_with(cx, |view, _| view.account.for_you.load.error().is_some()));
}

#[gpui::test]
async fn rows_that_waited_longest_come_first(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let waiting = |number, days| PullRequest {
        updated_at: Some(chrono::Utc::now() - chrono::Duration::days(days)),
        ..pull_request_numbered(number)
    };
    let unknown = PullRequest {
        updated_at: None,
        ..pull_request_numbered(30)
    };
    api.push_viewer_pull_requests(Ok((
        vec![unknown, waiting(31, 1), waiting(32, 3)],
        Vec::new(),
    )));
    let (view, cx) = open_inbox(cx, api);
    view.update(cx, |view, cx| view.show_main_view(MainView::ForYou, cx));
    cx.run_until_parked();

    assert_eq!(
        view.read_with(cx, |view, _| listed_numbers(view)),
        [32, 31, 30]
    );
}

#[gpui::test]
async fn approving_from_the_list_acts_on_the_highlighted_row_and_moves_on(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let requested = [20, 21, 22].map(|number| pull_request_in("api", number));
    let own = pull_request_in("web", 30);
    api.push_viewer_pull_requests(Ok((requested.to_vec(), vec![own.clone()])));
    api.push_viewer_pull_requests(Ok((
        vec![requested[0].clone(), requested[2].clone()],
        vec![own],
    )));
    for _ in 0..4 {
        api.push_open_pull_requests(Ok(Vec::new()));
    }
    api.push_approve_pull_request(Ok(()));
    let (view, cx) = open_inbox(cx, api.clone());
    view.update(cx, |view, cx| view.show_main_view(MainView::ForYou, cx));
    cx.run_until_parked();

    cx.simulate_keystrokes("j j a");
    cx.run_until_parked();
    assert!(has_dialog(cx));
    view.read_with(cx, |view, _| {
        assert!(view.is_main_view_open(MainView::ForYou));
        assert_eq!(view.selected_pull_request_number(), Some(21));
        assert_eq!(view.current_repository(), Some(&requested[1].repo));
    });

    cx.simulate_input("Not yet");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!has_dialog(cx));
    view.read_with(cx, |view, _| {
        assert!(view.is_main_view_open(MainView::ForYou));
    });

    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    cx.simulate_input("Looks good");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    assert!(!has_dialog(cx));
    assert!(
        api.calls()
            .iter()
            .any(|call| call == "approve_pull_request")
    );
    view.read_with(cx, |view, _| {
        assert!(view.is_main_view_open(MainView::ForYou));
        assert_eq!(listed_numbers(view), [20, 22, 30]);
        assert!(view.account.for_you.selected_row().is_none());
    });

    // The next row took the place of the approved one.
    cx.simulate_keystrokes("j");
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.account.for_you.selected_index(), Some(1));
    });
}

#[gpui::test]
async fn merging_from_the_list_confirms_the_highlighted_row(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let own = pull_request_in("web", 30);
    api.push_viewer_pull_requests(Ok((Vec::new(), vec![own])));
    // The inbox behind the list fails to load while the confirmation is open.
    api.push_open_pull_requests(Err(github_error("server error")));
    let (view, cx) = open_inbox(cx, api.clone());
    view.update(cx, |view, cx| view.show_main_view(MainView::ForYou, cx));
    cx.run_until_parked();

    // GitHub refuses the viewer's approval of their own pull request.
    cx.simulate_keystrokes("j a");
    cx.run_until_parked();
    assert!(!has_dialog(cx));

    cx.simulate_keystrokes("m");
    cx.run_until_parked();
    assert!(has_dialog(cx));
    view.read_with(cx, |view, _| {
        assert!(view.is_main_view_open(MainView::ForYou));
        assert_eq!(view.selected_pull_request_number(), Some(30));
    });
}

#[gpui::test]
async fn choosing_a_repository_leaves_for_you(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_viewer_pull_requests(Ok((Vec::new(), Vec::new())));
    let (view, cx) = open_inbox(cx, api);
    view.update(cx, |view, cx| view.show_main_view(MainView::ForYou, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("for-you-empty-state").is_some());

    view.update(cx, |view, cx| {
        view.select_repository_from_switcher(pull_request().repo, cx)
    });

    assert!(view.read_with(cx, |view, _| view.is_main_view_open(MainView::PullRequests)));
}

#[gpui::test]
async fn unread_mentions_and_assignments_join_the_list_until_opened(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let requested = pull_request_in("api", 20);
    api.push_viewer_pull_requests(Ok((vec![requested.clone()], Vec::new())));
    api.push_open_pull_requests(Ok(Vec::new()));
    let read = NotificationThread {
        unread: false,
        ..notification(
            "read",
            NotificationReason::Mention,
            NotificationSubject::Issue(1),
        )
    };
    push_notifications(
        &api,
        vec![
            read,
            notification(
                "comment",
                NotificationReason::Comment,
                NotificationSubject::Issue(2),
            ),
            notification(
                "team",
                NotificationReason::TeamMention,
                NotificationSubject::Issue(3),
            ),
            notification(
                "assigned",
                NotificationReason::Assigned,
                NotificationSubject::Issue(4),
            ),
            notification(
                "mention",
                NotificationReason::Mention,
                NotificationSubject::Issue(5),
            ),
            notification(
                "listed",
                NotificationReason::Mention,
                NotificationSubject::PullRequest(20),
            ),
        ],
    );
    let (view, cx) = open_inbox(cx, api.clone());
    view.update(cx, |view, cx| view.show_main_view(MainView::ForYou, cx));
    cx.run_until_parked();

    let review = (PullRequestInboxGroup::NeedsYourReview, "20".to_string());
    let assigned = (PullRequestInboxGroup::Assigned, "assigned".to_string());
    assert_eq!(
        view.read_with(cx, |view, _| listed_rows(view)),
        [
            review.clone(),
            (PullRequestInboxGroup::Mentions, "mention".to_string()),
            assigned.clone(),
        ]
    );
    assert!(cx.debug_bounds("pr-notification-20").is_some());

    // Neither shortcut applies to a notification.
    for shortcut in ["j j a", "m"] {
        cx.simulate_keystrokes(shortcut);
        cx.run_until_parked();
        assert!(!has_dialog(cx));
    }

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/acme/api/issues/5")
    );
    assert_eq!(
        view.read_with(cx, |view, _| listed_rows(view)),
        [review.clone(), assigned.clone()]
    );

    cx.simulate_keystrokes("k enter");
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.selected_pull_request_number(), Some(20));
        assert!(
            view.account
                .for_you
                .rows()
                .iter()
                .filter(|row| row.pull_request().is_some())
                .all(|row| row.notification().is_none())
        );
        assert_eq!(listed_rows(view), [review, assigned]);
    });
    for thread in ["mention", "listed"] {
        assert!(
            api.calls()
                .contains(&format!("update_notification_thread:{thread}:MarkRead"))
        );
    }

    // Moving on from an open pull request does not leave for the browser.
    cx.simulate_keystrokes("j");
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.is_pull_request_open());
        assert_eq!(view.selected_pull_request_number(), Some(20));
    });
}

#[gpui::test]
async fn display_options_hide_reorder_and_reset_the_sections(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_viewer_pull_requests(Ok((
        vec![pull_request_in("api", 20)],
        vec![pull_request_in("web", 21)],
    )));
    push_notifications(
        &api,
        vec![
            notification(
                "listed",
                NotificationReason::Mention,
                NotificationSubject::PullRequest(20),
            ),
            notification(
                "team",
                NotificationReason::TeamMention,
                NotificationSubject::Issue(3),
            ),
        ],
    );
    let (view, cx) = open_inbox(cx, api);
    view.update(cx, |view, cx| view.show_main_view(MainView::ForYou, cx));
    cx.run_until_parked();
    let review = (PullRequestInboxGroup::NeedsYourReview, "20".to_string());
    let ready = (PullRequestInboxGroup::ReadyToMerge, "21".to_string());
    assert_eq!(
        view.read_with(cx, |view, _| listed_rows(view)),
        [review.clone(), ready.clone()]
    );

    let toggle = |group: PullRequestInboxGroup, cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.click(("show-inbox-section", group as usize), cx));
        cx.run_until_parked();
    };
    cx.update(|window, cx| window.click("inbox-display-options", cx));
    cx.run_until_parked();
    toggle(PullRequestInboxGroup::TeamMentions, cx);
    // A mention takes the place of its pull request once that is hidden.
    toggle(PullRequestInboxGroup::NeedsYourReview, cx);
    assert_eq!(
        view.read_with(cx, |view, _| listed_rows(view)),
        [
            ready.clone(),
            (PullRequestInboxGroup::Mentions, "listed".to_string()),
            (PullRequestInboxGroup::TeamMentions, "team".to_string()),
        ]
    );
    toggle(PullRequestInboxGroup::NeedsYourReview, cx);

    let [grip, last] = ["inbox-section-grip-0", "inbox-section-9"].map(|selector| {
        cx.debug_bounds(selector)
            .expect("the section should be listed")
            .center()
    });
    cx.update(|window, cx| window.drag(grip, last, cx));
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |view, _| listed_rows(view)),
        [
            ready.clone(),
            (PullRequestInboxGroup::TeamMentions, "team".to_string()),
            review.clone(),
        ]
    );

    cx.update(|window, cx| window.click("reset-inbox-layout", cx));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.preferences.value.for_you, ForYouLayout::default());
        assert_eq!(listed_rows(view), [review, ready]);
    });
}

#[gpui::test]
async fn display_options_leave_out_notifications_the_sign_in_cannot_read(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_viewer_pull_requests(Ok((Vec::new(), Vec::new())));
    api.push_notification_threads(Err(GitHubError::Http {
        status: 403,
        message: "Resource not accessible by personal access token".to_string(),
    }));
    let (view, cx) = open_inbox(cx, api);
    view.update(cx, |view, cx| view.show_main_view(MainView::ForYou, cx));
    cx.run_until_parked();

    cx.update(|window, cx| window.click("inbox-display-options", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("inbox-section-0").is_some());
    let mentions = PullRequestInboxGroup::Mentions as usize;
    assert_eq!(mentions, 7);
    assert!(cx.debug_bounds("inbox-section-7").is_none());
}
