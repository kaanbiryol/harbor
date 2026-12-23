use std::sync::Arc;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use harbor_domain::{PullRequest, RepoId};

use crate::{
    test_fixtures::{pull_request, pull_request_numbered},
    test_support::github_error,
    workspace::{
        AppView, GitHubAuthSource, GitHubAuthStatus, MainView, Overlay, PullRequestInboxMode,
        test_support::{FakeGitHubApi, open_workspace_window},
    },
};

const BACK: &str = "ctrl-cmd-left";
const FORWARD: &str = "ctrl-cmd-right";

/// A window on the inbox of `pull_request()`'s repository, with the shortcuts bound.
fn open_workspace(cx: &mut TestAppContext) -> (Entity<AppView>, &mut VisualTestContext) {
    open_workspace_with_api(cx, Arc::new(FakeGitHubApi::default()))
}

fn open_workspace_with_api(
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
            view.set_inbox_rows(vec![pull_request_numbered(1), pull_request_numbered(2)], cx);
            view
        })
    });
    cx.run_until_parked();
    (view, cx)
}

fn update(
    view: &Entity<AppView>,
    cx: &mut VisualTestContext,
    update: impl FnOnce(&mut AppView, &mut gpui::Context<AppView>),
) {
    view.update(cx, update);
    cx.run_until_parked();
}

fn open(view: &Entity<AppView>, pull_request: PullRequest, cx: &mut VisualTestContext) {
    update(view, cx, |view, cx| {
        view.switch_to_repository_of(&pull_request, cx);
        view.open_pull_request_value(pull_request, cx);
    });
}

fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn in_other_repository(number: u64) -> PullRequest {
    PullRequest {
        repo: RepoId::new("acme", "api"),
        ..pull_request_numbered(number)
    }
}

/// Such as "app inbox Open", "For you" or "app #1 Diff".
fn place(view: &Entity<AppView>, cx: &VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        let repository = view
            .repository_state
            .configured_repo()
            .map(|repository| repository.name.clone())
            .unwrap_or_default();
        if view.is_pull_request_open() {
            let number = view.selected_pull_request_number().unwrap_or_default();
            let tab = view.detail.read(cx).active_tab();
            return format!("{repository} #{number} {}", tab.label());
        }
        match view.main_view {
            MainView::ForYou => "For you".to_string(),
            MainView::PullRequests => {
                format!("{repository} inbox {:?}", view.pull_request_inbox.mode())
            }
            MainView::Actions => format!("{repository} actions"),
        }
    })
}

#[gpui::test]
async fn back_and_forward_walk_every_kind_of_place(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx);
    let mut places = vec![place(&view, cx)];
    update(&view, cx, |view, cx| {
        view.select_pull_request_inbox_mode(PullRequestInboxMode::Closed, cx);
    });
    places.push(place(&view, cx));
    update(&view, cx, |view, cx| {
        view.show_main_view(MainView::Actions, cx)
    });
    places.push(place(&view, cx));
    update(&view, cx, |view, cx| {
        view.show_main_view(MainView::ForYou, cx)
    });
    places.push(place(&view, cx));
    open(&view, pull_request_numbered(1), cx);
    places.push(place(&view, cx));
    press("cmd-2", cx);
    places.push(place(&view, cx));
    open(&view, in_other_repository(7), cx);
    places.push(place(&view, cx));
    press("escape", cx);
    places.push(place(&view, cx));
    assert_eq!(
        places,
        [
            "app inbox Open",
            "app inbox Closed",
            "app actions",
            "For you",
            "app #1 Overview",
            "app #1 Diff",
            "api #7 Overview",
            "For you",
        ]
    );

    for expected in places.iter().rev().skip(1) {
        press(BACK, cx);
        assert_eq!(&place(&view, cx), expected);
    }
    press(BACK, cx);
    assert_eq!(place(&view, cx), places[0], "nothing is before the start");

    for expected in places.iter().skip(1) {
        press(FORWARD, cx);
        assert_eq!(&place(&view, cx), expected);
    }
    press(FORWARD, cx);
    assert_eq!(place(&view, cx), "For you", "nothing is after the end");
}

#[gpui::test]
async fn going_somewhere_new_drops_the_places_ahead(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx);
    open(&view, pull_request_numbered(1), cx);
    press(BACK, cx);
    open(&view, pull_request_numbered(2), cx);

    press(FORWARD, cx);
    assert_eq!(place(&view, cx), "app #2 Overview");
    press(BACK, cx);
    assert_eq!(place(&view, cx), "app inbox Open");
}

#[gpui::test]
async fn going_back_from_a_text_field_keeps_the_draft(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx);
    open(&view, pull_request_numbered(1), cx);
    open(&view, pull_request_numbered(2), cx);
    let input = view.read_with(cx, |view, cx| {
        view.detail
            .read(cx)
            .overview_comment_input_for_test()
            .clone()
    });
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.insert("Draft", window, cx);
        });
    });

    press(BACK, cx);
    assert_eq!(place(&view, cx), "app #1 Overview");
    input.read_with(cx, |input, _| assert_eq!(input.value(), ""));

    press(FORWARD, cx);
    assert_eq!(place(&view, cx), "app #2 Overview");
    input.read_with(cx, |input, _| assert_eq!(input.value(), "Draft"));
}

fn open_from_a_notification(
    view: &Entity<AppView>,
    pull_request: PullRequest,
    cx: &mut VisualTestContext,
) {
    update(view, cx, |view, cx| {
        let repository = pull_request.repo.clone();
        view.account.notification_state.pending_pull_request = Some(pull_request);
        view.load_pull_requests(repository, cx);
    });
}

#[gpui::test]
async fn an_inbox_passed_through_to_reach_its_pull_request_is_not_a_place(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_open_pull_requests(Ok(vec![in_other_repository(7)]));
    let (view, cx) = open_workspace_with_api(cx, api);
    open(&view, pull_request_numbered(1), cx);
    open_from_a_notification(&view, in_other_repository(7), cx);
    assert_eq!(place(&view, cx), "api #7 Overview");

    press(BACK, cx);
    assert_eq!(place(&view, cx), "app #1 Overview");
}

#[gpui::test]
async fn an_inbox_that_failed_to_load_does_not_stop_the_history(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_open_pull_requests(Err(github_error("offline")));
    let (view, cx) = open_workspace_with_api(cx, api);
    open_from_a_notification(&view, in_other_repository(7), cx);
    assert_eq!(place(&view, cx), "api inbox Open");
    update(&view, cx, |view, cx| {
        view.show_main_view(MainView::Actions, cx)
    });
    update(&view, cx, |view, cx| {
        view.show_main_view(MainView::ForYou, cx)
    });

    for expected in ["api actions", "api inbox Open", "app inbox Open"] {
        press(BACK, cx);
        assert_eq!(place(&view, cx), expected);
    }
}

#[gpui::test]
async fn back_closes_the_switcher_and_signing_out_forgets_the_places(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx);
    open(&view, pull_request_numbered(1), cx);
    open(&view, pull_request_numbered(2), cx);
    press("ctrl-tab", cx);
    view.read_with(cx, |view, _| {
        assert!(view.is_overlay_open(Overlay::InProgress));
    });
    press(BACK, cx);
    assert_eq!(place(&view, cx), "app #1 Overview");
    view.read_with(cx, |view, _| {
        assert!(!view.is_overlay_open(Overlay::InProgress));
    });

    update(&view, cx, |view, cx| {
        view.clear_authenticated_github_content(cx);
    });
    let signed_out = place(&view, cx);
    press(BACK, cx);
    assert_eq!(place(&view, cx), signed_out);
}
