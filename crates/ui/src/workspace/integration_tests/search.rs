use std::{sync::Arc, time::Duration};

use gpui::{AppContext, TestAppContext, test::TestWindowExt};
use harbor_domain::{PullRequest, RepoId};
use harbor_github::{PullRequestListFilter, PullRequestPage, PullRequestPageCursor};
use harbor_sync::PullRequestInboxPageInfo;

use crate::{
    actions::OpenPullRequestSearch,
    test_fixtures::{pull_request, pull_request_numbered},
    workspace::{
        AppView, Overlay, PullRequestInboxMode,
        inbox::PullRequestSearchScope,
        switchers::PullRequestSwitcherResult,
        test_support::{FakeGitHubApi, open_workspace_window},
    },
};

use super::init_workspace_service_test;

#[gpui::test]
async fn empty_pull_request_search_lists_the_open_view_without_searching(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update(cx, |view, cx| {
        view.set_configured_repository(pull_request.repo.clone(), cx);
        view.set_inbox_rows(vec![pull_request.clone()], cx);
    });

    view.read_with(cx, |view, cx| {
        let results = view.pull_request_switcher_results(cx);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].inbox_index, Some(0));
        assert_eq!(results[0].pull_request.number, pull_request.number);
    });
    assert!(api.calls().is_empty());
}

#[gpui::test]
async fn loaded_pull_request_search_sends_requests_only_when_github_is_selected(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let first = pull_request();
    let mut second = first.clone();
    second.number = 42;
    second.title = "Authentication hardening".to_string();
    let mut remote = second.clone();
    remote.number = 43;
    api.push_pull_request_search_page(Ok(PullRequestPage {
        pull_requests: vec![remote],
        total_count: Some(1),
        next_cursor: None,
    }));

    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::bind_keys(cx);
        cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx))
    });
    view.update(cx, |view, cx| {
        view.set_configured_repository(first.repo.clone(), cx);
        view.set_inbox_rows(vec![first.clone()], cx);
        view.pull_request_inbox
            .set_page_info(PullRequestInboxPageInfo::default());
        view.pull_request_inbox.record_page(
            2,
            vec![first, second],
            PullRequestInboxPageInfo::default(),
        );
        cx.notify();
    });
    cx.update(|window, cx| {
        window.click("open-inbox-search", cx);
        window.input("#4", cx);
    });
    view.read_with(cx, |view, cx| {
        let results = view.pull_request_switcher_results(cx);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].pull_request.number, 42);
    });

    cx.update(|window, cx| {
        window.press("cmd-a", cx);
        window.input("https://github.com/acme/another-repo/pull/42", cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        assert!(view.pull_request_switcher_results(cx).is_empty());
    });
    assert!(!api.calls().iter().any(|call| call == "get_pull_request"));

    cx.update(|window, cx| {
        window.press("cmd-a", cx);
        window.input("AUTHENTICATION", cx);
    });
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        let results = view.pull_request_switcher_results(cx);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].pull_request.number, 42);
    });
    assert!(api.pull_request_search_requests().is_empty());

    cx.update(|window, cx| window.click("search-github-pull-requests", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.click("search-loaded-pull-requests", cx));
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    assert!(api.pull_request_search_requests().is_empty());

    cx.update(|window, cx| window.click("search-github-pull-requests", cx));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        let results = view.pull_request_switcher_results(cx);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].pull_request.number, 43);
    });
    assert_eq!(
        api.pull_request_search_requests(),
        vec![(
            PullRequestListFilter::Open,
            "AUTHENTICATION".into(),
            None,
            25
        )]
    );

    cx.update(|window, cx| {
        window.press("escape", cx);
        window.press("cmd-p", cx);
        window.input("AUTHENTICATION", cx);
    });
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        assert_eq!(
            view.pull_request_switcher_results(cx)[0]
                .pull_request
                .number,
            42
        );
    });
    assert_eq!(api.pull_request_search_requests().len(), 1);
}

#[gpui::test]
async fn searches_github_after_debounce_without_replacing_loaded_inbox(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let loaded_pull_request = pull_request();
    let mut search_result = pull_request();
    search_result.number = 99;
    search_result.title = "Authentication hardening".to_string();
    api.push_pull_request_search_page(Ok(PullRequestPage {
        pull_requests: vec![search_result.clone()],
        total_count: Some(1),
        next_cursor: None,
    }));
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update_in(cx, |view, window, cx| {
        view.set_configured_repository(loaded_pull_request.repo.clone(), cx);
        view.set_inbox_rows(vec![loaded_pull_request.clone()], cx);
        view.open_pull_request_search(&OpenPullRequestSearch, window, cx);
        view.set_pull_request_search_scope(PullRequestSearchScope::GitHub, window, cx);
        view.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_value("authentication", window, cx);
        });
        view.schedule_pull_request_search(cx);
    });
    cx.run_until_parked();
    assert!(api.calls().is_empty());
    view.read_with(cx, |view, cx| {
        assert!(view.pull_request_switcher_results(cx).is_empty());
        assert_eq!(
            view.pull_request_inbox.rows(),
            vec![loaded_pull_request.clone()]
        );
    });

    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();

    view.read_with(cx, |view, cx| {
        assert_eq!(view.pull_request_inbox.rows(), vec![loaded_pull_request]);
        assert_eq!(view.inbox_ui.search.results(), &[search_result]);
        assert_eq!(view.inbox_ui.search.total_count(), Some(1));
        assert!(!view.inbox_ui.search.is_loading());
        assert_eq!(view.pull_request_switcher_results(cx).len(), 1);
    });
    assert_eq!(api.calls(), vec!["search_repository_pull_requests"]);
    assert_eq!(
        api.pull_request_search_requests(),
        vec![(
            PullRequestListFilter::Open,
            "authentication".to_string(),
            None,
            25,
        )]
    );
}

#[gpui::test]
async fn opening_another_overlay_drops_the_search_and_its_results(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut search_result = pull_request();
    search_result.number = 99;
    api.push_pull_request_search_page(Ok(PullRequestPage {
        pull_requests: vec![search_result],
        total_count: Some(1),
        next_cursor: None,
    }));
    let (view, cx) = init_workspace_service_test(cx, api);

    view.update_in(cx, |view, window, cx| {
        view.set_configured_repository(pull_request().repo, cx);
        view.open_pull_request_search(&OpenPullRequestSearch, window, cx);
        view.set_pull_request_search_scope(PullRequestSearchScope::GitHub, window, cx);
        view.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_value("authentication", window, cx);
        });
        view.schedule_pull_request_search(cx);
    });
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        assert_eq!(view.inbox_ui.search.results().len(), 1);
        view.open_overlay(Overlay::CommandPalette, cx);
        assert!(!view.is_overlay_open(Overlay::PullRequestSearch));
        assert!(view.inbox_ui.search.results().is_empty());
    });
}

#[gpui::test]
async fn changing_search_query_cancels_the_superseded_request(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_search_page(Ok(PullRequestPage {
        pull_requests: Vec::new(),
        total_count: Some(0),
        next_cursor: None,
    }));
    let pull_request = pull_request();
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update_in(cx, |view, window, cx| {
        view.set_configured_repository(pull_request.repo.clone(), cx);
        view.open_pull_request_search(&OpenPullRequestSearch, window, cx);
        view.set_pull_request_search_scope(PullRequestSearchScope::GitHub, window, cx);
        view.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_value("auth", window, cx);
        });
        view.schedule_pull_request_search(cx);
        view.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_value("authentication", window, cx);
        });
        view.schedule_pull_request_search(cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["search_repository_pull_requests"]);
    assert_eq!(
        api.pull_request_search_requests()[0].1,
        "authentication".to_string()
    );
}

#[gpui::test]
async fn paginates_github_pull_request_search_results(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let first = pull_request();
    let mut second = pull_request();
    second.number = 8;
    api.push_pull_request_search_page(Ok(PullRequestPage {
        pull_requests: vec![first.clone()],
        total_count: Some(2),
        next_cursor: Some(PullRequestPageCursor::GraphQl("next".to_string())),
    }));
    api.push_pull_request_search_page(Ok(PullRequestPage {
        pull_requests: vec![second.clone()],
        total_count: Some(2),
        next_cursor: None,
    }));
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update_in(cx, |view, window, cx| {
        view.set_configured_repository(first.repo.clone(), cx);
        view.pull_request_inbox
            .set_mode(PullRequestInboxMode::Closed);
        view.open_pull_request_search(&OpenPullRequestSearch, window, cx);
        view.set_pull_request_search_scope(PullRequestSearchScope::GitHub, window, cx);
        view.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_value("feature", window, cx);
        });
        view.schedule_pull_request_search(cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        view.load_more_pull_request_search_results(cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert_eq!(view.inbox_ui.search.results(), &[first, second]);
        assert!(view.inbox_ui.search.next_cursor().is_none());
    });
    assert_eq!(
        api.pull_request_search_requests(),
        vec![
            (
                PullRequestListFilter::Closed,
                "feature".to_string(),
                None,
                25,
            ),
            (
                PullRequestListFilter::Closed,
                "feature".to_string(),
                Some(PullRequestPageCursor::GraphQl("next".to_string())),
                25,
            ),
        ]
    );
}

#[gpui::test]
async fn pasted_pull_request_link_opens_a_pull_request_from_another_repository(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let current = pull_request();
    let mut linked = pull_request();
    linked.repo = RepoId::new("acme", "API");
    linked.number = 42;
    linked.node_id = "pr-node-42".to_string();
    // The client answers with the repository as the link spells it.
    let mut as_linked = linked.clone();
    as_linked.repo = RepoId::new("acme", "api");
    api.push_pull_request_detail(Ok(as_linked));
    api.push_repository_lookup(Ok(linked.repo.clone()));
    api.push_open_pull_requests(Ok(Vec::new()));
    super::enqueue_successful_detail_load(&api, &linked);
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update_in(cx, |view, window, cx| {
        view.set_configured_repository(current.repo.clone(), cx);
        view.set_inbox_rows(vec![current.clone()], cx);
        view.open_pull_request_search(&OpenPullRequestSearch, window, cx);
        view.set_pull_request_search_scope(PullRequestSearchScope::GitHub, window, cx);
        view.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_value("https://github.com/acme/api/pull/42/files", window, cx);
        });
        view.schedule_pull_request_search(cx);
    });
    cx.run_until_parked();

    let result = view.read_with(cx, |view, cx| {
        let results = view.pull_request_switcher_results(cx);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].inbox_index, None);
        results[0].clone()
    });
    assert_eq!(api.calls(), vec!["get_pull_request", "get_repository"]);

    view.update(cx, |view, cx| {
        view.select_pull_request_switcher_result(result, cx)
    });
    cx.run_until_parked();

    view.read_with(cx, |view, cx| {
        assert_eq!(view.repository_state.configured_repo(), Some(&linked.repo));
        assert_eq!(
            view.selected_pull_request(cx)
                .map(|pull_request| pull_request.number),
            Some(42)
        );
    });
}

#[gpui::test]
async fn search_opens_a_pull_request_whose_inbox_was_left_on_a_later_page(cx: &mut TestAppContext) {
    let (view, cx) = init_workspace_service_test(cx, Arc::new(FakeGitHubApi::default()));
    let current = pull_request();
    let in_other_repository = |number| PullRequest {
        repo: RepoId::new("acme", "api"),
        ..pull_request_numbered(number)
    };

    view.update(cx, |view, cx| {
        view.set_configured_repository(RepoId::new("acme", "api"), cx);
        view.set_inbox_rows(vec![in_other_repository(1)], cx);
        view.pull_request_inbox
            .set_page_info(PullRequestInboxPageInfo::default());
        view.pull_request_inbox.record_page(
            2,
            vec![in_other_repository(1), in_other_repository(2)],
            PullRequestInboxPageInfo::default(),
        );
        view.pull_request_inbox.select_page(2);
        view.load_pull_requests(current.repo.clone(), cx);
        view.set_inbox_rows(vec![current.clone()], cx);
    });

    view.update(cx, |view, cx| {
        view.select_pull_request_switcher_result(
            PullRequestSwitcherResult {
                pull_request: in_other_repository(7),
                inbox_index: None,
            },
            cx,
        );
        assert!(view.is_pull_request_open());
        assert_eq!(view.pull_request_inbox.pagination().current_page(), 2);
        assert_eq!(
            view.selected_pull_request(cx)
                .map(|pull_request| (pull_request.repo.name.as_str(), pull_request.number)),
            Some(("api", 7))
        );
    });
}

#[gpui::test]
async fn inbox_refresh_keeps_a_pull_request_opened_from_search(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let current = pull_request();
    let mut searched = pull_request();
    searched.number = 42;
    searched.node_id = "pr-node-42".to_string();
    api.push_pull_request_detail(Ok(searched.clone()));
    api.push_repository_lookup(Ok(searched.repo.clone()));
    super::enqueue_successful_detail_load(&api, &searched);
    let (view, cx) = init_workspace_service_test(cx, api.clone());

    view.update_in(cx, |view, window, cx| {
        view.set_configured_repository(current.repo.clone(), cx);
        view.set_inbox_rows(vec![current.clone()], cx);
        view.open_pull_request_search(&OpenPullRequestSearch, window, cx);
        view.set_pull_request_search_scope(PullRequestSearchScope::GitHub, window, cx);
        view.inbox_ui.search_input.update(cx, |input, cx| {
            input.set_value("https://github.com/acme/app/pull/42", window, cx);
        });
        view.schedule_pull_request_search(cx);
    });
    cx.run_until_parked();
    let result = view.read_with(cx, |view, cx| {
        view.pull_request_switcher_results(cx)[0].clone()
    });
    view.update(cx, |view, cx| {
        view.select_pull_request_switcher_result(result, cx)
    });
    cx.run_until_parked();

    api.push_open_pull_requests(Ok(vec![current.clone()]));
    view.update(cx, |view, cx| view.reload_pull_request_inbox(cx));
    cx.run_until_parked();

    view.read_with(cx, |view, cx| {
        assert_eq!(
            view.selected_pull_request(cx)
                .map(|pull_request| pull_request.number),
            Some(42)
        );
    });
}
