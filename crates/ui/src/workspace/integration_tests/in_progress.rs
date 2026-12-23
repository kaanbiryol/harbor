use std::sync::Arc;

use gpui::{AppContext, Entity, Focusable, Modifiers, TestAppContext, VisualTestContext};
use harbor_domain::{PullRequest, PullRequestState, RepoId};
use harbor_storage::{SqliteStore, StorageConfig};

use crate::{
    test_fixtures::{pull_request, pull_request_numbered},
    workspace::{
        AppView, GitHubAuthSource, GitHubAuthStatus, Overlay,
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

/// Presses `keys` with control held down, then lets go of it.
fn press_and_release(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_modifiers_change(CONTROL);
    cx.simulate_keystrokes(keys);
    cx.simulate_modifiers_change(Modifiers::default());
    cx.run_until_parked();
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

    press_and_release("ctrl-tab", cx);
    assert_eq!(open_number(&view, cx), Some(1));
    assert!(!is_switcher_open(&view, cx));

    press_and_release("ctrl-tab", cx);
    assert_eq!(open_number(&view, cx), Some(2));
    view.read_with(cx, |view, _| {
        assert_eq!(view.current_repository(), Some(&other_repository.repo));
    });
    assert!(listed_numbers(&view, cx).is_empty());
}

#[gpui::test]
async fn holding_control_walks_the_list_and_escape_cancels(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    for number in [1, 2, 3] {
        open(&view, pull_request_numbered(number), cx);
        type_comment(&view, "Draft", cx);
    }
    assert_eq!(listed_numbers(&view, cx), [3, 2, 1]);

    cx.simulate_modifiers_change(CONTROL);
    cx.simulate_keystrokes("ctrl-tab ctrl-tab");
    assert!(is_switcher_open(&view, cx));
    cx.simulate_keystrokes("ctrl-escape");
    cx.simulate_modifiers_change(Modifiers::default());
    assert_eq!(open_number(&view, cx), Some(3));
    assert!(!is_switcher_open(&view, cx));
    // Typing goes on where it was.
    let input = view.read_with(cx, |view, cx| {
        view.detail
            .read(cx)
            .overview_comment_input_for_test()
            .clone()
    });
    cx.update(|window, cx| {
        assert!(input.focus_handle(cx).is_focused(window));
    });

    press_and_release("ctrl-tab ctrl-tab", cx);
    assert_eq!(open_number(&view, cx), Some(1));
}

#[gpui::test]
async fn over_the_inbox_the_first_row_is_highlighted(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    open(&view, pull_request_numbered(1), cx);
    open(&view, pull_request_numbered(2), cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(open_number(&view, cx), None);

    press_and_release("ctrl-tab", cx);
    assert_eq!(open_number(&view, cx), Some(2));
}

#[gpui::test]
async fn the_switcher_pins_and_removes_the_highlighted_pull_request(cx: &mut TestAppContext) {
    let (view, cx) = open_workspace(cx, Arc::new(FakeGitHubApi::default()));
    open(&view, pull_request_numbered(1), cx);
    type_comment(&view, "Draft", cx);
    open(&view, pull_request_numbered(2), cx);
    assert!(cx.debug_bounds("in-progress-switcher").is_none());

    cx.simulate_modifiers_change(CONTROL);
    cx.simulate_keystrokes("ctrl-tab ctrl-shift-tab ctrl-p");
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
async fn a_refresh_drops_merged_pull_requests_but_not_their_drafts(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_workspace(cx, api.clone());
    open(&view, pull_request_numbered(1), cx);
    type_comment(&view, "Draft", cx);
    open(&view, pull_request_numbered(2), cx);
    view.update(cx, |view, cx| {
        view.work_on_pull_request(&pull_request_numbered(2).reference(), cx);
    });
    open(&view, pull_request_numbered(3), cx);
    assert_eq!(listed_numbers(&view, cx), [2, 1]);

    let merged = |number| PullRequest {
        state: PullRequestState::Merged,
        ..pull_request_numbered(number)
    };
    api.push_pull_requests_by_node_ids(Ok(vec![merged(1), merged(2)]));
    view.update(cx, |view, cx| view.refresh_in_progress(cx));
    cx.run_until_parked();

    assert_eq!(listed_numbers(&view, cx), [1]);
}

#[gpui::test]
async fn the_list_and_its_drafts_survive_a_restart(cx: &mut TestAppContext) {
    // SQLite wakes futures from threads outside GPUI's test dispatcher.
    cx.executor().allow_parking();
    let directory = test_directory();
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
        assert!(view.take_unsaved_in_progress(cx).is_none());
        view.load_in_progress(cx);
    });
    wait_for(&view, visual, |view| view.account.in_progress.is_loaded()).await;
    open(&view, pull_request_numbered(1), visual);
    type_comment(&view, "Not sent yet", visual);
    let (cache, unsaved) = view
        .update(visual, |view, cx| view.take_unsaved_in_progress(cx))
        .expect("the new entry is unsaved");
    visual
        .background_executor
        .spawn(async move { cache.save_in_progress(&unsaved).await })
        .await
        .expect("save the list");

    let (view, visual) = open_workspace(cx, api);
    view.update(visual, |view, cx| {
        view.account.login = Some("octocat".to_string());
        view.set_storage(store, cx);
        view.load_in_progress(cx);
    });
    wait_for(&view, visual, |view| view.account.in_progress.is_loaded()).await;

    assert_eq!(listed_numbers(&view, visual), [1]);
    press_and_release("ctrl-tab", visual);
    assert_eq!(open_number(&view, visual), Some(1));
    view.read_with(visual, |view, cx| {
        let input = view.detail.read(cx).overview_comment_input_for_test();
        assert_eq!(input.read(cx).value(), "Not sent yet");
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
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the condition was not met in time");
}

fn test_directory() -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("test time")
        .as_nanos();
    std::env::temp_dir().join(format!("harbor-in-progress-{}-{nanos}", std::process::id()))
}
