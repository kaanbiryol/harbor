use std::sync::Arc;

use gpui::TestAppContext;
use harbor_domain::{
    PullRequestReview, PullRequestReviewState, ReactionContent, ReviewThreadState,
};

use crate::{
    pull_request_detail::ReviewReactionAction,
    test_fixtures::{pull_request, review_thread, test_time},
    workspace::test_support::FakeGitHubApi,
};

use super::{github_error, init_workspace_service_test};

#[gpui::test]
async fn incomplete_comments_remain_visible_with_a_warning_after_cache_restore(
    cx: &mut TestAppContext,
) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut thread = review_thread(ReviewThreadState::Unresolved);
    thread.comments_complete = false;
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread.clone()]));
    let (view, cx) = init_workspace_service_test(cx, api);
    view.update(cx, |view, cx| {
        view.set_inbox_rows(vec![pull_request()], cx);
        view.update_detail(cx, |detail, cx| {
            detail.load_selected_review_data(cx);
        });
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        assert_eq!(
            view.detail.read(cx).review_state.review_threads(),
            &[thread.clone()]
        );
        assert!(view.detail.read(cx).review_state.reviews_error().is_some());
        assert!(!view.detail.read(cx).review_state.reviews_loading());
        view.clear_selected_pull_request_detail_state(cx);
        assert!(view.update_detail(cx, |detail, cx| {
            detail.restore_selected_pull_request_detail_snapshot(cx)
        }));
        assert_eq!(
            view.detail.read(cx).review_state.review_threads(),
            &[thread]
        );
        assert!(view.detail.read(cx).review_state.reviews_error().is_some());
    });
}

#[gpui::test]
async fn refresh_review_data_keeps_reviews_when_threads_fail(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let review = pull_request_review("review-1", PullRequestReviewState::Approved);
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(vec![review.clone()]));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Err(github_error("threads failed")));
    let (view_entity, cx) = init_workspace_service_test(cx, api);

    view_entity.update(cx, |view, cx| {
        view.set_inbox_rows(vec![pull_request], cx);
        view.select_pull_request_row(0, cx);
        view.update_detail(cx, |detail, cx| {
            detail.load_selected_review_data(cx);
        });
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail.read(cx).review_state.pull_request_reviews(),
            &[review]
        );
        assert!(
            view.detail
                .read(cx)
                .review_state
                .review_threads()
                .is_empty()
        );
        assert!(
            view.detail
                .read(cx)
                .review_state
                .reviews_error()
                .is_some_and(|error| error.contains("Failed to load review threads"))
        );
        assert_eq!(
            view.status,
            "Refreshed review history for PR #7, but threads failed"
        );
    });
}

fn pull_request_review(id: &str, state: PullRequestReviewState) -> PullRequestReview {
    PullRequestReview {
        id: id.to_string(),
        node_id: Some(format!("{id}-node")),
        author: "octocat".to_string(),
        author_avatar_url: None,
        state,
        body: None,
        submitted_at: Some(test_time()),
    }
}

#[gpui::test]
async fn refresh_review_data_keeps_threads_when_reviews_fail(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let pull_request = pull_request();
    let thread = review_thread(ReviewThreadState::Unresolved);
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Err(github_error("reviews failed")));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread.clone()]));
    let (view_entity, cx) = init_workspace_service_test(cx, api);

    view_entity.update(cx, |view, cx| {
        view.set_inbox_rows(vec![pull_request], cx);
        view.select_pull_request_row(0, cx);
        view.update_detail(cx, |detail, cx| {
            detail.load_selected_review_data(cx);
        });
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |view, cx| {
        assert!(
            view.detail
                .read(cx)
                .review_state
                .pull_request_reviews()
                .is_empty()
        );
        assert_eq!(
            view.detail.read(cx).review_state.review_threads(),
            &[thread]
        );
        assert!(
            view.detail
                .read(cx)
                .review_state
                .reviews_error()
                .is_some_and(|error| error.contains("Failed to load review history"))
        );
        assert_eq!(
            view.status,
            "Refreshed 1 review threads for PR #7, but review history failed"
        );
    });
}

#[gpui::test]
async fn resolving_collapses_thread_and_failed_reopen_keeps_it_collapsed(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let mut resolved_thread = thread.clone();
    resolved_thread.state = ReviewThreadState::Resolved;
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread.clone()]));
    api.push_resolve_review_thread(Ok(()));
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![resolved_thread]));
    api.push_unresolve_review_thread(Err(github_error("permission denied")));
    let (view, cx) = init_workspace_service_test(cx, api);
    view.update(cx, |view, cx| {
        view.set_inbox_rows(vec![pull_request()], cx);
        view.update_detail(cx, |detail, cx| {
            detail.load_selected_review_data(cx);
        });
    });
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.set_review_thread_resolved(thread.id.clone(), true, cx);
        });
        assert_eq!(
            view.detail
                .read(cx)
                .overview_state
                .thread_expansion_override(&thread.id),
            Some(false)
        );
    });
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.set_review_thread_resolved(thread.id.clone(), false, cx);
        });
        assert_eq!(
            view.detail
                .read(cx)
                .overview_state
                .thread_expansion_override(&thread.id),
            Some(true)
        );
    });
    cx.run_until_parked();

    view.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail
                .read(cx)
                .overview_state
                .thread_expansion_override(&thread.id),
            Some(false)
        );
    });
}

#[gpui::test]
async fn late_reaction_result_leaves_the_next_selection_alone(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let comment_id = thread.comments[0].id.clone();
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread]));
    let reaction_result = api.pending_add_reaction();
    let (view, cx) = init_workspace_service_test(cx, api);
    view.update(cx, |view, cx| {
        let mut next_pull_request = pull_request();
        next_pull_request.number += 1;
        view.set_inbox_rows(vec![pull_request(), next_pull_request], cx);
        view.update_detail(cx, |detail, cx| {
            detail.load_selected_review_data(cx);
        });
    });
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, cx| {
            detail.toggle_review_comment_reaction(comment_id, ReactionContent::Heart, cx);
        });
        view.select_pull_request(1, cx);
    });
    cx.run_until_parked();

    view.update(cx, |view, cx| {
        view.update_detail(cx, |detail, _| {
            detail
                .review_state
                .start_review_reaction_action(ReviewReactionAction {
                    comment_id: "next-comment".into(),
                    content: ReactionContent::Heart,
                });
        });
    });
    reaction_result
        .send(Ok(()))
        .expect("reaction request should still be waiting");
    cx.run_until_parked();

    view.read_with(cx, |view, cx| {
        assert_eq!(
            view.detail
                .read(cx)
                .review_state
                .review_reaction_action()
                .map(|action| action.comment_id.as_str()),
            Some("next-comment")
        );
    });
}
