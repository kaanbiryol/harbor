use std::sync::Arc;

use gpui::{
    App, AppContext, AssetLogger, Context, Entity, Modifiers, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext,
    http_client::{AsyncBody, FakeHttpClient, Response},
    point, px,
    test::TestWindowExt,
};
use harbor_domain::{
    Label, MergeQueueState, MergeState, PullRequest, PullRequestComment, PullRequestCommit,
    PullRequestMetadataOptions, PullRequestPerson, PullRequestReview, PullRequestReviewState,
    PullRequestState, ReviewDecision, ReviewThreadState,
};

use crate::actions::{ConfirmMergePullRequest, OpenApproveCommentDialog, PanelTab};
use crate::comment_images::{CommentImage, MAX_DOWNLOAD_BYTES};
use crate::gpui_component::{WindowExt, text::TextViewState};
use crate::pull_request_detail::PullRequestDetailView;
use crate::test_fixtures::{gif, pull_request, review_thread, test_time};
use crate::test_support::{FakeGitHubApi, init_test_theme, open_detail_view, open_detail_window};

/// Opens `pull_request` on the overview tab, with `setup` run before the first frame.
fn open_overview(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
    pull_request: PullRequest,
    setup: impl FnOnce(&mut PullRequestDetailView, &mut Context<PullRequestDetailView>),
) -> (Entity<PullRequestDetailView>, &mut VisualTestContext) {
    open_detail_window(cx, api, |detail, cx| {
        detail.set_pull_request(Some(pull_request));
        detail.active_tab = PanelTab::Overview;
        setup(detail, cx);
    })
}

/// Opens `pull_request` on the overview tab with its details, commits and reviews loaded.
fn open_loaded_overview(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
    pull_request: PullRequest,
) -> (Entity<PullRequestDetailView>, &mut VisualTestContext) {
    open_overview(cx, api, pull_request, |detail, _| {
        detail.selected.detail.apply_details_success();
        detail.selected.detail.commits_load.succeed();
        detail.selected.reviews.apply_reviews_success();
    })
}

/// Changes the open pull request the way a refreshed inbox row would.
fn edit_pull_request(
    detail: &mut PullRequestDetailView,
    edit: impl FnOnce(&mut PullRequest),
    cx: &mut Context<PullRequestDetailView>,
) {
    let mut pull_request = detail
        .selected_pull_request()
        .cloned()
        .expect("a pull request is open");
    edit(&mut pull_request);
    detail.keep_pull_request(Some(pull_request), cx);
}

#[gpui::test]
async fn overview_markdown_state_survives_virtual_row_recreation(cx: &mut TestAppContext) {
    let (view, cx) = open_detail_view(cx, Arc::new(FakeGitHubApi::default()));
    view.update(cx, |detail, cx| {
        let first =
            detail.ensure_overview_markdown_state("comment:1".to_string(), "first body", cx);
        let reused =
            detail.ensure_overview_markdown_state("comment:1".to_string(), "first body", cx);
        let updated =
            detail.ensure_overview_markdown_state("comment:1".to_string(), "updated body", cx);

        assert_eq!(first.entity_id(), reused.entity_id());
        assert_eq!(first.entity_id(), updated.entity_id());
        assert_eq!(
            detail.overview_state.markdown_state_source("comment:1"),
            Some("updated body")
        );
    });
}

#[gpui::test]
async fn deeply_nested_descriptions_and_comments_render_as_plain_text(cx: &mut TestAppContext) {
    let nested = "> ".repeat(2_000);
    let mut pull_request = pull_request();
    pull_request.body = Some(nested.clone());
    let (view, cx) = open_loaded_overview(cx, Arc::new(FakeGitHubApi::default()), pull_request);
    view.update(cx, |detail, cx| {
        detail.ensure_overview_markdown_state("comment:1".to_string(), &nested, cx);
    });

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
}

fn frame_count(uri: &'static str, cx: &mut App) -> Option<usize> {
    let image = cx.fetch_asset::<AssetLogger<CommentImage>>(&uri.into())?;
    image.ok().map(|image| image.frame_count())
}

#[gpui::test]
async fn comment_images_load_over_https_within_limits(cx: &mut TestAppContext) {
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let client = FakeHttpClient::create({
        let requests = requests.clone();
        move |request| {
            let uri = request.uri().to_string();
            requests
                .lock()
                .expect("requests mutex should not be poisoned")
                .push(uri.clone());
            async move {
                let response = Response::builder();
                Ok(match uri.as_str() {
                    "https://a.test/redirect" => response
                        .status(302)
                        .header("location", "http://127.0.0.1:9999/admin")
                        .body(AsyncBody::empty())?,
                    "https://a.test/moved" => response
                        .status(302)
                        .header("location", "/small.gif")
                        .body(AsyncBody::empty())?,
                    "https://a.test/bomb.gif" => response.body(gif(2000, 40).into())?,
                    "https://a.test/huge.gif" => response.body(gif(u16::MAX, 1).into())?,
                    "https://a.test/heavy" => {
                        response.body(vec![0; MAX_DOWNLOAD_BYTES as usize + 1].into())?
                    }
                    _ => response.body(gif(10, 3).into())?,
                })
            }
        }
    });
    cx.update(|cx| cx.set_http_client(client));
    let mut pull_request = pull_request();
    pull_request.body = Some(
        [
            "https://a.test/redirect",
            "https://a.test/moved",
            "https://a.test/bomb.gif",
            "https://a.test/huge.gif",
            "https://a.test/heavy",
            "http://127.0.0.1:9999/image.png",
            "data:image/gif;base64,R0lGODlhAQABAAAAACw=",
        ]
        .map(|uri| format!("![image]({uri})"))
        .join(" "),
    );
    let (view, cx) = open_loaded_overview(cx, Arc::new(FakeGitHubApi::default()), pull_request);
    for _ in 0..3 {
        cx.refresh().expect("test window should refresh");
        cx.run_until_parked();
    }

    cx.update(|_, cx| {
        assert_eq!(frame_count("https://a.test/moved", cx), Some(3));
        assert_eq!(frame_count("https://a.test/bomb.gif", cx), Some(1));
        for refused in [
            "https://a.test/redirect",
            "https://a.test/huge.gif",
            "https://a.test/heavy",
            "http://127.0.0.1:9999/image.png",
            "data:image/gif;base64,R0lGODlhAQABAAAAACw=",
        ] {
            assert_eq!(frame_count(refused, cx), None, "{refused}");
        }
    });
    let mut requests = std::mem::take(
        &mut *requests
            .lock()
            .expect("requests mutex should not be poisoned"),
    );
    requests.retain(|uri| !uri.starts_with("https://github.com/"));
    requests.sort();
    assert_eq!(
        requests,
        [
            "https://a.test/bomb.gif",
            "https://a.test/heavy",
            "https://a.test/huge.gif",
            "https://a.test/moved",
            "https://a.test/redirect",
            "https://a.test/small.gif",
        ]
    );

    view.update(cx, |detail, cx| {
        detail.show_pull_request(crate::test_fixtures::pull_request_numbered(8), cx)
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert!(!cx.has_asset::<AssetLogger<CommentImage>>(&"https://a.test/moved".into()));
    });
}

#[gpui::test]
async fn overview_uses_skeletons_until_initial_data_finishes(cx: &mut TestAppContext) {
    let mut pull_request = pull_request();
    pull_request.merge_capabilities.queue_state = MergeQueueState::Disabled;
    let (_view, cx) = open_overview(
        cx,
        Arc::new(FakeGitHubApi::default()),
        pull_request,
        |detail, _| detail.selected.detail.apply_details_success(),
    );

    cx.refresh().expect("test window should refresh");
    let description_loading = cx
        .debug_bounds("pull-request-overview-description-loading")
        .expect("description skeleton should render while overview loads");
    let activity_loading = cx
        .debug_bounds("pull-request-overview-activity-loading")
        .expect("activity loader should render");
    assert!(activity_loading.size.height > px(28.0));
    assert!(activity_loading.size.height <= px(112.0));
    assert!(
        activity_loading.origin.y >= description_loading.origin.y + description_loading.size.height
    );
    assert!(
        activity_loading.origin.y
            <= description_loading.origin.y + description_loading.size.height + px(16.0)
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-loading-row-1")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_none()
    );
    assert!(cx.debug_bounds("pull-request-overview-panel").is_some());
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-sidebar-loading")
            .is_some()
    );
    assert!(cx.debug_bounds("pull-request-overview-sidebar").is_some());
    assert!(cx.debug_bounds("pull-request-header-actions").is_some());
    assert!(cx.debug_bounds("approve-pr-shortcut").is_some());
    assert_eq!(
        cx.update(|window, _| window.find("approve-pr-primary").disabled()),
        Some(true)
    );
    assert_eq!(
        cx.update(|window, _| window.find("merge-pr-primary").disabled()),
        Some(true)
    );
    assert!(cx.debug_bounds("pull-request-panel-tabs").is_some());
    assert!(
        cx.debug_bounds("pull-request-overview-comment-input")
            .is_none()
    );
}

#[gpui::test]
async fn overview_waits_for_slow_reviews_and_shows_terminal_errors(cx: &mut TestAppContext) {
    let (view_entity, cx) = open_overview(
        cx,
        Arc::new(FakeGitHubApi::default()),
        pull_request(),
        |detail, cx| {
            detail.selected.detail.apply_details_success();
            detail.selected.detail.commits_load.succeed();
            detail.selected.reviews.start_reviews_load();
            detail.replace_loaded_review_threads(
                vec![review_thread(ReviewThreadState::Unresolved)],
                cx,
            );
        },
    );

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh while reviews are still loading");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_some()
    );
    let loading_sidebar = cx.debug_bounds("pull-request-overview-sidebar").unwrap();
    let loading_actions = cx.debug_bounds("pull-request-header-actions").unwrap();
    let loading_metadata = cx.debug_bounds("pull-request-header-metadata").unwrap();
    assert!(cx.debug_bounds("overview-tab-unresolved-count").is_none());

    view_entity.update(cx, |detail, cx| {
        edit_pull_request(
            detail,
            |pull_request| {
                pull_request.merge_capabilities.queue_state = MergeQueueState::Enabled;
                pull_request.merge_capabilities.viewer_can_queue = true;
            },
            cx,
        );
        detail
            .selected
            .reviews
            .apply_reviews_failure("Failed to load review history");
        cx.notify();
    });
    cx.refresh()
        .expect("test window should refresh after the review load finishes");
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );
    assert_eq!(
        cx.debug_bounds("pull-request-overview-sidebar"),
        Some(loading_sidebar)
    );
    let ready_actions = cx.debug_bounds("pull-request-header-actions").unwrap();
    assert_eq!(ready_actions.right(), loading_actions.right());
    assert_eq!(ready_actions.top(), loading_actions.top());
    assert_eq!(
        cx.debug_bounds("pull-request-header-metadata"),
        Some(loading_metadata)
    );
    assert!(cx.debug_bounds("overview-tab-unresolved-count").is_some());
    assert!(cx.debug_bounds("approve-pr-shortcut").is_some());
    assert_ne!(
        cx.update(|window, _| window.find("approve-pr-primary").disabled()),
        Some(true)
    );
}

#[gpui::test]
async fn overview_reveals_content_together_after_pull_request_switch(cx: &mut TestAppContext) {
    let mut first_pull_request = pull_request();
    first_pull_request.body = Some("First description".to_string());
    let mut second_pull_request = pull_request();
    second_pull_request.number = 8;
    second_pull_request.head_sha = "def456".to_string();
    let (view_entity, cx) = open_overview(
        cx,
        Arc::new(FakeGitHubApi::default()),
        first_pull_request.clone(),
        |detail, _| {
            detail.selected.detail.apply_details_success();
            detail.selected.detail.files_load.succeed();
            detail.selected.detail.commits_load.succeed();
            detail.selected.reviews.apply_reviews_success();
        },
    );

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );

    view_entity.update(cx, |detail, cx| {
        detail.cache_current_pull_request_detail_snapshot();
        detail.overview_state.cache_current_content();
        detail.keep_pull_request(Some(second_pull_request.clone()), cx);
        detail.clear_selected_pull_request_detail_state(cx);
        detail.selected.detail.details_load.start();
        detail.selected.detail.files_load.start();
        detail.selected.detail.commits_load.succeed();
        detail.selected.reviews.apply_reviews_success();
        cx.notify();
    });

    cx.refresh()
        .expect("test window should refresh after switching pull requests");
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_some()
    );
    assert!(cx.debug_bounds("pull-request-overview-activity").is_some());
    assert!(
        cx.debug_bounds("pull-request-overview-activity-loading-row-1")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-sidebar-loading")
            .is_some()
    );
    assert!(cx.debug_bounds("pull-request-merge-readiness").is_none());

    second_pull_request.body = Some(
        "## Second description\n\nThis content arrives with pull request metadata.".to_string(),
    );
    view_entity.update(cx, |detail, cx| {
        edit_pull_request(
            detail,
            |pull_request| {
                pull_request.body = second_pull_request.body.clone();
            },
            cx,
        );
        detail.selected.detail.apply_details_success();
        cx.notify();
    });

    cx.refresh()
        .expect("test window should refresh after metadata loads");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_none()
    );

    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-sidebar-loading")
            .is_some()
    );

    view_entity.update(cx, |detail, cx| {
        detail.selected.detail.files_load.succeed();
        cx.notify();
    });
    cx.refresh()
        .expect("test window should refresh after changed files load");
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );
    let description = cx
        .debug_bounds("pull-request-overview-description")
        .expect("parsed description should render before activity");
    let activity_header = cx
        .debug_bounds("pull-request-overview-activity-header")
        .expect("activity should render after description parsing");
    assert!(
        activity_header.origin.y >= description.origin.y + description.size.height,
        "activity should start below the fully laid out description"
    );
    assert!(
        cx.debug_bounds("pull-request-overview-sidebar-loading")
            .is_none()
    );
    assert!(cx.debug_bounds("pull-request-merge-readiness").is_some());

    view_entity.update(cx, |detail, cx| {
        detail.cache_current_pull_request_detail_snapshot();
        detail.show_pull_request(first_pull_request, cx);
    });
    cx.refresh()
        .expect("cached overview should render without another parsing turn");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );

    view_entity.update(cx, |detail, cx| {
        detail.cache_current_pull_request_detail_snapshot();
        detail.show_pull_request(second_pull_request, cx);
    });
    cx.refresh()
        .expect("second cached overview should render without another parsing turn");
    assert!(
        cx.debug_bounds("pull-request-overview-description-loading")
            .is_none()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );
}

#[gpui::test]
async fn long_overview_descriptions_share_the_virtualized_overview_scroll(cx: &mut TestAppContext) {
    let mut pull_request = pull_request();
    pull_request.body = Some("description paragraph\n\n".repeat(400));
    let (view_entity, cx) =
        open_loaded_overview(cx, Arc::new(FakeGitHubApi::default()), pull_request);

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");

    assert!(
        cx.debug_bounds("pull-request-overview-description-block-0")
            .is_some(),
        "the first visible markdown block should render"
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description-block-100")
            .is_none(),
        "offscreen markdown blocks should not render"
    );
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_none(),
        "activity should follow the full description in the same list"
    );

    view_entity.update(cx, |detail, cx| {
        assert!(detail.overview_state.description_block_count() > 100);
        detail
            .overview_state
            .list_state
            .scroll_to(gpui::ListOffset {
                item_ix: 101,
                offset_in_item: px(0.0),
            });
        cx.notify();
    });
    cx.refresh()
        .expect("test window should refresh after scrolling the description");

    assert!(
        cx.debug_bounds("pull-request-overview-description-block-100")
            .is_some(),
        "scrolling the overview should reveal later markdown blocks"
    );
    assert!(
        cx.debug_bounds("pull-request-overview-description")
            .is_none(),
        "the description header should leave the viewport with the shared scroll"
    );
}

#[gpui::test]
async fn overview_panel_renders_description_and_editable_metadata(cx: &mut TestAppContext) {
    let mut pull_request = pull_request();
    pull_request.body = Some("## summary\n\n- Adds a focused fixture".to_string());
    pull_request.unresolved_threads = 5;
    pull_request.labels = vec![Label {
        name: "needs-review".to_string(),
        color: Some("34d399".to_string()),
    }];
    let unresolved_thread = review_thread(ReviewThreadState::Unresolved);
    let mut resolved_thread = review_thread(ReviewThreadState::Resolved);
    resolved_thread.id = "thread-resolved".to_string();
    resolved_thread.path = "src/resolved.rs".to_string();
    resolved_thread.comments[0].id = "comment-resolved".to_string();
    let (view_entity, cx) = open_overview(
        cx,
        Arc::new(FakeGitHubApi::default()),
        pull_request,
        |detail, _| {
            detail.selected.detail.apply_details_success();
            detail
                .selected
                .detail
                .replace_commits(vec![PullRequestCommit {
                    sha: "abc123".to_string(),
                    message: "Add commit count".to_string(),
                    author: "octocat".to_string(),
                    author_avatar_url: None,
                    authored_at: Some(test_time()),
                }]);
            detail.selected.detail.commits_load.succeed();
            detail.selected.reviews.replace_reviews_and_loaded_threads(
                vec![
                    PullRequestReview {
                        id: "review-1".to_string(),
                        node_id: Some("review-node-1".to_string()),
                        author: "reviewer".to_string(),
                        author_avatar_url: None,
                        state: PullRequestReviewState::Approved,
                        body: None,
                        submitted_at: Some(test_time()),
                    },
                    PullRequestReview {
                        id: "review-empty".to_string(),
                        node_id: Some("review-node-empty".to_string()),
                        author: "reviewer".to_string(),
                        author_avatar_url: None,
                        state: PullRequestReviewState::Commented,
                        body: None,
                        submitted_at: Some(test_time()),
                    },
                ],
                vec![PullRequestComment {
                    id: "comment-1".to_string(),
                    author: "reviewer".to_string(),
                    author_avatar_url: None,
                    body: "Looks good".to_string(),
                    created_at: test_time(),
                    updated_at: None,
                }],
                vec![unresolved_thread, resolved_thread],
            );
            detail.selected.reviews.apply_reviews_success();
        },
    );

    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after description parsing");
    assert!(cx.debug_bounds("pull-request-overview-panel").is_some());
    let description = cx
        .debug_bounds("pull-request-overview-description")
        .expect("overview description should render");
    assert!(
        cx.debug_bounds("pull-request-overview-activity-header")
            .is_some()
    );
    assert!(cx.debug_bounds("pull-request-overview-sidebar").is_some());
    assert!(cx.debug_bounds("pull-request-overview-timeline").is_some());
    assert!(cx.debug_bounds("overview-review-review-1").is_some());
    assert!(cx.debug_bounds("overview-review-review-empty").is_none());
    assert!(
        cx.debug_bounds("overview-thread-comment-thread-1-0")
            .is_some()
    );
    assert!(
        cx.debug_bounds("overview-thread-comment-thread-resolved-0")
            .is_none()
    );
    let unresolved_thread = cx
        .debug_bounds("overview-thread-card-thread-1")
        .expect("unresolved thread should render");
    assert!(
        unresolved_thread.origin.x + unresolved_thread.size.width
            >= description.origin.x + description.size.width - px(1.0),
        "timeline thread should fill the available content width"
    );
    assert!(cx.debug_bounds("overview-thread-diff-thread-1").is_some());
    let reply_field = cx
        .debug_bounds("overview-reply-field-thread-1")
        .expect("overview reply field should render");
    let toggle_thread = cx
        .debug_bounds("overview-toggle-thread-thread-1")
        .expect("overview resolve action should render");
    assert!(
        reply_field.origin.x >= unresolved_thread.origin.x
            && reply_field.origin.x + reply_field.size.width
                <= unresolved_thread.origin.x + unresolved_thread.size.width,
        "reply field should stay inside the thread card"
    );
    assert!(
        toggle_thread.origin.x + toggle_thread.size.width
            <= unresolved_thread.origin.x + unresolved_thread.size.width,
        "resolve action should stay inside the thread card"
    );
    let thread_node = cx
        .debug_bounds("overview-thread-node-thread-1")
        .expect("overview thread timeline node should render");
    let thread_header = cx
        .debug_bounds("overview-thread-toggle-thread-1")
        .expect("overview thread header should render");
    assert!(
        (thread_node.center().y - thread_header.center().y).abs() <= px(1.0),
        "timeline node should be vertically centered with the file header"
    );
    assert!(cx.debug_bounds("add-reaction-trigger-comment-1").is_some());
    cx.simulate_click(reply_field.center(), Modifiers::none());
    cx.refresh()
        .expect("test window should refresh after opening reply");
    assert!(
        cx.debug_bounds("overview-submit-thread-reply-thread-1")
            .is_some()
    );
    let cancel_reply = cx
        .debug_bounds("overview-cancel-thread-reply-thread-1")
        .expect("overview reply cancel button should render");
    cx.simulate_click(cancel_reply.center(), Modifiers::none());
    cx.refresh()
        .expect("test window should refresh after cancelling reply");
    assert!(cx.debug_bounds("overview-reply-field-thread-1").is_some());
    let unresolved_thread = cx
        .debug_bounds("overview-thread-toggle-thread-1")
        .expect("unresolved thread should remain visible");
    cx.simulate_click(unresolved_thread.center(), Modifiers::none());
    cx.refresh()
        .expect("test window should refresh after collapsing");
    assert!(
        cx.debug_bounds("overview-thread-comment-thread-1-0")
            .is_none()
    );
    let resolved_thread = cx
        .debug_bounds("overview-thread-toggle-thread-resolved")
        .expect("resolved thread summary should render");
    cx.simulate_click(resolved_thread.center(), Modifiers::none());
    cx.refresh()
        .expect("test window should refresh after toggle");
    assert!(
        cx.debug_bounds("overview-thread-comment-thread-resolved-0")
            .is_some()
    );
    view_entity.read_with(cx, |detail, _| {
        assert_eq!(detail.active_tab, PanelTab::Overview);
    });
    assert!(
        cx.debug_bounds("pull-request-overview-comment-composer")
            .is_some()
    );
    let comment_input = cx
        .debug_bounds("pull-request-overview-comment-input")
        .expect("overview comment input should render");
    assert!(comment_input.size.height > px(36.));
    assert!(comment_input.size.height < px(160.));
    assert!(cx.debug_bounds("pull-request-merge-readiness").is_some());
    assert!(
        cx.debug_bounds("pull-request-unresolved-conversations-row")
            .is_some()
    );
    assert!(cx.debug_bounds("overview-tab-unresolved-count").is_some());
    assert!(cx.debug_bounds("commits-tab-count").is_some());
    let author_chip = cx
        .debug_bounds("pull-request-person-octocat")
        .expect("pull request author chip should render");
    assert!(author_chip.size.width > px(40.));
    assert!(cx.debug_bounds("pull-request-person-reviewer").is_some());
    assert!(
        cx.debug_bounds("pull-request-review-status-reviewer")
            .is_some()
    );
    let label_chip = cx
        .debug_bounds("pull-request-label-needs-review")
        .expect("pull request label chip should render");
    assert!(label_chip.size.width > px(40.));
    assert!(cx.debug_bounds("add-reviewer-control").is_some());
    assert!(cx.debug_bounds("add-assignee-control").is_some());
    assert!(cx.debug_bounds("add-label-control").is_some());
    assert!(cx.debug_bounds("changed-files-sidebar").is_none());
}

#[gpui::test]
async fn assignee_picker_fits_long_names_and_selects_a_search_result(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_metadata_options(Ok(PullRequestMetadataOptions {
        assignees: vec![
            PullRequestPerson {
                login: "octocat".into(),
                avatar_url: None,
            },
            PullRequestPerson {
                login: "linus".into(),
                avatar_url: None,
            },
        ],
        ..Default::default()
    }));
    api.push_add_pull_request_assignee(Ok(()));
    let mut pull_request = pull_request();
    pull_request.assignees = vec![PullRequestPerson {
        login: "very-long-github-assignee-name-with-hyphens".into(),
        avatar_url: None,
    }];
    let (view, cx) = open_loaded_overview(cx, api, pull_request);
    cx.refresh().expect("assignee row should render");
    let assignee = cx
        .debug_bounds("pull-request-person-very-long-github-assignee-name-with-hyphens")
        .expect("long assignee should render");
    let trigger = cx
        .debug_bounds("add-assignee-control")
        .expect("assignee picker trigger");
    assert!(assignee.right() < trigger.left());

    cx.update(|window, cx| window.click("open-add-assignee", cx));
    cx.run_until_parked();
    cx.refresh().expect("assignee picker should render");
    assert!(cx.debug_bounds("add-assignee-menu").is_some());
    cx.simulate_input("linus");
    cx.refresh().expect("filtered assignees should render");
    cx.update(|window, cx| window.click("metadata-assignee-choice-0", cx));
    cx.run_until_parked();
    view.read_with(cx, |detail, _| {
        let pull_request = detail.selected_pull_request().expect("selected PR");
        assert!(
            pull_request
                .assignees
                .iter()
                .any(|person| person.login == "linus")
        );
    });
}

#[gpui::test]
async fn choosing_a_current_assignee_removes_it_even_when_choices_fail_to_load(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_metadata_options(Err(harbor_github::GitHubError::Transport(
        "offline".to_string(),
    )));
    api.push_remove_pull_request_assignee(Ok(()));
    let mut pull_request = pull_request();
    pull_request.assignees = vec![PullRequestPerson {
        login: "linus".into(),
        avatar_url: None,
    }];
    let (view, cx) = open_loaded_overview(cx, api.clone(), pull_request);
    cx.refresh().expect("assignee row should render");

    cx.update(|window, cx| window.click("open-add-assignee", cx));
    cx.run_until_parked();
    cx.refresh().expect("assignee picker should render");
    cx.update(|window, cx| window.click("metadata-assignee-choice-0", cx));
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        let pull_request = detail.selected_pull_request().expect("selected PR");
        assert!(pull_request.assignees.is_empty());
    });
    assert_eq!(
        api.mutations(),
        vec!["remove_pull_request_assignee(7, \"linus\")"]
    );
}

#[gpui::test]
async fn overview_description_and_activity_scroll_together(cx: &mut TestAppContext) {
    let (_view, cx) = open_overview(
        cx,
        Arc::new(FakeGitHubApi::default()),
        pull_request(),
        |detail, _| {
            detail.selected.detail.apply_details_success();
            detail.selected.detail.replace_commits(
                (0..24)
                    .map(|index| PullRequestCommit {
                        sha: format!("commit-{index}"),
                        message: format!("Timeline commit {index}"),
                        author: "octocat".to_string(),
                        author_avatar_url: None,
                        authored_at: Some(test_time()),
                    })
                    .collect(),
            );
            detail.selected.detail.commits_load.succeed();
            detail.selected.reviews.apply_reviews_success();
        },
    );

    cx.refresh().expect("test window should refresh");
    let timeline = cx
        .debug_bounds("pull-request-overview-timeline")
        .expect("overview timeline should render");
    let description_before_scroll = cx
        .debug_bounds("pull-request-overview-description")
        .expect("overview description should render");

    cx.simulate_event(ScrollEvent {
        position: timeline.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-400.0))),
        ..Default::default()
    });
    cx.refresh()
        .expect("test window should refresh after scrolling the timeline");

    let description_after_scroll = cx.debug_bounds("pull-request-overview-description");
    assert!(
        description_after_scroll.is_none_or(|description| {
            description.origin.y < description_before_scroll.origin.y
        }),
        "scrolling activity should also move the description"
    );
}

#[gpui::test]
async fn overview_merge_checklist_stays_on_one_line_per_row(cx: &mut TestAppContext) {
    let mut pull_request = pull_request();
    pull_request.merge_state = Some(MergeState::Behind);
    pull_request.review_decision = Some(ReviewDecision::ChangesRequested);
    pull_request.checks_summary.pending = 2;
    pull_request.checks_summary.total = 3;
    pull_request.unresolved_threads = 5;
    pull_request.merge_capabilities.queue_state = MergeQueueState::Queued;
    pull_request.base_ref = format!("release/{}", "long-branch-name-".repeat(8));
    let (_view, cx) = open_loaded_overview(cx, Arc::new(FakeGitHubApi::default()), pull_request);

    cx.refresh().expect("merge checklist should render");
    for (selector, label_selector, value_selector) in [
        (
            "pull-request-review-readiness-row",
            "pull-request-review-readiness-row-label",
            "pull-request-review-readiness-row-value",
        ),
        (
            "pull-request-checks-summary-row",
            "pull-request-checks-summary-row-label",
            "pull-request-checks-summary-row-value",
        ),
        (
            "pull-request-conflicts-summary-row",
            "pull-request-conflicts-summary-row-label",
            "pull-request-conflicts-summary-row-value",
        ),
        (
            "pull-request-unresolved-conversations-row",
            "pull-request-unresolved-conversations-row-label",
            "pull-request-unresolved-conversations-row-value",
        ),
        (
            "pull-request-merge-readiness-row",
            "pull-request-merge-readiness-row-label",
            "pull-request-merge-readiness-row-value",
        ),
        (
            "pull-request-merge-queue-summary-row",
            "pull-request-merge-queue-summary-row-label",
            "pull-request-merge-queue-summary-row-value",
        ),
    ] {
        let row = cx.debug_bounds(selector).expect(selector);
        let label = cx.debug_bounds(label_selector).expect(label_selector);
        let value = cx.debug_bounds(value_selector).expect(value_selector);
        assert!(label.size.width > px(0.0), "{selector} label is hidden");
        assert!(value.size.width > px(0.0), "{selector} value is hidden");
        assert!(label.right() < value.left(), "{selector} text overlaps");
        assert!(value.right() <= row.right(), "{selector} value overflows");
        assert!(
            label.size.height <= row.size.height,
            "{selector} label wraps"
        );
        assert_eq!(
            value.size.height, label.size.height,
            "{selector} value wraps"
        );
    }
}

#[gpui::test]
async fn overview_sidebar_scrolls_independently(cx: &mut TestAppContext) {
    let mut pull_request = pull_request();
    pull_request.unresolved_threads = 5;
    pull_request.labels = (0..24)
        .map(|index| Label {
            name: format!("sidebar-overflow-{index}"),
            color: None,
        })
        .collect();
    let (_view, cx) = open_loaded_overview(cx, Arc::new(FakeGitHubApi::default()), pull_request);

    cx.refresh().expect("test window should refresh");
    let sidebar = cx
        .debug_bounds("pull-request-overview-sidebar")
        .expect("overview sidebar should render");
    let people_before_scroll = cx
        .debug_bounds("pull-request-people-card")
        .expect("people card should render");
    let description_before_scroll = cx
        .debug_bounds("pull-request-overview-description")
        .expect("overview description should render");

    cx.simulate_event(ScrollEvent {
        position: sidebar.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-400.0))),
        ..Default::default()
    });
    cx.refresh()
        .expect("test window should refresh after scrolling the sidebar");

    let people_after_scroll = cx
        .debug_bounds("pull-request-people-card")
        .expect("people card should remain rendered after scrolling");
    let description_after_scroll = cx
        .debug_bounds("pull-request-overview-description")
        .expect("overview description should remain rendered after scrolling");
    assert!(
        people_after_scroll.origin.y < people_before_scroll.origin.y,
        "scrolling over the overview sidebar should move its cards"
    );
    assert_eq!(
        description_after_scroll.origin.y, description_before_scroll.origin.y,
        "scrolling over the overview sidebar should not move the timeline"
    );
}

// Footnotes render below every block, so one with a task shows more checkboxes than the
// description text has.
#[gpui::test]
async fn description_task_toggle_refuses_checkboxes_the_text_does_not_have(
    cx: &mut TestAppContext,
) {
    let body = "- [ ] Ship it\n\n- <sub></sub>[ ] Really";
    let api = Arc::new(FakeGitHubApi::default());
    let mut pull_request = pull_request();
    pull_request.body = Some(body.to_string());
    let (view_entity, cx) = open_loaded_overview(cx, api.clone(), pull_request);
    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();

    view_entity.update_in(cx, |detail, window, cx| {
        detail.toggle_pull_request_description_task(0, 2..5, true, window, cx);
    });
    cx.run_until_parked();

    assert!(api.calls().is_empty(), "{:?}", api.calls());
    view_entity.read_with(cx, |detail, _| {
        assert_eq!(
            detail
                .selected_pull_request()
                .and_then(|pull_request| pull_request.body.as_deref()),
            Some(body)
        );
    });
}

#[gpui::test]
async fn description_task_toggles_save_revert_on_failure_and_keep_newer_github_edits(
    cx: &mut TestAppContext,
) {
    let body = "Intro\n\n- [ ] first\n- [ ] second";
    let checked_body = "Intro\n\n- [ ] first\n- [x] second";
    let on_github = |body: &str| {
        let mut pull_request = pull_request();
        pull_request.body = Some(body.to_string());
        Ok(pull_request)
    };
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_detail(on_github(body));
    api.push_update_pull_request_body(Ok(()));
    api.push_pull_request_detail(on_github(checked_body));
    api.push_update_pull_request_body(Err(harbor_github::GitHubError::Transport(
        "offline".to_string(),
    )));
    let edited_on_github = "Intro\n\n- [ ] first\n- [x] second\n- [ ] third";
    api.push_pull_request_detail(on_github(edited_on_github));
    let mut pull_request = pull_request();
    pull_request.body = Some(body.to_string());
    let (view_entity, cx) = open_loaded_overview(cx, api.clone(), pull_request);
    cx.refresh().expect("test window should refresh");
    cx.run_until_parked();

    let second_marker = "- [ ] first\n- ".len();
    let toggle = |checked: bool, cx: &mut VisualTestContext| {
        view_entity.update_in(cx, |detail, window, cx| {
            assert_eq!(detail.overview_state.description_block_count(), 2);
            detail.toggle_pull_request_description_task(
                1,
                second_marker..second_marker + 3,
                checked,
                window,
                cx,
            );
            detail
                .selected_pull_request()
                .and_then(|pull_request| pull_request.body.clone())
        })
    };
    let shown_body = |cx: &mut VisualTestContext| {
        view_entity.read_with(cx, |detail, _| {
            detail
                .selected_pull_request()
                .and_then(|pull_request| pull_request.body.clone())
        })
    };

    assert_eq!(toggle(true, cx).as_deref(), Some(checked_body));
    cx.run_until_parked();
    cx.refresh()
        .expect("test window should refresh after saving");
    cx.run_until_parked();

    assert_eq!(toggle(false, cx).as_deref(), Some(body));
    cx.run_until_parked();

    assert_eq!(shown_body(cx).as_deref(), Some(checked_body));

    toggle(false, cx);
    cx.run_until_parked();

    assert_eq!(shown_body(cx).as_deref(), Some(edited_on_github));
    assert_eq!(
        api.calls(),
        vec![
            "get_pull_request",
            "update_pull_request_body",
            "get_pull_request",
            "update_pull_request_body",
            "get_pull_request",
        ]
    );
}

#[gpui::test]
async fn overview_reply_box_grows_with_its_text(cx: &mut TestAppContext) {
    let (view, cx) = open_loaded_overview(cx, Arc::new(FakeGitHubApi::default()), pull_request());
    view.update_in(cx, |detail, window, cx| {
        detail
            .replace_loaded_review_threads(vec![review_thread(ReviewThreadState::Unresolved)], cx);
        detail.open_review_thread_reply("thread-1".to_string(), window, cx);
    });
    let send_button_top = |cx: &mut VisualTestContext| {
        cx.refresh().expect("test window should refresh");
        cx.run_until_parked();
        cx.refresh().expect("test window should refresh");
        cx.debug_bounds("overview-submit-thread-reply-thread-1")
            .expect("reply box should render")
            .origin
            .y
    };
    let empty_top = send_button_top(cx);

    view.update_in(cx, |detail, window, cx| {
        let input = &detail.review_state.review_composer_state.thread_reply_input;
        input.clone().update(cx, |input, cx| {
            input.set_value("one\ntwo\nthree\nfour\nfive", window, cx);
        });
    });

    assert!(send_button_top(cx) > empty_top + px(40.0));
}

#[gpui::test]
async fn approve_button_asks_before_approving(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_approve_pull_request(Ok(()));
    let (view, cx) = open_loaded_overview(cx, api.clone(), pull_request());
    cx.refresh().expect("test window should refresh");

    cx.update(|window, cx| window.click("approve-pr-primary", cx));
    cx.run_until_parked();

    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(api.mutations().is_empty());

    view.update_in(cx, |detail, window, cx| {
        detail.submit_review_action_comment_dialog(window, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.mutations(),
        vec!["approve_pull_request(7, \"abc123\", None)"]
    );
}

#[gpui::test]
async fn merged_pull_request_offers_no_approval_or_merge(cx: &mut TestAppContext) {
    let mut merged = pull_request();
    merged.state = PullRequestState::Merged;
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_loaded_overview(cx, api, merged);
    cx.refresh().expect("test window should refresh");

    assert!(cx.debug_bounds("pull-request-header-actions").is_some());
    assert!(cx.debug_bounds("approve-pr-shortcut").is_none());

    view.update_in(cx, |detail, window, cx| {
        detail.open_approve_comment_dialog(&OpenApproveCommentDialog, window, cx);
        detail.confirm_merge_pull_request(&ConfirmMergePullRequest, window, cx);
    });
    cx.run_until_parked();

    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(view.read_with(cx, |detail, _| detail.review_action_comment.open.is_none()));
}

#[gpui::test]
async fn descriptions_show_single_line_breaks(cx: &mut TestAppContext) {
    init_test_theme(cx);
    for (body, shown) in [
        ("one\ntwo\r\nthree", "one\ntwo\nthree\n"),
        ("> one\n> two", "one\ntwo\n\n"),
        ("Title\n---", "Title\n"),
        ("| a | b |\n|---|---|\n| c | d |", "a b\nc d\n\n"),
    ] {
        let blocks = crate::pull_request_detail::panels::overview_markdown_blocks(body);
        let state = cx.new(|cx| TextViewState::markdown(&blocks.join("\n\n"), cx));
        cx.run_until_parked();
        assert_eq!(
            state.read_with(cx, |state, _| state.rendered_text().as_str().to_string()),
            shown,
            "{body}"
        );
    }
}
