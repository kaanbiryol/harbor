use super::{PullRequestReview, PullRequestReviewState};
use crate::PullRequestPerson;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewerStatus {
    Requested,
    Commented,
    Approved,
    ChangesRequested,
}

impl ReviewerStatus {
    fn from_review_state(state: PullRequestReviewState) -> Option<Self> {
        match state {
            PullRequestReviewState::Pending | PullRequestReviewState::Dismissed => None,
            PullRequestReviewState::Commented => Some(Self::Commented),
            PullRequestReviewState::Approved => Some(Self::Approved),
            PullRequestReviewState::ChangesRequested => Some(Self::ChangesRequested),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullRequestReviewer {
    pub person: PullRequestPerson,
    pub status: ReviewerStatus,
}

/// Who is reviewing a pull request and where each of them stands, as GitHub shows it: the
/// author's replies are not reviews, and a later comment does not take back an approval or a
/// change request.
pub fn pull_request_reviewers(
    author: &str,
    requested_reviewers: &[PullRequestPerson],
    reviews: &[PullRequestReview],
) -> Vec<PullRequestReviewer> {
    let mut reviewers = requested_reviewers
        .iter()
        .cloned()
        .map(|person| PullRequestReviewer {
            person,
            status: ReviewerStatus::Requested,
        })
        .collect::<Vec<_>>();

    for review in reviews {
        if review.author.eq_ignore_ascii_case("ghost") || review.author.eq_ignore_ascii_case(author)
        {
            continue;
        }

        let existing_index = reviewers
            .iter()
            .position(|reviewer| reviewer.person.login.eq_ignore_ascii_case(&review.author));
        if existing_index.is_some_and(|index| reviewers[index].status == ReviewerStatus::Requested)
        {
            continue;
        }

        let Some(status) = ReviewerStatus::from_review_state(review.state) else {
            if review.state == PullRequestReviewState::Dismissed
                && let Some(index) = existing_index
            {
                reviewers.remove(index);
            }
            continue;
        };

        if let Some(index) = existing_index {
            if status != ReviewerStatus::Commented {
                reviewers[index].status = status;
            }
        } else {
            reviewers.push(PullRequestReviewer {
                person: PullRequestPerson {
                    login: review.author.clone(),
                    avatar_url: review.author_avatar_url.clone(),
                },
                status,
            });
        }
    }

    reviewers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reviewer_review(author: &str, state: PullRequestReviewState) -> PullRequestReview {
        PullRequestReview {
            id: format!("{author}-{state:?}"),
            node_id: None,
            author: author.to_string(),
            author_avatar_url: None,
            state,
            body: None,
            submitted_at: None,
        }
    }

    #[test]
    fn combines_requested_and_submitted_reviewers() {
        let requested = vec![PullRequestPerson {
            login: "waiting".to_string(),
            avatar_url: Some("waiting.png".to_string()),
        }];
        let reviews = vec![
            reviewer_review("approved", PullRequestReviewState::Approved),
            reviewer_review("changes", PullRequestReviewState::ChangesRequested),
        ];

        let reviewers = pull_request_reviewers("author", &requested, &reviews);

        assert_eq!(reviewers.len(), 3);
        assert_eq!(reviewers[0].person, requested[0]);
        assert_eq!(reviewers[0].status, ReviewerStatus::Requested);
        assert_eq!(reviewers[1].person.login, "approved");
        assert_eq!(reviewers[1].status, ReviewerStatus::Approved);
        assert_eq!(reviewers[2].person.login, "changes");
        assert_eq!(reviewers[2].status, ReviewerStatus::ChangesRequested);
    }

    #[test]
    fn keeps_request_status_and_latest_submitted_review_state() {
        let requested = vec![PullRequestPerson {
            login: "waiting".to_string(),
            avatar_url: None,
        }];
        let reviews = vec![
            reviewer_review("waiting", PullRequestReviewState::Approved),
            reviewer_review("reviewer", PullRequestReviewState::Commented),
            reviewer_review("reviewer", PullRequestReviewState::Approved),
        ];

        let reviewers = pull_request_reviewers("author", &requested, &reviews);

        assert_eq!(reviewers.len(), 2);
        assert_eq!(reviewers[0].status, ReviewerStatus::Requested);
        assert_eq!(reviewers[1].person.login, "reviewer");
        assert_eq!(reviewers[1].status, ReviewerStatus::Approved);
    }

    #[test]
    fn uses_submitted_reviewer_avatar() {
        let mut submitted_review = reviewer_review("cursor[bot]", PullRequestReviewState::Approved);
        submitted_review.author_avatar_url =
            Some("https://avatars.githubusercontent.com/in/12345?v=4".to_string());

        let reviewers = pull_request_reviewers("author", &[], &[submitted_review]);

        assert_eq!(
            reviewers[0].person.avatar_url.as_deref(),
            Some("https://avatars.githubusercontent.com/in/12345?v=4")
        );
    }

    #[test]
    fn excludes_pending_ghost_and_dismissed_reviews() {
        let reviews = vec![
            reviewer_review("ghost", PullRequestReviewState::Approved),
            reviewer_review("pending", PullRequestReviewState::Pending),
            reviewer_review("dismissed", PullRequestReviewState::Approved),
            reviewer_review("dismissed", PullRequestReviewState::Dismissed),
        ];

        assert!(pull_request_reviewers("author", &[], &reviews).is_empty());
    }

    #[test]
    fn later_comment_keeps_an_approval_or_change_request() {
        let reviews = vec![
            reviewer_review("approver", PullRequestReviewState::Approved),
            reviewer_review("approver", PullRequestReviewState::Commented),
            reviewer_review("blocker", PullRequestReviewState::ChangesRequested),
            reviewer_review("blocker", PullRequestReviewState::Commented),
        ];

        let statuses = pull_request_reviewers("author", &[], &reviews)
            .into_iter()
            .map(|reviewer| reviewer.status)
            .collect::<Vec<_>>();

        assert_eq!(
            statuses,
            [ReviewerStatus::Approved, ReviewerStatus::ChangesRequested]
        );
    }

    #[test]
    fn author_replies_are_not_reviews() {
        let reviews = vec![reviewer_review("Author", PullRequestReviewState::Commented)];

        assert!(pull_request_reviewers("author", &[], &reviews).is_empty());
    }
}
