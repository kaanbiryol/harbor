use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use gpui::{AppContext, Entity, Focusable, Modifiers, TestAppContext, VisualTestContext};
use harbor_domain::{PullRequest, PullRequestState, RepoId};
use harbor_storage::{SqliteStore, StorageConfig};

use crate::{
    actions::TogglePullRequestInbox,
    test_fixtures::{pull_request, pull_request_numbered},
    workspace::{
        AppView, GitHubAuthSource, GitHubAuthStatus, Overlay,
        in_progress::TAP_LIMIT,
        switchers::PullRequestSwitcherResult,
        test_support::{FakeGitHubApi, open_workspace_window},
    },
};

const CONTROL: Modifiers = Modifiers {
    control: true,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

fn open_workspace(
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
            view
        })
    });
    cx.run_until_parked();
    (view, cx)
}

fn open(view: &Entity<AppView>, pull_request: PullRequest, cx: &mut VisualTestContext) {
    view.update(cx, |view, cx| {
        view.switch_to_repository_of(&pull_request, cx);
        view.open_pull_request_value(pull_request, cx);
    });
    cx.run_until_parked();
}

fn type_comment(view: &Entity<AppView>, text: &str, cx: &mut VisualTestContext) {
    let input = view.read_with(cx, |view, cx| {
        view.detail
            .read(cx)
            .overview_comment_input_for_test()
            .clone()
    });
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.insert(text.to_string(), window, cx);
        });
    });
    cx.run_until_parked();
}

fn is_comment_focused(view: &Entity<AppView>, cx: &mut VisualTestContext) -> bool {
    let input = view.read_with(cx, |view, cx| {
        view.detail
            .read(cx)
            .overview_comment_input_for_test()
            .clone()
    });
    cx.update(|window, cx| input.focus_handle(cx).is_focused(window))
}

fn listed_numbers(view: &Entity<AppView>, cx: &VisualTestContext) -> Vec<u64> {
    view.read_with(cx, |view, _| {
        let entries = view.account.in_progress.list.entries();
        entries
            .iter()
            .map(|entry| entry.pull_request.number)
            .collect()
    })
}

fn open_number(view: &Entity<AppView>, cx: &VisualTestContext) -> Option<u64> {
    view.read_with(cx, |view, _| {
        view.is_pull_request_open()
            .then(|| view.selected_pull_request_number())
            .flatten()
    })
}

fn is_switcher_open(view: &Entity<AppView>, cx: &VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.is_overlay_open(Overlay::InProgress))
}

fn tap(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_modifiers_change(CONTROL);
    cx.simulate_keystrokes(keys);
    cx.simulate_modifiers_change(Modifiers::default());
    cx.run_until_parked();
}

/// Holds control down until the switcher shows, presses the rest of `keys` and lets go of
/// control, which leaves the switcher open.
fn press_and_release(keys: &str, view: &Entity<AppView>, cx: &mut VisualTestContext) {
    let (first, rest) = keys.split_once(' ').unwrap_or((keys, ""));
    cx.simulate_modifiers_change(CONTROL);
    cx.simulate_keystrokes(first);
    assert!(!is_switcher_open(view, cx));
    cx.executor().advance_clock(TAP_LIMIT);
    cx.run_until_parked();
    cx.simulate_keystrokes(rest);
    cx.simulate_modifiers_change(Modifiers::default());
    cx.run_until_parked();
    assert!(is_switcher_open(view, cx));
}

fn switch_with(keys: &str, view: &Entity<AppView>, cx: &mut VisualTestContext) {
    press_and_release(keys, view, cx);
    cx.simulate_keystrokes("enter");
    assert!(!is_switcher_open(view, cx));
}

#[gpui::test]
async fn control_tab_flips_between_the_last_two_pull_requests(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    let other_repository = PullRequest {
        repo: RepoId::new("acme", "api"),
        ..pull_request_numbered(2)
    };
    open(&view, pull_request_numbered(1), cx);
    open(&view, other_repository.clone(), cx);

    tap("ctrl-tab", cx);
    assert!(!is_switcher_open(&view, cx));
    assert_eq!(open_number(&view, cx), Some(1));

    tap("ctrl-tab", cx);
    assert_eq!(open_number(&view, cx), Some(2));
    // The switcher does not turn up later either.
    cx.executor().advance_clock(TAP_LIMIT * 2);
    cx.run_until_parked();
    assert!(!is_switcher_open(&view, cx));
    view.read_with(cx, |view, _| {
        assert_eq!(view.current_repository(), Some(&other_repository.repo));
    });
    assert_eq!(listed_numbers(&view, cx), [2, 1]);
}

#[gpui::test]
async fn a_second_press_shows_the_switcher_at_once(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    for number in [1, 2, 3] {
        open(&view, pull_request_numbered(number), cx);
    }

    tap("ctrl-tab ctrl-tab", cx);
    assert!(is_switcher_open(&view, cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(open_number(&view, cx), Some(1));
}

#[gpui::test]
async fn a_tap_without_another_pull_request_keeps_the_focus(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    open(&view, pull_request_numbered(1), cx);
    type_comment(&view, "Draft", cx);

    tap("ctrl-tab", cx);

    assert_eq!(open_number(&view, cx), Some(1));
    assert!(is_comment_focused(&view, cx));
}

#[gpui::test]
async fn control_tab_walks_the_list_and_escape_cancels(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    for number in [1, 2, 3] {
        open(&view, pull_request_numbered(number), cx);
        type_comment(&view, "Draft", cx);
    }
    assert_eq!(listed_numbers(&view, cx), [3, 2, 1]);

    press_and_release("ctrl-tab ctrl-tab", &view, cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(open_number(&view, cx), Some(3));
    assert!(!is_switcher_open(&view, cx));
    // Typing goes on where it was.
    assert!(is_comment_focused(&view, cx));

    switch_with("ctrl-tab ctrl-tab", &view, cx);
    assert_eq!(open_number(&view, cx), Some(1));
}

#[gpui::test]
async fn control_and_a_number_opens_that_row(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    for number in [1, 2, 3] {
        open(&view, pull_request_numbered(number), cx);
        type_comment(&view, "Draft", cx);
    }

    press_and_release("ctrl-tab ctrl-9", &view, cx);
    cx.simulate_keystrokes("ctrl-3");
    assert!(!is_switcher_open(&view, cx));
    assert_eq!(open_number(&view, cx), Some(1));

    switch_with("ctrl-tab ctrl-j ctrl-k", &view, cx);
    assert_eq!(open_number(&view, cx), Some(3));
}

#[gpui::test]
async fn typing_searches_and_enter_opens_the_match(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    for (number, title) in [
        (1, "Retry probes"),
        (2, "Format alerts"),
        (3, "Retry alerts"),
    ] {
        let pull_request = PullRequest {
            title: title.to_string(),
            ..pull_request_numbered(number)
        };
        open(&view, pull_request, cx);
        type_comment(&view, "Draft", cx);
    }

    press_and_release("ctrl-tab", &view, cx);
    // The open pull request matches too, and comes first, but is not worth switching to.
    cx.simulate_input("retry");
    assert!(cx.debug_bounds("in-progress-row-1").is_some());
    assert!(cx.debug_bounds("in-progress-row-2").is_none());
    cx.simulate_keystrokes("enter");
    assert_eq!(open_number(&view, cx), Some(1));

    // The next search starts empty.
    press_and_release("ctrl-tab", &view, cx);
    assert!(cx.debug_bounds("in-progress-row-2").is_some());
    cx.simulate_input("nothing");
    assert!(cx.debug_bounds("in-progress-row-0").is_none());
    cx.simulate_keystrokes("enter");
    assert!(is_switcher_open(&view, cx));
    cx.simulate_keystrokes("cmd-a backspace");
    cx.simulate_input("alerts");
    cx.simulate_keystrokes("down down ctrl-p tab enter");
    assert_eq!(open_number(&view, cx), Some(2));
    view.read_with(cx, |view, _| {
        let entries = view.account.in_progress.list.entries();
        let pinned = entries.iter().filter(|entry| entry.pinned);
        assert_eq!(pinned.count(), 1);
    });
}

#[gpui::test]
async fn moving_the_highlight_leaves_the_caret_blinking(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    for number in [1, 2, 3] {
        open(&view, pull_request_numbered(number), cx);
    }
    press_and_release("ctrl-tab", &view, cx);

    // The input repaints when its caret appears or disappears, which is every 500 ms.
    let blinks = Rc::new(Cell::new(0));
    let input = view.read_with(cx, |view, _| {
        view.in_progress_switcher.search_input_for_test().clone()
    });
    let _subscription = cx.update(|_, cx| {
        let blinks = blinks.clone();
        cx.observe(&input, move |_, _| blinks.set(blinks.get() + 1))
    });
    let mut wait = |milliseconds| {
        cx.executor()
            .advance_clock(Duration::from_millis(milliseconds));
        cx.run_until_parked();
        let before = blinks.get();
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert_eq!(blinks.get(), before);
        before
    };
    assert_eq!(wait(400), 0);
    assert_eq!(wait(100), 1);
    assert_eq!(wait(400), 1);
    assert_eq!(wait(100), 2);

    cx.simulate_input("nothing");
    assert!(cx.debug_bounds("in-progress-row-0").is_none());
}

#[gpui::test]
async fn over_the_inbox_the_first_row_is_highlighted(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    open(&view, pull_request_numbered(1), cx);
    open(&view, pull_request_numbered(2), cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(open_number(&view, cx), None);

    switch_with("ctrl-tab", &view, cx);
    assert_eq!(open_number(&view, cx), Some(2));
}

#[gpui::test]
async fn the_switcher_pins_and_removes_the_highlighted_pull_request(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    open(&view, pull_request_numbered(1), cx);
    type_comment(&view, "Draft", cx);
    open(&view, pull_request_numbered(2), cx);
    assert!(cx.debug_bounds("in-progress-switcher").is_none());

    press_and_release("ctrl-tab ctrl-shift-tab ctrl-p", &view, cx);
    assert_eq!(listed_numbers(&view, cx), [2, 1]);
    assert!(cx.debug_bounds("in-progress-row-1").is_some());

    // The draft on the first pull request is only discarded when asked twice.
    cx.simulate_keystrokes("ctrl-tab ctrl-x");
    assert_eq!(listed_numbers(&view, cx), [2, 1]);
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(listed_numbers(&view, cx), [2]);
    view.read_with(cx, |view, cx| {
        let detail = view.detail.read(cx);
        assert!(!detail.has_unsent_draft(&pull_request_numbered(1).reference(), cx));
    });
    assert!(is_switcher_open(&view, cx));
}

#[gpui::test]
async fn row_buttons_unpin_and_remove_without_opening(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    open(&view, pull_request_numbered(1), cx);
    type_comment(&view, "Draft", cx);
    open(&view, pull_request_numbered(2), cx);
    press_and_release("ctrl-tab", &view, cx);

    let click = |selector: &'static str, cx: &mut VisualTestContext| {
        let bounds = cx.debug_bounds(selector).expect("button is shown");
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    };
    let is_pinned = |number, cx: &VisualTestContext| {
        view.read_with(cx, |view, _| {
            let entry = view
                .account
                .in_progress
                .list
                .get(&pull_request_numbered(number).reference());
            entry.is_some_and(|entry| entry.pinned)
        })
    };

    assert!(cx.debug_bounds("in-progress-unpin-1").is_none());
    cx.simulate_keystrokes("ctrl-p");
    assert!(is_pinned(1, cx));
    click("in-progress-unpin-1", cx);
    assert!(!is_pinned(1, cx));

    // The unsent draft takes a second click.
    click("in-progress-remove-1", cx);
    assert_eq!(listed_numbers(&view, cx), [2, 1]);
    click("in-progress-remove-1", cx);
    assert_eq!(listed_numbers(&view, cx), [2]);
    assert_eq!(open_number(&view, cx), Some(2));

    // Typing still searches.
    cx.simulate_input("nothing");
    assert!(cx.debug_bounds("in-progress-row-0").is_none());
    cx.simulate_keystrokes("cmd-a backspace");

    // Removing the open pull request lasts until it is opened again.
    click("in-progress-remove-0", cx);
    assert!(listed_numbers(&view, cx).is_empty());
    assert_eq!(open_number(&view, cx), Some(2));
    view.update(cx, |view, cx| view.sync_in_progress(cx));
    assert!(listed_numbers(&view, cx).is_empty());
    cx.simulate_keystrokes("escape");
    assert_eq!(open_number(&view, cx), None);
    open(&view, pull_request_numbered(2), cx);
    assert_eq!(listed_numbers(&view, cx), [2]);
}

#[gpui::test]
async fn a_refresh_drops_merged_pull_requests_but_not_their_drafts(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_workspace(cx, api.clone());
    open(&view, pull_request_numbered(1), cx);
    type_comment(&view, "Draft", cx);
    open(&view, pull_request_numbered(2), cx);
    open(&view, pull_request_numbered(3), cx);
    assert_eq!(listed_numbers(&view, cx), [3, 2, 1]);

    let merged = |number| PullRequest {
        state: PullRequestState::Merged,
        ..pull_request_numbered(number)
    };
    api.push_pull_requests_by_node_ids(Ok(vec![merged(1), merged(2)]));
    view.update(cx, |view, cx| view.refresh_in_progress(cx));
    cx.run_until_parked();

    assert_eq!(listed_numbers(&view, cx), [3, 1]);
}

#[gpui::test]
async fn the_list_and_its_drafts_survive_a_restart(cx: &mut TestAppContext) {
    // SQLite wakes futures from threads outside GPUI's test dispatcher.
    cx.executor().allow_parking();
    let directory = test_directory("restart");
    let database_path = directory.join("harbor.sqlite3");
    let store = cx
        .background_executor
        .spawn(async move { SqliteStore::connect(StorageConfig { database_path }).await })
        .await
        .expect("connect the test database");
    let api = Arc::new(FakeGitHubApi::default());

    let (view, visual) = open_workspace(cx, api.clone());
    view.update(visual, |view, cx| {
        view.account.login = Some("octocat".to_string());
        view.set_storage(store.clone(), cx);
        assert!(view.unsaved_in_progress(cx).is_none());
        view.load_in_progress(cx);
    });
    wait_for(&view, visual, |view| view.account.in_progress.is_loaded()).await;
    open(&view, pull_request_numbered(1), visual);
    type_comment(&view, "Not sent yet", visual);
    let (cache, unsaved) = view
        .update(visual, |view, cx| view.unsaved_in_progress(cx))
        .expect("the new entry is unsaved");
    visual
        .background_executor
        .spawn(async move { cache.save_in_progress(&unsaved).await })
        .await
        .expect("save the list");
    view.update(visual, |view, cx| {
        assert!(
            view.unsaved_in_progress(cx).is_some(),
            "a save counts once the workspace saw it succeed"
        );
    });

    let (view, visual) = open_workspace(cx, api);
    view.update(visual, |view, cx| {
        view.account.login = Some("octocat".to_string());
        view.set_storage(store, cx);
        view.load_in_progress(cx);
    });
    wait_for(&view, visual, |view| view.account.in_progress.is_loaded()).await;

    assert_eq!(listed_numbers(&view, visual), [1]);
    switch_with("ctrl-tab", &view, visual);
    assert_eq!(open_number(&view, visual), Some(1));
    view.read_with(visual, |view, cx| {
        let input = view.detail.read(cx).overview_comment_input_for_test();
        assert_eq!(input.read(cx).value(), "Not sent yet");
    });
    std::fs::remove_dir_all(directory).expect("remove the test database");
}

fn toggle_inbox(view: &Entity<AppView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.toggle_pull_request_inbox(&TogglePullRequestInbox, window, cx)
        })
    });
    cx.run_until_parked();
}

#[gpui::test]
async fn toggling_the_inbox_opens_and_lists_the_selected_pull_request(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    view.update(cx, |view, cx| {
        view.set_inbox_rows(vec![pull_request_numbered(5)], cx)
    });

    toggle_inbox(&view, cx);
    assert_eq!(open_number(&view, cx), Some(5));
    assert_eq!(listed_numbers(&view, cx), [5]);

    toggle_inbox(&view, cx);
    assert_eq!(open_number(&view, cx), None);
}

#[gpui::test]
async fn toggling_the_inbox_without_a_selection_opens_nothing(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_workspace(cx, api.clone());
    toggle_inbox(&view, cx);

    api.push_open_pull_requests(Ok(vec![pull_request_numbered(7)]));
    view.update(cx, |view, cx| view.reload_pull_request_inbox(cx));
    cx.run_until_parked();

    assert_eq!(
        view.read_with(cx, |view, _| view.selected_pull_request_number()),
        Some(7)
    );
    assert_eq!(open_number(&view, cx), None);
}

#[gpui::test]
async fn a_removed_pull_request_is_listed_again_when_its_inbox_loads_to_open_it(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_workspace(cx, api.clone());
    open(&view, pull_request_numbered(1), cx);
    view.update(cx, |view, cx| {
        let list = &mut view.account.in_progress.list;
        list.remove(&pull_request_numbered(1).reference());
        view.sync_in_progress(cx);
    });
    cx.simulate_keystrokes("escape");
    api.push_open_pull_requests(Ok(Vec::new()));
    view.update(cx, |view, cx| {
        view.load_pull_requests(RepoId::new("acme", "elsewhere"), cx)
    });
    cx.run_until_parked();
    assert!(listed_numbers(&view, cx).is_empty());

    api.push_open_pull_requests(Ok(vec![pull_request_numbered(1)]));
    view.update(cx, |view, cx| {
        view.select_pull_request_switcher_result(
            PullRequestSwitcherResult {
                inbox_index: None,
                pull_request: pull_request_numbered(1),
            },
            cx,
        );
    });
    cx.run_until_parked();

    assert_eq!(open_number(&view, cx), Some(1));
    assert_eq!(listed_numbers(&view, cx), [1]);
}

#[gpui::test]
async fn an_unreadable_list_is_reported_and_left_alone(cx: &mut TestAppContext) {
    // SQLite wakes futures from threads outside GPUI's test dispatcher.
    cx.executor().allow_parking();
    let directory = test_directory("unreadable");
    let database_path = directory.join("harbor.sqlite3");
    let store = cx
        .background_executor
        .spawn(async move {
            let store = SqliteStore::connect(StorageConfig { database_path }).await?;
            store
                .save_app_setting("in_progress.octocat", r#"[{"entry":"of another version"}]"#)
                .await?;
            Ok::<_, harbor_storage::StorageError>(store)
        })
        .await
        .expect("seed the test database");

    let (view, visual) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    view.update(visual, |view, cx| {
        view.account.login = Some("octocat".to_string());
        view.set_storage(store, cx);
        view.load_in_progress(cx);
    });
    wait_for(&view, visual, |view| !view.error_log.is_empty()).await;
    open(&view, pull_request_numbered(1), visual);

    assert_eq!(listed_numbers(&view, visual), [1]);
    view.update(visual, |view, cx| {
        assert!(view.unsaved_in_progress(cx).is_none());
    });
    std::fs::remove_dir_all(directory).expect("remove the test database");
}

async fn wait_for(
    view: &Entity<AppView>,
    cx: &mut VisualTestContext,
    condition: impl Fn(&AppView) -> bool,
) {
    for _ in 0..200 {
        cx.run_until_parked();
        if view.read_with(cx, |view, _| condition(view)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the condition was not met in time");
}

fn test_directory(name: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("test time")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "harbor-in-progress-{name}-{}-{nanos}",
        std::process::id()
    ))
}
