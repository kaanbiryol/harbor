use std::sync::Arc;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use harbor_domain::{
    PullRequest, RepoId, ReviewDecision, pull_request_signals::PullRequestInboxGroup,
};

use crate::{
    gpui_component::WindowExt,
    test_fixtures::{pull_request, pull_request_numbered},
    test_support::github_error,
    workspace::{
        AppView, GitHubAuthSource, GitHubAuthStatus, MainView,
        test_support::{FakeGitHubApi, open_workspace_window},
    },
};

fn pull_request_in(repository: &str, number: u64) -> PullRequest {
    PullRequest {
        repo: RepoId::new("acme", repository),
        ..pull_request_numbered(number)
    }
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
        .map(|row| row.pull_request.number)
        .collect()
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
            .map(|row| (row.group, row.pull_request.number))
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
            view.run_scheduled_for_you_sync(cx);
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
