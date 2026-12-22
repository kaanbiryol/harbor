use chrono::{DateTime, Utc};
use harbor_domain::pages::{ViewerPullRequest, ViewerPullRequests};
use serde::Deserialize;
use serde_json::Value;

use super::search::GraphQlPullRequestSearchNode;
use crate::{
    Result,
    dto::{ApiUser, GraphQlConnection, graphql_data},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlViewerPullRequestsData {
    viewer: ApiUser,
    review_requested: GraphQlConnection<GraphQlReviewRequestNode>,
    authored: GraphQlConnection<GraphQlAuthoredNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlReviewRequestNode {
    #[serde(flatten)]
    pull_request: GraphQlPullRequestSearchNode,
    viewer_latest_review: Option<GraphQlSubmittedReview>,
    #[serde(default)]
    timeline_items: GraphQlConnection<GraphQlReviewRequestedEvent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlReviewRequestedEvent {
    created_at: DateTime<Utc>,
    requested_reviewer: Option<GraphQlRequestedReviewer>,
}

#[derive(Deserialize)]
struct GraphQlRequestedReviewer {
    #[serde(rename = "__typename")]
    typename: String,
    login: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlAuthoredNode {
    #[serde(flatten)]
    pull_request: GraphQlPullRequestSearchNode,
    #[serde(default)]
    review_threads: GraphQlConnection<GraphQlThreadResolution>,
    #[serde(default)]
    reviews: GraphQlConnection<GraphQlSubmittedReview>,
    #[serde(default)]
    commits: GraphQlConnection<GraphQlPullRequestCommitDate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlThreadResolution {
    is_resolved: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlSubmittedReview {
    author: Option<ApiUser>,
    submitted_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct GraphQlPullRequestCommitDate {
    commit: GraphQlCommitDate,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlCommitDate {
    committed_date: DateTime<Utc>,
}

pub(crate) fn viewer_pull_requests_from_graphql_value(value: Value) -> Result<ViewerPullRequests> {
    let data: GraphQlViewerPullRequestsData = graphql_data(value)?;
    let viewer = data.viewer.login;

    Ok(ViewerPullRequests {
        review_requested: data
            .review_requested
            .nodes
            .into_iter()
            .flatten()
            .filter_map(|node| node.into_domain(&viewer).transpose())
            .collect::<Result<_>>()?,
        authored: data
            .authored
            .nodes
            .into_iter()
            .flatten()
            .map(|node| node.into_domain(&viewer))
            .collect::<Result<_>>()?,
    })
}

impl GraphQlReviewRequestNode {
    /// `None` once the viewer has reviewed since the last request: GitHub's search keeps
    /// listing a pull request for a while after that.
    fn into_domain(self, viewer: &str) -> Result<Option<ViewerPullRequest>> {
        let latest_request = |from_viewer_s_team: bool| {
            self.timeline_items
                .nodes
                .iter()
                .flatten()
                .filter(|event| {
                    event.requested_reviewer.as_ref().is_some_and(|reviewer| {
                        if from_viewer_s_team {
                            reviewer.typename == "Team"
                        } else {
                            reviewer
                                .login
                                .as_deref()
                                .is_some_and(|login| login.eq_ignore_ascii_case(viewer))
                        }
                    })
                })
                .map(|event| event.created_at)
                .max()
        };
        let requested_from_viewer = latest_request(false);
        let requested_from_team = latest_request(true);
        let reviewed_at = self
            .viewer_latest_review
            .as_ref()
            .and_then(|review| review.submitted_at);
        if let (Some(reviewed_at), Some(requested_at)) =
            (reviewed_at, requested_from_viewer.max(requested_from_team))
            && reviewed_at > requested_at
        {
            return Ok(None);
        }

        Ok(Some(ViewerPullRequest {
            pull_request: self.pull_request.into_domain()?,
            // Any team may be another one, so the viewer's own request says more.
            waiting_since: requested_from_viewer.or(requested_from_team),
        }))
    }
}

impl GraphQlAuthoredNode {
    fn into_domain(self, viewer: &str) -> Result<ViewerPullRequest> {
        let last_commit = self
            .commits
            .nodes
            .into_iter()
            .flatten()
            .map(|commit| commit.commit.committed_date)
            .max();
        let last_review = self
            .reviews
            .nodes
            .into_iter()
            .flatten()
            // Replying to a comment counts as a review by the viewer.
            .filter(|review| {
                review
                    .author
                    .as_ref()
                    .is_none_or(|author| !author.login.eq_ignore_ascii_case(viewer))
            })
            .filter_map(|review| review.submitted_at)
            .max();
        let mut pull_request = self.pull_request.into_domain()?;
        pull_request.unresolved_threads = self
            .review_threads
            .nodes
            .iter()
            .flatten()
            .filter(|thread| !thread.is_resolved)
            .count();

        Ok(ViewerPullRequest {
            pull_request,
            waiting_since: last_commit.max(last_review),
        })
    }
}
