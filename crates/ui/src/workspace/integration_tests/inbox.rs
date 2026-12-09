use std::sync::Arc;

use gpui::{SystemNotificationResponse, TestAppContext, test::TestWindowExt};
use harbor_domain::{
    ChecksSummary, MergeState, PullRequest, PullRequestEnrichment, PullRequestState,
};
use harbor_github::{ConditionalFetch, PullRequestPage, PullRequestPageCursor};

use crate::{
    actions::OpenMarkdownLink,
    test_fixtures::pull_request,
    workspace::{PullRequestInboxCacheKey, PullRequestInboxMode, test_support::FakeGitHubApi},
};

use super::{enqueue_successful_detail_load, github_error, init_workspace_service_test};

#[gpui::test]
async fn inbox_refresh_works_from_the_shortcut_status_bar_and_palette(cx: &mut TestAppContext) {
    use crate::workspace::{AppView, test_support::open_workspace_window};
    use gpui::AppContext as _;

    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let pending = api.pending_open_pull_request_sections();
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::bind_keys(cx);
        cx.new(|cx| {
            let mut view = AppView::new_with_github_api(api.clone(), window, cx);
            view.repository_state
                .select_repository(pull_request.repo.clone());
            view.pull_request_inbox.pull_requests = vec![pull_request.clone()];
            view
        })
    });
    cx.refresh().expect("inbox should render");
    cx.simulate_keystrokes("cmd-r");
    cx.run_until_parked();
    cx.refresh().expect("refresh progress should render");
    assert_eq!(api.open_inbox_requests().len(), 1);
    assert!(cx.debug_bounds("inbox-refresh-progress").is_some());
    assert!(cx.debug_bounds("pull-request-inbox-list").is_some());
    assert!(cx.update(|window, _| window.try_find("refresh-pull-request-inbox").is_none()));
    assert!(!api.calls().iter().any(|call| call == "get_pull_request"));

    cx.simulate_keystrokes("cmd-r");
    cx.run_until_parked();
    assert_eq!(api.open_inbox_requests().len(), 1);

    pending
        .send(Err(github_error("connection failed")))
        .unwrap();
    cx.run_until_parked();
    cx.refresh()
        .expect("retry should render after a failed refresh");
    assert!(cx.debug_bounds("inbox-refresh-progress").is_none());
    assert!(cx.debug_bounds("pull-request-inbox-list").is_some());

    api.push_open_pull_requests(Ok(vec![pull_request.clone()]));
    cx.update(|window, cx| window.click("retry-inbox-refresh", cx));
    cx.run_until_parked();
    cx.refresh().expect("inbox should render after retry");
    assert_eq!(api.open_inbox_requests().len(), 2);
    assert!(cx.update(|window, _| window.try_find("retry-inbox-refresh").is_none()));

    api.push_open_pull_requests(Ok(vec![pull_request]));
    cx.simulate_keystrokes("cmd-k");
    cx.run_until_parked();
    cx.simulate_input("refresh inbox");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(api.open_inbox_requests().len(), 3);
    view.read_with(cx, |view, _| {
        assert!(view.pull_request_inbox.load.is_loaded())
    });
}

#[gpui::test]
async fn refresh_shortcut_refreshes_the_open_pull_request(cx: &mut TestAppContext) {
    use crate::workspace::{AppView, test_support::open_workspace_window};
    use gpui::AppContext as _;

    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    enqueue_successful_detail_load(&api, &pull_request);
    let (_, cx) = open_workspace_window(cx, |window, cx| {
        crate::bind_keys(cx);
        cx.new(|cx| {
            let mut view = AppView::new_with_github_api(api.clone(), window, cx);
            view.repository_state
                .select_repository(pull_request.repo.clone());
            view.pull_request_inbox.pull_requests = vec![pull_request];
            view.pull_request_inbox.set_visible(false);
            view
        })
    });
    cx.refresh().expect("pull request should render");
    cx.simulate_keystrokes("cmd-r");
    cx.run_until_parked();

    assert!(api.calls().iter().any(|call| call == "get_pull_request"));
    assert!(api.open_inbox_requests().is_empty());
}

#[gpui::test]
async fn inbox_shows_stack_position_without_loading_stack_details(cx: &mut TestAppContext) {
    use crate::workspace::{AppView, test_support::open_workspace_window};
    use gpui::AppContext as _;
    use harbor_domain::PullRequestStackMembership;
    use harbor_github::OpenPullRequestSections;

    let api = Arc::new(FakeGitHubApi::default());
    let standalone = pull_request();
    let mut stacked = standalone.clone();
    stacked.number += 1;
    stacked.node_id = "stacked-pr".into();
    stacked.stack = Some(PullRequestStackMembership {
        number: 41,
        position: 2,
        size: 4,
        base_ref: "main".into(),
    });
    api.push_open_pull_request_sections(Ok(OpenPullRequestSections {
        others: PullRequestPage {
            pull_requests: vec![standalone.clone(), stacked.clone()],
            total_count: Some(2),
            next_cursor: None,
        },
        ..Default::default()
    }));
    enqueue_successful_detail_load(&api, &standalone);
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx))
    });
    view.update(cx, |view, cx| {
        view.repository_state
            .select_repository(standalone.repo.clone());
        view.reload_pull_request_inbox(cx);
    });
    cx.run_until_parked();
    cx.refresh().expect("stacked inbox row should render");

    assert!(cx.debug_bounds("pr-stack-membership-8").is_some());
    assert!(cx.debug_bounds("pr-stack-membership-7").is_none());
    assert_eq!(api.open_inbox_requests().len(), 1);
    assert!(
        !api.calls()
            .iter()
            .any(|call| call == "get_pull_request_stack")
    );
}

#[gpui::test]
async fn author_chip_pages_the_matching_inbox(cx: &mut TestAppContext) {
    use harbor_domain::preferences::InboxSections;
    use harbor_domain::pull_request_filters::PullRequestFilterFacet;
    use harbor_github::{OpenPullRequestSections, PullRequestListFilter};

    let api = Arc::new(FakeGitHubApi::default());
    let first = pull_request();
    let mut second = first.clone();
    second.number += 1;
    let cursor = PullRequestPageCursor::GraphQl("next".into());
    api.push_open_pull_request_sections(Ok(OpenPullRequestSections {
        others: PullRequestPage {
            pull_requests: vec![first.clone()],
            total_count: Some(2),
            next_cursor: Some(cursor.clone()),
        },
        ..Default::default()
    }));
    api.push_pull_request_search_page(Ok(PullRequestPage {
        pull_requests: vec![second],
        total_count: Some(2),
        next_cursor: None,
    }));
    enqueue_successful_detail_load(&api, &first);
    let (view, cx) = init_workspace_service_test(cx, api.clone());
    view.update(cx, |view, cx| {
        view.repository_state.select_repository(first.repo.clone());
        view.toggle_pull_request_filter(PullRequestFilterFacet::Author, first.author.clone(), cx);
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| view.load_pull_request_inbox_page(2, cx));
    cx.run_until_parked();
    let qualifier = format!("author:\"{}\"", first.author);
    assert_eq!(
        api.open_inbox_requests(),
        vec![(InboxSections::default(), qualifier.clone())]
    );
    assert_eq!(
        api.pull_request_search_requests(),
        vec![(
            PullRequestListFilter::OpenOthers,
            qualifier,
            Some(cursor),
            25
        )]
    );
    view.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox.pull_requests.len(), 2);
        assert_eq!(view.visible_pull_request_indices(), vec![1]);
        assert_eq!(view.pull_request_inbox.pagination.current_page(), 2);
        assert!(!view.pull_request_inbox.has_next_page());
    });
    api.push_open_pull_requests(Ok(Vec::new()));
    view.update(cx, |view, cx| view.clear_pull_request_filters(cx));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.pull_request_inbox.pull_requests.is_empty())
    });
}

#[gpui::test]
async fn inbox_customization_reorders_locally_and_fetches_only_visible_sections(
    cx: &mut TestAppContext,
) {
    use crate::workspace::{AppView, test_support::open_workspace_window};
    use gpui::AppContext as _;
    use harbor_domain::preferences::{InboxSection, InboxSections};
    use harbor_github::{OpenPullRequestSections, PullRequestListFilter};

    let api = Arc::new(FakeGitHubApi::default());
    let review = pull_request();
    let mut authored = review.clone();
    authored.number += 1;
    authored.node_id = "authored".to_string();
    let mut other = review.clone();
    other.number += 2;
    other.node_id = "other".to_string();
    let page = |pull_request: &PullRequest| PullRequestPage {
        pull_requests: vec![pull_request.clone()],
        total_count: Some(1),
        next_cursor: None,
    };
    let cursor = PullRequestPageCursor::GraphQl("review page two".to_string());
    let response = OpenPullRequestSections {
        review_requested: PullRequestPage {
            total_count: Some(2),
            next_cursor: Some(cursor.clone()),
            ..page(&review)
        },
        authored: page(&authored),
        others: page(&other),
    };
    api.push_open_pull_request_sections(Ok(response));
    enqueue_successful_detail_load(&api, &review);
    let (view, cx) = open_workspace_window(cx, |window, cx| {
        crate::bind_keys(cx);
        cx.new(|cx| AppView::new_with_github_api(api.clone(), window, cx))
    });
    view.update(cx, |view, cx| {
        view.load_pull_requests(review.repo.clone(), cx)
    });
    cx.run_until_parked();

    cx.refresh().expect("render inbox");
    let button = cx.update(|window, _| window.find("inbox-display-options"));
    cx.simulate_click(button.bounds().center(), gpui::Modifiers::none());
    cx.refresh().expect("render inbox customization");
    assert!(cx.debug_bounds("inbox-customization-popover").is_some());

    let before = api.calls();
    let grip = cx
        .debug_bounds("inbox-section-grip-2")
        .expect("section grip")
        .center();
    cx.simulate_click(grip, gpui::Modifiers::none());
    cx.update(|window, cx| window.press("up", cx));
    cx.refresh().expect("render keyboard reorder");
    view.read_with(cx, |view, _| {
        assert_eq!(view.visible_pull_request_indices(), vec![0, 2, 1]);
    });

    let grip = cx
        .debug_bounds("inbox-section-grip-2")
        .expect("moved section grip")
        .center();
    let target = cx
        .debug_bounds("inbox-section-0")
        .expect("review section")
        .center();
    cx.update(|window, cx| window.drag(grip, target, cx));
    cx.run_until_parked();
    assert_eq!(api.calls(), before);
    view.read_with(cx, |view, _| {
        assert_eq!(view.visible_pull_request_indices(), vec![2, 0, 1]);
        assert_eq!(view.selected_pull_request_number(), Some(review.number));
    });

    cx.refresh().expect("render reordered inbox menu");
    let authored_row = cx
        .debug_bounds("inbox-section-1")
        .expect("authored section");
    cx.simulate_click(authored_row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(api.calls(), before);
    view.read_with(cx, |view, _| {
        assert_eq!(view.visible_pull_request_indices(), vec![2, 0]);
        assert_eq!(view.pull_request_inbox.total_count(), Some(3));
    });

    let mut another_review = review.clone();
    another_review.number += 3;
    another_review.node_id = "review-page-two".to_string();
    api.push_pull_request_page(Ok(PullRequestPage {
        total_count: Some(2),
        ..page(&another_review)
    }));
    cx.update(|window, cx| {
        window.click(("show-inbox-section", InboxSection::Others as usize), cx);
    });
    cx.run_until_parked();
    assert_eq!(api.calls(), before);
    cx.refresh().expect("render single visible section");
    assert_eq!(
        cx.update(|window, _| window
            .find(("show-inbox-section", InboxSection::ReviewRequests as usize))
            .disabled()),
        Some(true)
    );
    view.update(cx, |view, cx| view.load_pull_request_inbox_page(2, cx));
    cx.run_until_parked();
    assert_eq!(
        api.pull_request_page_requests(),
        vec![(PullRequestListFilter::NeedsReview, Some(cursor))]
    );
    view.read_with(cx, |view, _| {
        assert_eq!(view.visible_pull_request_indices(), vec![3]);
        assert_eq!(view.pull_request_inbox.pagination.current_page(), 2);
    });

    let before_reset = api.calls();
    cx.update(|window, cx| window.click("reset-inbox-layout", cx));
    cx.run_until_parked();
    assert_eq!(api.calls(), before_reset);
    assert_eq!(
        api.open_inbox_requests(),
        vec![(InboxSections::default(), String::new())]
    );
    view.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox_layout(), Default::default());
        assert_eq!(view.pull_request_inbox.total_count(), Some(4));
        assert_eq!(view.visible_pull_request_indices(), vec![3]);
    });
}

#[gpui::test]
async fn showing_an_uncached_section_fetches_only_it_and_keeps_the_open_pr(
    cx: &mut TestAppContext,
) {
    use harbor_domain::preferences::{InboxLayout, InboxSection, InboxSections};
    use harbor_github::{OpenPullRequestSections, PullRequestListFilter};

    let api = Arc::new(FakeGitHubApi::default());
    let review = pull_request();
    let mut authored = review.clone();
    authored.number += 1;
    authored.node_id = "authored".into();
    let page = |pull_request: &PullRequest| PullRequestPage {
        pull_requests: vec![pull_request.clone()],
        total_count: Some(1),
        next_cursor: None,
    };
    api.push_open_pull_request_sections(Ok(OpenPullRequestSections {
        review_requested: page(&review),
        ..Default::default()
    }));
    enqueue_successful_detail_load(&api, &review);
    let (view, cx) = init_workspace_service_test(cx, api.clone());
    view.update(cx, |view, cx| {
        view.preferences.value.set_inbox_layout(
            &review.repo,
            InboxLayout {
                sections: InboxSections {
                    authored: false,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        view.load_pull_requests(review.repo.clone(), cx);
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| view.open_pull_request(0, cx));
    cx.run_until_parked();

    let authored_request = api.push_pending_pull_request_page();
    let before = api.calls();
    view.update(cx, |view, cx| {
        view.update_pull_request_inbox_layout(
            |layout| layout.sections.set(InboxSection::Authored, true),
            cx,
        )
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.visible_pull_request_indices(), vec![0]);
        assert!(view.is_pull_request_open());
        assert!(view.selected.detail.details_load.is_loaded());
    });
    view.update(cx, |view, cx| {
        view.update_pull_request_inbox_layout(
            |layout| layout.sections.set(InboxSection::ReviewRequests, false),
            cx,
        )
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.visible_pull_request_indices().is_empty());
        assert_eq!(view.selected_pull_request_number(), Some(review.number));
        assert!(view.is_pull_request_open());
    });
    authored_request
        .send(Ok(page(&authored)))
        .expect("authored section still loading");
    cx.run_until_parked();
    assert_eq!(
        api.pull_request_page_requests(),
        vec![(PullRequestListFilter::Authored, None)]
    );
    assert_eq!(
        &api.calls()[before.len()..],
        ["list_repository_pull_requests"]
    );
    view.read_with(cx, |view, _| {
        assert_eq!(view.visible_pull_request_indices(), vec![1]);
        assert_eq!(view.pull_request_inbox.total_count(), Some(1));
        assert_eq!(view.selected_pull_request_number(), Some(review.number));
        assert!(view.selected.detail.details_load.is_loaded());
    });
}

#[gpui::test]
async fn loads_pull_request_inbox_success_from_service(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    api.push_open_pull_requests(Ok(vec![pull_request.clone()]));
    enqueue_successful_detail_load(&api, &pull_request);
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.load_pull_requests(pull_request.repo.clone(), cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox.pull_requests.len(), 1);
        assert_eq!(
            view.pull_request_inbox.pull_requests[0].number,
            pull_request.number
        );
        assert_eq!(
            view.pull_request_inbox.pull_requests[0].title,
            pull_request.title
        );
        assert_eq!(view.pull_request_inbox.load.error(), None);
        assert!(!view.pull_request_inbox.load.is_loading());
    });
    view_entity.update(cx, |view, cx| {
        view.prefetch_visible_pull_request_row_enrichments(0..1, cx);
    });
    cx.run_until_parked();
    super::assert_calls_unordered(
        api.calls(),
        vec![
            "list_open_pull_request_sections",
            "get_pull_request",
            "list_pull_request_files",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "list_pull_request_commits",
        ],
    );
}

#[gpui::test]
async fn closed_inbox_loads_and_enriches_twenty_five_rows_in_two_requests(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_requests = (1..=25)
        .map(|number| {
            let mut pull_request = pull_request();
            pull_request.number = number;
            pull_request.node_id = format!("pr-node-{number}");
            pull_request
        })
        .collect::<Vec<_>>();
    let enrichments = pull_requests
        .iter()
        .map(|pull_request| PullRequestEnrichment {
            node_id: pull_request.node_id.clone(),
            review_decision: pull_request.review_decision,
            merge_state: pull_request.merge_state,
            checks_summary: ChecksSummary {
                total: 1,
                passed: 0,
                failed: 1,
                pending: 0,
                skipped: 0,
            },
            merge_capabilities: pull_request.merge_capabilities,
        })
        .collect();
    api.push_light_pull_requests(Ok(ConditionalFetch::Modified {
        value: pull_requests.clone(),
        validator: None,
    }));
    api.push_pull_request_enrichments(Ok(enrichments));
    cx.update(|cx| cx.set_app_identity("com.kaanbiryol.harbor.tests", "Harbor"));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state
            .select_repository(pull_requests[0].repo.clone());
        view.pull_request_inbox
            .set_mode(PullRequestInboxMode::Closed);
        view.pull_request_inbox.pull_requests = pull_requests.clone();
        view.refresh_pull_requests_light(pull_requests[0].repo.clone(), cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox.pull_requests.len(), 25);
        assert!(
            view.pull_request_inbox
                .pull_requests
                .iter()
                .all(|pull_request| pull_request.checks_summary.failed == 1)
        );
    });
    assert_eq!(
        api.calls(),
        vec![
            "list_repository_pull_requests_light",
            "enrich_pull_requests_by_node_ids"
        ]
    );
    assert_eq!(api.light_pull_request_requests(), vec![(None, 25, false)]);
    let notifications = cx.shown_system_notifications();
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].title, "25 pull requests updated");
    assert_eq!(
        notifications[0].body,
        "#1 Checks failed: Add feature\n#2 Checks failed: Add feature\n#3 Checks failed: Add feature\nand 22 more"
    );
    view_entity.read_with(cx, |view, _| {
        assert!(view.account.notification_state.click_targets.is_empty());
    });
}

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
        view.repository_state
            .select_repository(first_pull_request.repo.clone());
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.pull_request_inbox.pull_requests =
            vec![first_pull_request.clone(), second_pull_request.clone()];
        view.refresh_pull_requests_light(first_pull_request.repo.clone(), cx);
    });
    cx.run_until_parked();

    let recorded = cx.shown_system_notifications();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].title, "Pull request updated #8");
    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.selected_pull_request()
                .map(|pull_request| pull_request.number),
            Some(first_pull_request.number)
        );
    });

    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: recorded[0].tag.clone(),
        action_id: None,
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.selected_pull_request()
                .map(|pull_request| pull_request.number),
            Some(8)
        );
    });
}

#[gpui::test]
async fn markdown_links_to_loaded_pull_requests_select_them(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let first_pull_request = pull_request();
    let mut second_pull_request = pull_request();
    second_pull_request.number = 8;
    second_pull_request.node_id = "pr-node-8".to_string();
    second_pull_request.url = "https://github.com/acme/app/pull/8".to_string();
    enqueue_successful_detail_load(&api, &second_pull_request);
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update_in(cx, |view, window, cx| {
        view.pull_request_inbox.pull_requests =
            vec![first_pull_request.clone(), second_pull_request.clone()];
        view.selection_state.reset_pull_request_index();
        view.open_markdown_link(
            &OpenMarkdownLink {
                url: "https://github.com/Acme/App/pull/8/files#diff-1".into(),
            },
            window,
            cx,
        );
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.selected_pull_request()
                .map(|pull_request| pull_request.number),
            Some(8)
        );
    });
}

#[gpui::test]
async fn all_open_lists_viewer_sections_first_and_pages_only_the_rest(cx: &mut TestAppContext) {
    use crate::workspace::PullRequestInboxListRow;
    use harbor_domain::pull_request_signals::PullRequestInboxGroup;
    use harbor_github::{OpenPullRequestSections, PullRequestListFilter};

    let api = Arc::new(FakeGitHubApi::default());
    let row = |number: u64| {
        let mut pull_request = pull_request();
        pull_request.number = number;
        pull_request.node_id = format!("pr-node-{number}");
        pull_request
    };
    let page = |pull_requests: Vec<PullRequest>, total_count, next_cursor| PullRequestPage {
        pull_requests,
        total_count: Some(total_count),
        next_cursor,
    };
    let cursor = PullRequestPageCursor::GraphQl("next".into());
    api.push_open_pull_request_sections(Ok(OpenPullRequestSections {
        review_requested: page(vec![row(1)], 1, None),
        // Requested from a team the author is in, so it is listed once, as a review request.
        authored: page(vec![row(1), row(2)], 2, None),
        others: page(vec![row(3)], 2, Some(cursor.clone())),
    }));
    enqueue_successful_detail_load(&api, &row(1));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.load_pull_requests(row(1).repo, cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox.total_count(), Some(4));
        assert!(view.pull_request_inbox.has_next_page());
        assert_eq!(
            view.pull_request_inbox_list_rows(),
            vec![
                PullRequestInboxListRow::Group(PullRequestInboxGroup::NeedsYourReview, 1),
                PullRequestInboxListRow::PullRequest(0),
                PullRequestInboxListRow::Group(PullRequestInboxGroup::YourPullRequests, 1),
                PullRequestInboxListRow::PullRequest(1),
                PullRequestInboxListRow::Group(PullRequestInboxGroup::EverythingElse, 1),
                PullRequestInboxListRow::PullRequest(2),
            ]
        );
    });

    api.push_pull_request_page(Ok(page(vec![row(4)], 2, None)));
    view_entity.update(cx, |view, cx| view.load_pull_request_inbox_page(2, cx));
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox_total_pages(), 2);
        assert_eq!(view.visible_pull_request_indices(), vec![3]);
        assert_eq!(view.selected_pull_request_number(), Some(4));
        assert!(!view.pull_request_inbox.has_next_page());
    });

    view_entity.update(cx, |view, cx| view.load_pull_request_inbox_page(1, cx));
    cx.run_until_parked();
    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.visible_pull_request_indices(), vec![0, 1, 2]);
    });
    assert_eq!(
        api.pull_request_page_requests(),
        vec![(PullRequestListFilter::OpenOthers, Some(cursor))]
    );
}

#[gpui::test]
async fn jumping_to_a_graphql_page_resumes_from_the_last_successful_cursor(
    cx: &mut TestAppContext,
) {
    use harbor_github::PullRequestListFilter;
    use harbor_sync::PullRequestInboxPageInfo;

    let api = Arc::new(FakeGitHubApi::default());
    let first = pull_request();
    let second_cursor = PullRequestPageCursor::GraphQl("second".into());
    let third_cursor = PullRequestPageCursor::GraphQl("third".into());
    let mut second = first.clone();
    second.number += 1;
    let mut third = second.clone();
    third.number += 1;
    api.push_pull_request_page(Ok(PullRequestPage {
        pull_requests: vec![second],
        total_count: Some(51),
        next_cursor: Some(third_cursor.clone()),
    }));
    api.push_pull_request_page(Err(github_error("gateway timeout")));
    api.push_pull_request_page(Ok(PullRequestPage {
        pull_requests: vec![third.clone()],
        total_count: Some(51),
        next_cursor: None,
    }));

    let (view, cx) = init_workspace_service_test(cx, api.clone());
    view.update(cx, |view, cx| {
        view.repository_state.select_repository(first.repo.clone());
        view.pull_request_inbox.pull_requests = vec![first];
        view.pull_request_inbox
            .set_page_info(PullRequestInboxPageInfo {
                total_count: Some(51),
                next_cursor: Some(second_cursor.clone()),
            });
        view.load_pull_request_inbox_page(3, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox.pagination.current_page(), 1);
        assert!(view.pull_request_inbox.page_load.error().is_some());
    });

    view.update(cx, |view, cx| view.load_pull_request_inbox_page(3, cx));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox.pagination.current_page(), 3);
        assert_eq!(view.selected_pull_request_number(), Some(third.number));
        assert!(view.pull_request_inbox.page_load.error().is_none());
    });
    assert_eq!(
        api.pull_request_page_requests(),
        [
            (PullRequestListFilter::OpenOthers, Some(second_cursor)),
            (
                PullRequestListFilter::OpenOthers,
                Some(third_cursor.clone())
            ),
            (PullRequestListFilter::OpenOthers, Some(third_cursor)),
        ]
    );
}

#[gpui::test]
async fn jumping_to_a_closed_page_requests_its_rest_page_directly(cx: &mut TestAppContext) {
    use harbor_sync::PullRequestInboxPageInfo;

    let api = Arc::new(FakeGitHubApi::default());
    let first = pull_request();
    let mut last = first.clone();
    last.number += 1;
    api.push_light_pull_request_page(Ok(ConditionalFetch::Modified {
        value: PullRequestPage {
            pull_requests: vec![last],
            total_count: None,
            next_cursor: None,
        },
        validator: None,
    }));
    api.push_pull_request_enrichments(Ok(Vec::new()));

    let (view, cx) = init_workspace_service_test(cx, api.clone());
    view.update(cx, |view, cx| {
        view.repository_state.select_repository(first.repo.clone());
        view.pull_request_inbox
            .set_mode(PullRequestInboxMode::Closed);
        view.pull_request_inbox.pull_requests = vec![first.clone()];
        view.pull_request_inbox
            .set_page_info(PullRequestInboxPageInfo {
                next_cursor: Some(PullRequestPageCursor::RestPage(2)),
                ..PullRequestInboxPageInfo::default()
            });
        view.account.inbox_cache.insert_count(
            PullRequestInboxCacheKey::new(first.repo, PullRequestInboxMode::Closed),
            51,
        );
        view.load_pull_request_inbox_page(3, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox.pagination.current_page(), 3);
        assert_eq!(view.pull_request_inbox.total_count(), Some(51));
        assert_eq!(view.visible_pull_request_indices(), vec![1]);
    });
    assert_eq!(
        api.light_pull_request_requests(),
        [(Some(PullRequestPageCursor::RestPage(3)), 25, false)]
    );
}

#[gpui::test]
async fn switching_inbox_mode_without_snapshot_does_not_reuse_visible_rows(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let open_pull_request = pull_request();
    let mut second_open_pull_request = pull_request();
    second_open_pull_request.number = 8;
    second_open_pull_request.node_id = "pr-node-8".to_string();
    second_open_pull_request.title = "Another open pull request".to_string();
    let mut closed_pull_request = pull_request();
    closed_pull_request.number = 9;
    closed_pull_request.node_id = "pr-node-9".to_string();
    closed_pull_request.title = "Closed pull request".to_string();
    closed_pull_request.state = PullRequestState::Closed;

    api.push_light_pull_request_page(Ok(ConditionalFetch::Modified {
        value: PullRequestPage {
            pull_requests: vec![closed_pull_request.clone()],
            total_count: Some(1),
            next_cursor: None,
        },
        validator: None,
    }));
    api.push_pull_request_enrichments(Ok(vec![enrichment(&closed_pull_request)]));
    enqueue_successful_detail_load(&api, &closed_pull_request);
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state
            .select_repository(open_pull_request.repo.clone());
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.pull_request_inbox.pull_requests =
            vec![open_pull_request.clone(), second_open_pull_request.clone()];
        view.account.inbox_cache.insert_count(
            PullRequestInboxCacheKey::new(
                open_pull_request.repo.clone(),
                PullRequestInboxMode::Closed,
            ),
            2,
        );

        view.select_pull_request_inbox_mode(PullRequestInboxMode::Closed, cx);

        assert_eq!(view.pull_request_inbox.mode(), PullRequestInboxMode::Closed);
        assert!(view.pull_request_inbox.pull_requests.is_empty());
        assert!(view.pull_request_inbox.load.is_loading());
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(view.pull_request_inbox.mode(), PullRequestInboxMode::Closed);
        assert_eq!(
            view.pull_request_inbox.pull_requests,
            vec![closed_pull_request.clone()]
        );
        assert_eq!(
            view.pull_request_inbox.pull_requests[0].state,
            PullRequestState::Closed
        );
        assert_eq!(view.pull_request_inbox.total_count(), Some(1));
    });
    assert_eq!(api.light_pull_request_requests(), vec![(None, 25, false)]);
    assert!(
        !api.calls()
            .iter()
            .any(|call| call.as_str() == "count_repository_pull_requests")
    );
}

#[gpui::test]
async fn switching_inbox_mode_with_snapshot_does_not_refetch(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let open_pull_request = pull_request();
    let mut closed_pull_request = pull_request();
    closed_pull_request.number = 9;
    closed_pull_request.node_id = "pr-node-9".to_string();
    closed_pull_request.state = PullRequestState::Closed;
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state
            .select_repository(open_pull_request.repo.clone());
        view.pull_request_inbox
            .set_mode(PullRequestInboxMode::Closed);
        view.pull_request_inbox.pull_requests = vec![closed_pull_request.clone()];
        view.cache_current_pull_request_inbox_snapshot();
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.pull_request_inbox.pull_requests = vec![open_pull_request.clone()];

        view.select_pull_request_inbox_mode(PullRequestInboxMode::Closed, cx);

        assert_eq!(
            view.pull_request_inbox.pull_requests,
            vec![closed_pull_request.clone()]
        );
        assert!(!view.pull_request_inbox.load.is_loading());
    });
    cx.run_until_parked();

    assert!(api.light_pull_request_requests().is_empty());
}

#[gpui::test]
async fn prefetches_all_inbox_counts_on_repository_load_without_loading_items(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    // One count per view, in `PullRequestInboxMode::ALL` order; closed is last.
    for count in [1, 2, 3, 5, 6, 7, 4] {
        api.push_pull_request_count(Ok(count));
    }
    api.push_open_pull_requests(Ok(vec![pull_request.clone()]));
    enqueue_successful_detail_load(&api, &pull_request);
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.inbox_ui.prefetch_counts = true;
        view.load_pull_requests(pull_request.repo.clone(), cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        let open_key =
            PullRequestInboxCacheKey::new(pull_request.repo.clone(), PullRequestInboxMode::Open);
        let closed_key =
            PullRequestInboxCacheKey::new(pull_request.repo.clone(), PullRequestInboxMode::Closed);
        let needs_review_key = PullRequestInboxCacheKey::new(
            pull_request.repo.clone(),
            PullRequestInboxMode::NeedsReview,
        );

        assert_eq!(view.account.inbox_cache.snapshot_count(&open_key), Some(1));
        assert_eq!(
            view.account.inbox_cache.snapshot_count(&closed_key),
            Some(4)
        );
        assert_eq!(
            view.account.inbox_cache.snapshot_count(&needs_review_key),
            Some(2)
        );
        assert!(view.account.inbox_cache.snapshot(&closed_key).is_none());
        assert!(
            view.account
                .inbox_cache
                .snapshot(&needs_review_key)
                .is_none()
        );
    });

    let calls = api.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.as_str() == "count_repository_pull_requests")
            .count(),
        PullRequestInboxMode::ALL.len()
    );
    assert!(
        !calls
            .iter()
            .any(|call| call.as_str() == "list_repository_pull_requests")
    );
}

#[gpui::test]
async fn reports_pull_request_inbox_failure_from_service(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    api.push_open_pull_requests(Err(github_error("inbox failed")));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.load_pull_requests(pull_request.repo.clone(), cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert!(view.pull_request_inbox.pull_requests.is_empty());
        assert!(
            view.pull_request_inbox
                .load
                .error()
                .is_some_and(|error| error.contains("inbox failed"))
        );
        assert_eq!(
            view.status,
            "Failed to load open pull requests from acme/app"
        );
        assert!(!view.pull_request_inbox.load.is_loading());
    });
    assert_eq!(api.calls(), vec!["list_open_pull_request_sections"]);
}

#[gpui::test]
async fn inbox_refresh_failure_keeps_existing_rows(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    api.push_open_pull_requests(Err(github_error("refresh failed")));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state
            .select_repository(pull_request.repo.clone());
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.pull_request_inbox.pull_requests = vec![pull_request.clone()];
        view.refresh_pull_requests(pull_request.repo.clone(), cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.pull_request_inbox.pull_requests,
            vec![pull_request.clone()]
        );
        assert!(
            view.pull_request_inbox
                .load
                .error()
                .is_some_and(|error| error.contains("refresh failed"))
        );
        assert_eq!(
            view.status,
            "Failed to load open pull requests from acme/app; showing existing data"
        );
        assert!(!view.pull_request_inbox.load.is_loading());
    });
    assert_eq!(api.calls(), vec!["list_open_pull_request_sections"]);
}

#[gpui::test]
async fn manual_inbox_refresh_forces_enrichment_without_clearing_selected_details(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    api.push_light_pull_requests(Ok(ConditionalFetch::Modified {
        value: vec![pull_request.clone()],
        validator: None,
    }));
    api.push_pull_request_enrichments(Ok(vec![enrichment(&pull_request)]));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state
            .select_repository(pull_request.repo.clone());
        view.pull_request_inbox
            .set_mode(PullRequestInboxMode::Closed);
        view.pull_request_inbox.pull_requests = vec![pull_request.clone()];
        view.selection_state.reset_pull_request_index();
        view.selected.detail.apply_details_success();
        view.selected.detail.commits_load.succeed();
        view.review_state.apply_reviews_success();
        view.refresh_pull_requests(pull_request.repo, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.calls(),
        vec![
            "list_repository_pull_requests_light",
            "enrich_pull_requests_by_node_ids"
        ]
    );
    view_entity.read_with(cx, |view, _| {
        assert!(view.selected.detail.details_ready());
        assert!(view.selected.detail.commits_load.is_finished());
        assert!(view.review_state.reviews_finished());
    });
}

#[gpui::test]
async fn visible_pull_request_rows_prefetch_merge_state_without_selection(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut pull_request = pull_request();
    pull_request.merge_state = Some(MergeState::Unknown);
    api.push_pull_request_enrichments(Ok(vec![PullRequestEnrichment {
        node_id: pull_request.node_id.clone(),
        review_decision: pull_request.review_decision,
        merge_state: Some(MergeState::Dirty),
        checks_summary: ChecksSummary {
            total: 1,
            passed: 0,
            failed: 1,
            pending: 0,
            skipped: 0,
        },
        merge_capabilities: pull_request.merge_capabilities,
    }]));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state
            .select_repository(pull_request.repo.clone());
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.pull_request_inbox.pull_requests = vec![pull_request.clone()];
        view.prefetch_visible_pull_request_row_enrichments(0..1, cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.pull_request_inbox.pull_requests[0].merge_state,
            Some(MergeState::Dirty)
        );
        assert_eq!(
            view.pull_request_inbox.pull_requests[0]
                .checks_summary
                .failed,
            1
        );
        assert!(view.selected.detail.files().is_empty());
    });
    assert_eq!(api.calls(), vec!["enrich_pull_requests_by_node_ids"]);
}

#[gpui::test]
async fn visible_pull_request_row_prefetch_only_attempts_each_head_once(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut pull_request = pull_request();
    pull_request.merge_state = Some(MergeState::Unknown);
    api.push_pull_request_enrichments(Err(github_error("enrichment failed")));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.repository_state
            .select_repository(pull_request.repo.clone());
        view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
        view.pull_request_inbox.pull_requests = vec![pull_request.clone()];
        view.prefetch_visible_pull_request_row_enrichments(0..1, cx);
        view.prefetch_visible_pull_request_row_enrichments(0..1, cx);
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["enrich_pull_requests_by_node_ids"]);
}

fn enrichment(pull_request: &PullRequest) -> PullRequestEnrichment {
    PullRequestEnrichment {
        node_id: pull_request.node_id.clone(),
        review_decision: pull_request.review_decision,
        merge_state: pull_request.merge_state,
        checks_summary: pull_request.checks_summary,
        merge_capabilities: pull_request.merge_capabilities,
    }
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

#[gpui::test]
async fn view_checks_notification_action_opens_the_checks_panel(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    enqueue_successful_detail_load(&api, &pull_request);
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| {
        view.pull_request_inbox.pull_requests = vec![pull_request.clone()];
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

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.selected_pull_request()
                .map(|pull_request| pull_request.number),
            Some(pull_request.number)
        );
        assert_eq!(view.active_tab, crate::actions::PanelTab::Checks);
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
        view.repository_state
            .select_repository(current.repo.clone());
        view.pull_request_inbox.pull_requests = vec![current.clone()];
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

    view_entity.read_with(cx, |view, _| {
        assert_eq!(
            view.repository_state.configured_repo(),
            Some(&harbor_domain::RepoId::new("acme", "api"))
        );
        assert_eq!(
            view.selected_pull_request()
                .map(|pull_request| pull_request.number),
            Some(42)
        );
        assert!(
            view.account
                .notification_state
                .pending_pull_request
                .is_none()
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
    view_entity.read_with(cx, |view, _| {
        assert!(
            view.account
                .notification_state
                .notification_inbox_unavailable
        );
    });
}

#[gpui::test]
async fn notification_inbox_actions_update_the_list_and_github(cx: &mut TestAppContext) {
    use harbor_domain::notifications::{
        NotificationReason, NotificationSubject, NotificationThread, NotificationThreadAction,
    };

    let thread = |id: &str| NotificationThread {
        id: id.to_string(),
        reason: NotificationReason::ReviewRequested,
        repo: harbor_domain::RepoId::new("acme", "api"),
        subject: NotificationSubject::Issue(3),
        title: "Crash on start".to_string(),
        updated_at: chrono::Utc::now(),
        unread: true,
    };
    let api = Arc::new(FakeGitHubApi::default());
    api.push_notification_threads(Ok(ConditionalFetch::Modified {
        value: vec![thread("1"), thread("2"), thread("3")],
        validator: None,
    }));
    let (view_entity, cx) = init_workspace_service_test(cx, api.clone());

    view_entity.update(cx, |view, cx| view.refresh_notification_inbox(cx));
    cx.run_until_parked();
    view_entity.update(cx, |view, cx| {
        assert_eq!(view.unread_notification_count(), 3);
        view.update_notification_thread("1".to_string(), NotificationThreadAction::MarkDone, cx);
        view.open_notification_thread("2", cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |view, cx| {
        let threads = view.account.notification_state.inbox_threads.clone();
        let ids = threads
            .iter()
            .flatten()
            .map(|thread| (thread.id.as_str().to_string(), thread.unread))
            .collect::<Vec<_>>();
        assert_eq!(ids, vec![("2".to_string(), false), ("3".to_string(), true)]);
        view.mark_all_notifications_read(cx);
        assert_eq!(view.unread_notification_count(), 0);
    });
    cx.run_until_parked();
    assert_eq!(
        api.calls(),
        vec![
            "list_notifications",
            "update_notification_thread:1:MarkDone",
            "update_notification_thread:2:MarkRead",
            "mark_all_notifications_read",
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
    view_entity.update(cx, |view, cx| view.refresh_notification_inbox(cx));
    cx.run_until_parked();

    view_entity.update(cx, |view, cx| {
        view.account.notification_state.review_request_count = Some(2);
        view.update_preferences(
            |preferences| preferences.notifications.check_interval = RefreshInterval::Manual,
            cx,
        );
        assert!(view.account.notification_state.inbox_threads.is_none());
        assert_eq!(view.account.notification_state.review_request_count, None);
        view.refresh_notification_inbox(cx);
    });
    cx.run_until_parked();

    assert_eq!(api.calls(), vec!["list_notifications"]);
}
