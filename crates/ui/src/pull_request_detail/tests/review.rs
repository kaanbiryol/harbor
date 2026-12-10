use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use harbor_domain::{
    PullRequestReview, PullRequestReviewState, ReactionContent, ReviewThread, ReviewThreadState,
};

use crate::{
    pull_request_detail::{PullRequestDetailView, reviews::review_reaction},
    test_fixtures::{pull_request, review_thread, test_time},
    test_support::{DetailReports, FakeGitHubApi, github_error, open_detail_view},
};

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
    let (view, cx) = open_detail_view(cx, api);
    view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();
    view.update(cx, |detail, cx| {
        assert_eq!(detail.selected.reviews.review_threads(), &[thread.clone()]);
        assert!(detail.selected.reviews.reviews_error().is_some());
        assert!(!detail.selected.reviews.reviews_loading());
        detail.clear_selected_pull_request_detail_state(cx);
        assert!(detail.restore_selected_pull_request_detail_snapshot(cx));
        assert_eq!(detail.selected.reviews.review_threads(), &[thread]);
        assert!(detail.selected.reviews.reviews_error().is_some());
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
    let (view_entity, cx) = open_detail_view(cx, api);
    let reports = DetailReports::record(&view_entity, cx);

    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.pull_request_reviews(), &[review]);
        assert!(detail.selected.reviews.review_threads().is_empty());
        assert!(
            detail
                .selected
                .reviews
                .reviews_error()
                .is_some_and(|error| error.contains("Failed to load review threads"))
        );
        assert_eq!(
            reports.status(),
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
    let (view_entity, cx) = open_detail_view(cx, api);
    let reports = DetailReports::record(&view_entity, cx);

    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();

    view_entity.read_with(cx, |detail, _| {
        assert!(detail.selected.reviews.pull_request_reviews().is_empty());
        assert_eq!(detail.selected.reviews.review_threads(), &[thread]);
        assert!(
            detail
                .selected
                .reviews
                .reviews_error()
                .is_some_and(|error| error.contains("Failed to load review history"))
        );
        assert_eq!(
            reports.status(),
            "Refreshed 1 review threads for PR #7, but review history failed"
        );
    });
}

#[gpui::test]
async fn failed_review_refresh_keeps_the_threads_already_shown(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread.clone()]));
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Err(github_error("threads failed")));
    let (view_entity, cx) = open_detail_view(cx, api);
    view_entity.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();

    view_entity.update(cx, |detail, cx| detail.load_selected_review_data(cx));
    cx.run_until_parked();

    view_entity.read_with(cx, |detail, _| {
        assert_eq!(detail.selected.reviews.review_threads(), &[thread]);
        assert!(detail.selected.reviews.reviews_error().is_some());
    });
}

#[gpui::test]
async fn failed_comments_load_reports_warnings(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Err(github_error("comments failed")));
    api.push_review_threads(Ok(Vec::new()));
    let (view, cx) = open_detail_view(cx, api);
    let reports = DetailReports::record(&view, cx);
    view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();

    assert!(
        reports.status().contains("warnings"),
        "{}",
        reports.status()
    );
}

#[gpui::test]
async fn partial_refresh_keeps_a_resolve_github_has_not_shown_yet(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread.clone()]));
    api.push_resolve_review_thread(Ok(()));
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Err(github_error("threads failed")));
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread.clone()]));
    let (view, cx) = open_detail_view(cx, api);
    view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();

    view.update(cx, |detail, cx| {
        detail.set_review_thread_resolved(thread.id.clone(), true, cx);
    });
    cx.run_until_parked();
    // GitHub's thread list still lags behind the resolve.
    view.update(cx, |detail, cx| detail.load_selected_review_data(cx));
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail.selected.reviews.review_threads()[0].state,
            ReviewThreadState::Resolved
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
    let (view, cx) = open_detail_view(cx, api);
    view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();

    view.update(cx, |detail, cx| {
        detail.set_review_thread_resolved(thread.id.clone(), true, cx);

        assert_eq!(
            detail.overview_state.thread_expansion_override(&thread.id),
            Some(false)
        );
    });
    cx.run_until_parked();

    view.update(cx, |detail, cx| {
        detail.set_review_thread_resolved(thread.id.clone(), false, cx);

        assert_eq!(
            detail.overview_state.thread_expansion_override(&thread.id),
            Some(true)
        );
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail.overview_state.thread_expansion_override(&thread.id),
            Some(false)
        );
    });
}

#[gpui::test]
async fn late_reaction_result_frees_reactions_on_the_next_selection(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let comment_id = thread.comments[0].id.clone();
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread]));
    let reaction_result = api.pending_add_reaction();
    let (view, cx) = open_detail_view(cx, api);
    let mut next_pull_request = pull_request();
    next_pull_request.number += 1;
    view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();

    view.update(cx, |detail, cx| {
        detail.toggle_review_comment_reaction(comment_id, ReactionContent::Heart, cx);

        detail.show_pull_request(next_pull_request, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |detail, _| {
        assert!(detail.review_state.reaction_action_running());
    });

    reaction_result
        .send(Ok(()))
        .expect("reaction request should still be waiting");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.review_state.reaction_action_running());
    });
}

fn open_detail_with_thread<'a>(
    cx: &'a mut TestAppContext,
    api: &Arc<FakeGitHubApi>,
    thread: ReviewThread,
) -> (Entity<PullRequestDetailView>, &'a mut VisualTestContext) {
    api.push_current_user(Ok("octocat".into()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(vec![thread]));
    let (view, cx) = open_detail_view(cx, api.clone());
    view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.load_selected_review_data(cx);
    });
    cx.run_until_parked();
    (view, cx)
}

fn viewer_reacted(detail: &PullRequestDetailView, comment_id: &str) -> bool {
    detail
        .selected
        .reviews
        .review_comment(comment_id)
        .and_then(|comment| review_reaction(comment, ReactionContent::Heart))
        .is_some_and(|reaction| reaction.viewer_has_reacted)
}

#[gpui::test]
async fn failed_reaction_is_taken_back_and_reported(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let comment_id = thread.comments[0].id.clone();
    let (view, cx) = open_detail_with_thread(cx, &api, thread);
    let reports = DetailReports::record(&view, cx);
    api.push_add_reaction(Err(github_error("server error")));

    view.update(cx, |detail, cx| {
        detail.toggle_review_comment_reaction(comment_id.clone(), ReactionContent::Heart, cx);

        assert!(viewer_reacted(detail, &comment_id));
        assert!(detail.review_state.reaction_action_running());
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!viewer_reacted(detail, &comment_id));
        assert!(!detail.review_state.reaction_action_running());
    });
    assert_eq!(reports.errors().len(), 1);
    assert!(reports.errors()[0].starts_with("Failed to update reaction"));
    assert_eq!(
        api.mutations(),
        vec!["add_review_comment_reaction(\"comment-1\", Heart)"]
    );
}

#[gpui::test]
async fn reacting_again_removes_the_reaction(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let thread = review_thread(ReviewThreadState::Unresolved);
    let comment_id = thread.comments[0].id.clone();
    let (view, cx) = open_detail_with_thread(cx, &api, thread);
    api.push_add_reaction(Ok(()));
    api.push_remove_reaction(Ok(()));

    for expected in [true, false] {
        view.update(cx, |detail, cx| {
            detail.toggle_review_comment_reaction(comment_id.clone(), ReactionContent::Heart, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |detail, _| {
            assert_eq!(viewer_reacted(detail, &comment_id), expected);
        });
    }

    assert_eq!(
        api.mutations(),
        vec![
            "add_review_comment_reaction(\"comment-1\", Heart)",
            "remove_review_comment_reaction(\"comment-1\", Heart)",
        ]
    );
}

#[gpui::test]
async fn reaction_is_refused_when_github_does_not_allow_it(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut thread = review_thread(ReviewThreadState::Unresolved);
    thread.comments[0].viewer_can_react = false;
    let comment_id = thread.comments[0].id.clone();
    let (view, cx) = open_detail_with_thread(cx, &api, thread);
    let reports = DetailReports::record(&view, cx);

    view.update(cx, |detail, cx| {
        detail.toggle_review_comment_reaction(comment_id.clone(), ReactionContent::Heart, cx);

        assert!(!viewer_reacted(detail, &comment_id));
        assert!(!detail.review_state.reaction_action_running());
    });
    cx.run_until_parked();

    assert_eq!(
        reports.errors(),
        vec!["GitHub does not allow you to react to this comment"]
    );
    assert!(api.mutations().is_empty());
}
