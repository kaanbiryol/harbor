use futures_lite::future::zip;
use harbor_domain::{
    PullRequestComment, PullRequestRef, PullRequestReview, ReviewThread,
    reviews::{PendingReviewSession, viewer_pending_review},
};
use harbor_github::{GitHubRepositoryApi, GitHubReviewApi, Result};
use harbor_storage::{AccountCache, StorageError};

pub struct PullRequestReviewRefresh {
    pub current_user: Result<String>,
    pub reviews: Result<Vec<PullRequestReview>>,
    pub pending_review_comment_count: Option<Result<usize>>,
    pub comments: Result<Vec<PullRequestComment>>,
    pub threads: Result<Vec<ReviewThread>>,
    pub cache_error: Option<StorageError>,
}

pub struct PullRequestReviewRefreshRequest<'a> {
    pub store: Option<&'a AccountCache>,
    pub pull_request: &'a PullRequestRef,
    pub head_sha: &'a str,
    pub cached_current_user: Option<String>,
    pub existing_pending_review: Option<&'a PendingReviewSession>,
    /// Receives the review threads loaded so far while later pages are still loading.
    pub on_thread_page: &'a (dyn Fn(&[ReviewThread]) + Sync),
}

pub async fn refresh_pull_request_reviews<S>(
    source: &S,
    request: PullRequestReviewRefreshRequest<'_>,
) -> PullRequestReviewRefresh
where
    S: GitHubRepositoryApi + GitHubReviewApi + ?Sized,
{
    let pull_request = request.pull_request;
    let current_user = load_current_user(source, request.cached_current_user);
    let reviews = source.list_pull_request_reviews(pull_request);
    let comments = source.list_pull_request_comments(pull_request);
    let threads = source.list_review_threads(pull_request, request.on_thread_page);
    let (current_user, (reviews, (comments, threads))) =
        zip(current_user, zip(reviews, zip(comments, threads))).await;

    let pending_review_comment_count = match reviews.as_ref().ok().and_then(|reviews| {
        pending_review_rest_id(
            reviews,
            current_user.as_ref().ok().map(String::as_str),
            request.existing_pending_review,
        )
    }) {
        Some(review_id) => Some(
            source
                .pull_request_review_comment_count(pull_request, &review_id)
                .await,
        ),
        None => None,
    };

    let cache_error = cache_review_refresh(
        request.store,
        pull_request,
        request.head_sha,
        &reviews,
        &comments,
        &threads,
    )
    .await
    .err();

    PullRequestReviewRefresh {
        current_user,
        reviews,
        pending_review_comment_count,
        comments,
        threads,
        cache_error,
    }
}

async fn load_current_user<S>(source: &S, cached_current_user: Option<String>) -> Result<String>
where
    S: GitHubRepositoryApi + ?Sized,
{
    match cached_current_user {
        Some(login) => Ok(login),
        None => source.current_user().await,
    }
}

/// Saves the review data only when all of it loaded, so a partial or failed refresh never
/// replaces a complete cached copy.
async fn cache_review_refresh(
    store: Option<&AccountCache>,
    pull_request: &PullRequestRef,
    head_sha: &str,
    reviews: &Result<Vec<PullRequestReview>>,
    comments: &Result<Vec<PullRequestComment>>,
    threads: &Result<Vec<ReviewThread>>,
) -> std::result::Result<(), StorageError> {
    let (Some(store), Ok(reviews), Ok(comments), Ok(threads)) = (store, reviews, comments, threads)
    else {
        return Ok(());
    };
    if threads.iter().any(|thread| !thread.comments_complete) {
        return Ok(());
    }
    store
        .save_pull_request_reviews(pull_request, head_sha, reviews, comments, threads)
        .await
}

/// The REST id of the viewer's pending review when its comment count still has to be
/// fetched. A review the view already tracks keeps the count it has.
fn pending_review_rest_id(
    reviews: &[PullRequestReview],
    current_user_login: Option<&str>,
    existing_pending_review: Option<&PendingReviewSession>,
) -> Option<String> {
    viewer_pending_review(reviews, current_user_login)
        .filter(|review| {
            existing_pending_review.is_none_or(|pending_review| {
                review.node_id.as_deref() != Some(pending_review.node_id.as_str())
            })
        })
        .map(|review| review.id.clone())
}

#[cfg(test)]
mod tests {
    use harbor_domain::{PullRequestReviewState, RepoId};

    use super::*;

    #[test]
    fn partial_review_refresh_does_not_replace_complete_cache() {
        futures_lite::future::block_on(async {
            let temporary = crate::test_support::TemporaryStore::new("partial-reviews").await;
            let store = &temporary.store;
            let pull_request = RepoId::new("acme", "app").pull_request(7);
            let thread = ReviewThread {
                id: "thread".into(),
                path: "file.rs".into(),
                range: None,
                state: harbor_domain::ReviewThreadState::Unresolved,
                comments: Vec::new(),
                comments_complete: true,
                is_outdated: false,
            };
            store
                .save_pull_request_reviews(
                    &pull_request,
                    "sha",
                    &[],
                    &[],
                    std::slice::from_ref(&thread),
                )
                .await
                .unwrap();
            let mut partial = thread.clone();
            partial.comments_complete = false;
            cache_review_refresh(
                Some(store),
                &pull_request,
                "sha",
                &Ok(Vec::new()),
                &Ok(Vec::new()),
                &Ok(vec![partial]),
            )
            .await
            .unwrap();
            assert_eq!(
                store
                    .load_pull_request_reviews(&pull_request, "sha")
                    .await
                    .unwrap()
                    .unwrap()
                    .2,
                vec![thread]
            );
        });
    }

    #[test]
    fn pending_review_id_matches_current_user_and_skips_existing_session() {
        let reviews = vec![
            review("review-1", "maria", PullRequestReviewState::Pending),
            review("review-2", "alex", PullRequestReviewState::Pending),
        ];
        assert_eq!(
            pending_review_rest_id(&reviews, Some("alex"), None),
            Some("review-2".to_string())
        );

        let existing = PendingReviewSession {
            node_id: "review-2-node".to_string(),
            comment_count: 2,
        };
        assert_eq!(
            pending_review_rest_id(&reviews, Some("alex"), Some(&existing)),
            None
        );
    }

    fn review(id: &str, author: &str, state: PullRequestReviewState) -> PullRequestReview {
        PullRequestReview {
            id: id.to_string(),
            node_id: Some(format!("{id}-node")),
            author: author.to_string(),
            author_avatar_url: None,
            state,
            body: None,
            submitted_at: None,
        }
    }
}
