/// The fields behind a pull request's review, merge and check state, shared by every query
/// that reads them so their selections cannot drift apart.
/// The rollup counts cover all checks even though the connection requires a page size.
macro_rules! pull_request_status_fragment {
    () => {
        r#"
fragment HarborPullRequestStatus on PullRequest {
  reviewDecision
  mergeStateStatus
  isMergeQueueEnabled
  isInMergeQueue
  viewerCanMergeAsAdmin
  repository {
    viewerPermission
  }
  autoMergeRequest {
    enabledAt
  }
  statusCheckRollup {
    contexts(first: 1) {
      totalCount
      checkRunCountsByState { state count }
      statusContextCountsByState { state count }
    }
  }
}
"#
    };
}

/// A pull request row, shared by every query that maps its nodes into `PullRequest`.
macro_rules! pull_request_summary_fragment {
    () => {
        concat!(
            r#"
fragment HarborPullRequestSummary on PullRequest {
  id
  number
  title
  url
  state
  isDraft
  author {
    login
    avatarUrl(size: 48)
  }
  repository {
    name
    owner {
      login
    }
  }
  headRefName
  baseRefName
  headRefOid
  isCrossRepository
  createdAt
  updatedAt
  ...HarborPullRequestStatus
}
"#,
            pull_request_status_fragment!()
        )
    };
}

pub(super) const PULL_REQUEST_SUMMARY_FRAGMENT: &str = pull_request_summary_fragment!();

/// Rows of a pull request search, shared by every query that lists pull requests.
macro_rules! pull_request_search_results_fragment {
    () => {
        concat!(
            r#"
fragment HarborPullRequestSearchResults on SearchResultItemConnection {
  issueCount
  pageInfo {
    hasNextPage
    endCursor
  }
  nodes {
    __typename
    ... on PullRequest {
      ...HarborPullRequestSummary
      stack {
        number
        size
        baseRefName
      }
      stackEntry {
        position
      }
      assignees(first: 20) {
        nodes {
          login
          avatarUrl(size: 48)
        }
      }
      labels(first: 20) @include(if: $includeLabels) {
        nodes {
          name
          color
        }
      }
    }
  }
}
"#,
            pull_request_summary_fragment!()
        )
    };
}

/// A review comment, shared by the query that loads threads and the one that pages through a
/// long thread. Reactions are counted through `reactors` because GitHub deprecated `users`,
/// which leaves out bots and organizations.
macro_rules! review_comment_fragment {
    () => {
        r#"
fragment HarborReviewComment on PullRequestReviewComment {
  id
  url
  pullRequestReview {
    id
    databaseId
  }
  body
  author {
    login
    avatarUrl(size: 48)
  }
  createdAt
  updatedAt
  path
  line
  originalLine
  viewerDidAuthor
  viewerCanUpdate
  viewerCanDelete
  viewerCanReact
  reactionGroups {
    content
    viewerHasReacted
    reactors {
      totalCount
    }
  }
}
"#
    };
}

pub(super) const REPOSITORY_PULL_REQUESTS_QUERY: &str = concat!(
    r#"
query HarborRepositoryPullRequests(
  $searchQuery: String!,
  $first: Int!,
  $after: String,
  $includeLabels: Boolean!
) {
  search(query: $searchQuery, type: ISSUE, first: $first, after: $after) {
    ...HarborPullRequestSearchResults
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}
"#,
    pull_request_search_results_fragment!()
);

/// The enabled inbox sections in one request, with the viewer's sections pinned to page one.
pub(super) const OPEN_PULL_REQUEST_SECTIONS_QUERY: &str = concat!(
    r#"
query HarborOpenPullRequestSections(
  $reviewRequestedQuery: String!,
  $authoredQuery: String!,
  $othersQuery: String!,
  $pinnedFirst: Int!,
  $othersFirst: Int!,
  $includeReviewRequested: Boolean!,
  $includeAuthored: Boolean!,
  $includeOthers: Boolean!,
  $includeLabels: Boolean!
) {
  reviewRequested: search(query: $reviewRequestedQuery, type: ISSUE, first: $pinnedFirst) @include(if: $includeReviewRequested) {
    ...HarborPullRequestSearchResults
  }
  authored: search(query: $authoredQuery, type: ISSUE, first: $pinnedFirst) @include(if: $includeAuthored) {
    ...HarborPullRequestSearchResults
  }
  others: search(query: $othersQuery, type: ISSUE, first: $othersFirst) @include(if: $includeOthers) {
    ...HarborPullRequestSearchResults
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}
"#,
    pull_request_search_results_fragment!()
);

/// The viewer's review requests and own pull requests, each with what tells how long it has
/// waited. Threads carry no comments, which would multiply the rate limit cost by their count.
pub(super) const VIEWER_PULL_REQUESTS_QUERY: &str = concat!(
    r#"
query HarborViewerPullRequests(
  $reviewRequestedQuery: String!,
  $authoredQuery: String!,
  $first: Int!
) {
  viewer {
    login
  }
  reviewRequested: search(query: $reviewRequestedQuery, type: ISSUE, first: $first) {
    nodes {
      ...HarborViewerPullRequest
      ... on PullRequest {
        viewerLatestReview {
          submittedAt
        }
        timelineItems(last: 20, itemTypes: [REVIEW_REQUESTED_EVENT]) {
          nodes {
            ... on ReviewRequestedEvent {
              createdAt
              requestedReviewer {
                __typename
                ... on User {
                  login
                }
              }
            }
          }
        }
      }
    }
  }
  authored: search(query: $authoredQuery, type: ISSUE, first: $first) {
    nodes {
      ...HarborViewerPullRequest
      ... on PullRequest {
        reviewThreads(first: 100) {
          nodes {
            isResolved
          }
        }
        reviews(last: 10) {
          nodes {
            author {
              login
            }
            submittedAt
          }
        }
        commits(last: 1) {
          nodes {
            commit {
              committedDate
            }
          }
        }
      }
    }
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}

fragment HarborViewerPullRequest on PullRequest {
  __typename
  ...HarborPullRequestSummary
  stack {
    number
    size
    baseRefName
  }
  stackEntry {
    position
  }
}
"#,
    pull_request_summary_fragment!()
);

pub(super) const REPOSITORY_PULL_REQUEST_COUNT_QUERY: &str = r#"
query HarborRepositoryPullRequestCount($searchQuery: String!) {
  search(query: $searchQuery, type: ISSUE, first: 1) {
    issueCount
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}
"#;

pub(super) const REVIEW_THREADS_QUERY: &str = concat!(
    r#"
query HarborPullRequestReviewThreads(
  $owner: String!,
  $repo: String!,
  $number: Int!,
  $after: String,
  $threadPageSize: Int!,
  $commentPageSize: Int!
) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      reviewThreads(first: $threadPageSize, after: $after) {
        pageInfo {
          hasNextPage
          endCursor
        }
        nodes {
          id
          path
          diffSide
          line
          startLine
          startDiffSide
          originalLine
          isResolved
          isOutdated
          comments(first: $commentPageSize) {
            nodes {
              ...HarborReviewComment
            }
            pageInfo {
              hasNextPage
              endCursor
            }
          }
        }
      }
    }
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}
"#,
    review_comment_fragment!()
);

pub(super) const PULL_REQUEST_ENRICHMENT_QUERY: &str = concat!(
    r#"
query HarborPullRequestEnrichment($ids: [ID!]!) {
  nodes(ids: $ids) {
    __typename
    ... on PullRequest {
      id
      ...HarborPullRequestStatus
    }
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}
"#,
    pull_request_status_fragment!()
);

pub(super) const PULL_REQUESTS_BY_NODE_ID_QUERY: &str = concat!(
    r#"
query HarborPullRequestsByNodeId($ids: [ID!]!) {
  nodes(ids: $ids) {
    __typename
    ...HarborPullRequestSummary
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}
"#,
    pull_request_summary_fragment!()
);

pub(super) const PULL_REQUEST_FILE_VIEWED_STATES_QUERY: &str = r#"
query HarborPullRequestFileViewedStates(
  $owner: String!,
  $repo: String!,
  $number: Int!,
  $first: Int!,
  $after: String
) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      files(first: $first, after: $after) {
        pageInfo {
          hasNextPage
          endCursor
        }
        totalCount
        nodes {
          path
          viewerViewedState
        }
      }
    }
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}
"#;

/// `page_count` pages of a pull request's file viewed states, each under its own alias, so the
/// pages after the first load in one request instead of one request per page.
pub(super) fn pull_request_file_viewed_state_pages_query(page_count: usize) -> String {
    let variables = (0..page_count)
        .map(|index| format!(", $after{index}: String!"))
        .collect::<String>();
    let pages = (0..page_count)
        .map(|index| {
            format!(
                r#"
      page{index}: files(first: $first, after: $after{index}) {{
        pageInfo {{
          hasNextPage
          endCursor
        }}
        nodes {{
          path
          viewerViewedState
        }}
      }}"#
            )
        })
        .collect::<String>();

    format!(
        r#"
query HarborPullRequestFileViewedStatePages(
  $owner: String!,
  $repo: String!,
  $number: Int!,
  $first: Int!{variables}
) {{
  repository(owner: $owner, name: $repo) {{
    pullRequest(number: $number) {{{pages}
    }}
  }}
  rateLimit {{
    cost
    remaining
    limit
    used
  }}
}}
"#
    )
}

/// The next comment page of `thread_count` review threads, each under its own alias, so
/// threads with replies share a request instead of costing one each.
pub(super) fn review_thread_comments_query(thread_count: usize) -> String {
    let variables = (0..thread_count)
        .map(|index| format!(", $thread{index}: ID!, $after{index}: String"))
        .collect::<String>();
    let threads = (0..thread_count)
        .map(|index| {
            format!(
                r#"
  thread{index}: node(id: $thread{index}) {{
    ... on PullRequestReviewThread {{
      comments(first: $commentPageSize, after: $after{index}) {{
        pageInfo {{
          hasNextPage
          endCursor
        }}
        nodes {{
          ...HarborReviewComment
        }}
      }}
    }}
  }}"#
            )
        })
        .collect::<String>();

    format!(
        r#"
query HarborPullRequestReviewThreadComments($commentPageSize: Int!{variables}) {{{threads}
  rateLimit {{
    cost
    remaining
    limit
    used
  }}
}}
{}"#,
        review_comment_fragment!()
    )
}

pub(super) const MARK_FILE_AS_VIEWED_MUTATION: &str = r#"
mutation HarborMarkFileAsViewed($input: MarkFileAsViewedInput!) {
  markFileAsViewed(input: $input) {
    pullRequest {
      id
    }
  }
}
"#;

pub(super) const UNMARK_FILE_AS_VIEWED_MUTATION: &str = r#"
mutation HarborUnmarkFileAsViewed($input: UnmarkFileAsViewedInput!) {
  unmarkFileAsViewed(input: $input) {
    pullRequest {
      id
    }
  }
}
"#;

pub(super) const UPDATE_PULL_REQUEST_MUTATION: &str = r#"
mutation HarborUpdatePullRequest($input: UpdatePullRequestInput!) {
  updatePullRequest(input: $input) {
    pullRequest {
      id
      body
    }
  }
}
"#;

pub(super) const MERGE_PULL_REQUEST_WHEN_READY_MUTATION: &str = r#"
mutation HarborMergePullRequestWhenReady($input: EnablePullRequestAutoMergeInput!) {
  enablePullRequestAutoMerge(input: $input) {
    pullRequest {
      id
    }
  }
}
"#;

pub(super) const DEQUEUE_PULL_REQUEST_MUTATION: &str = r#"
mutation HarborDequeuePullRequest($input: DequeuePullRequestInput!) {
  dequeuePullRequest(input: $input) {
    mergeQueueEntry { id }
  }
}
"#;

pub(super) const MARK_PULL_REQUEST_READY_FOR_REVIEW_MUTATION: &str = r#"
mutation HarborMarkPullRequestReadyForReview($input: MarkPullRequestReadyForReviewInput!) {
  markPullRequestReadyForReview(input: $input) {
    pullRequest { isDraft }
  }
}
"#;

pub(super) const CONVERT_PULL_REQUEST_TO_DRAFT_MUTATION: &str = r#"
mutation HarborConvertPullRequestToDraft($input: ConvertPullRequestToDraftInput!) {
  convertPullRequestToDraft(input: $input) {
    pullRequest { isDraft }
  }
}
"#;

pub(super) const ADD_PULL_REQUEST_REVIEW_MUTATION: &str = r#"
mutation HarborAddPullRequestReview($input: AddPullRequestReviewInput!) {
  addPullRequestReview(input: $input) {
    pullRequestReview {
      id
      state
    }
  }
}
"#;

pub(super) const ADD_PULL_REQUEST_REVIEW_THREAD_MUTATION: &str = r#"
mutation HarborAddPullRequestReviewThread($input: AddPullRequestReviewThreadInput!) {
  addPullRequestReviewThread(input: $input) {
    thread {
      id
    }
  }
}
"#;

pub(super) const ADD_PULL_REQUEST_REVIEW_THREAD_REPLY_MUTATION: &str = r#"
mutation HarborAddPullRequestReviewThreadReply($input: AddPullRequestReviewThreadReplyInput!) {
  addPullRequestReviewThreadReply(input: $input) {
    comment {
      id
    }
  }
}
"#;

pub(super) const RESOLVE_REVIEW_THREAD_MUTATION: &str = r#"
mutation HarborResolveReviewThread($input: ResolveReviewThreadInput!) {
  resolveReviewThread(input: $input) {
    thread {
      id
      isResolved
    }
  }
}
"#;

pub(super) const UNRESOLVE_REVIEW_THREAD_MUTATION: &str = r#"
mutation HarborUnresolveReviewThread($input: UnresolveReviewThreadInput!) {
  unresolveReviewThread(input: $input) {
    thread {
      id
      isResolved
    }
  }
}
"#;

pub(super) const UPDATE_REVIEW_COMMENT_MUTATION: &str = r#"
mutation HarborUpdateReviewComment($input: UpdatePullRequestReviewCommentInput!) {
  updatePullRequestReviewComment(input: $input) {
    pullRequestReviewComment {
      id
      body
    }
  }
}
"#;

pub(super) const DELETE_REVIEW_COMMENT_MUTATION: &str = r#"
mutation HarborDeleteReviewComment($input: DeletePullRequestReviewCommentInput!) {
  deletePullRequestReviewComment(input: $input) {
    pullRequestReviewComment {
      id
    }
  }
}
"#;

pub(super) const ADD_REACTION_MUTATION: &str = r#"
mutation HarborAddReaction($input: AddReactionInput!) {
  addReaction(input: $input) {
    reaction {
      id
    }
  }
}
"#;

pub(super) const REMOVE_REACTION_MUTATION: &str = r#"
mutation HarborRemoveReaction($input: RemoveReactionInput!) {
  removeReaction(input: $input) {
    reaction {
      id
    }
  }
}
"#;

pub(super) const SUBMIT_PULL_REQUEST_REVIEW_MUTATION: &str = r#"
mutation HarborSubmitPullRequestReview($input: SubmitPullRequestReviewInput!) {
  submitPullRequestReview(input: $input) {
    pullRequestReview {
      id
      state
    }
  }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// The names that directly follow `marker`, in order: fragment spreads after `...` or
    /// fragment definitions after `fragment `.
    fn names_after<'a>(document: &'a str, marker: &str) -> Vec<&'a str> {
        let mut names = document
            .split(marker)
            .skip(1)
            .filter_map(|rest| {
                rest.split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
                    .next()
                    .filter(|name| !name.is_empty())
            })
            .collect::<Vec<_>>();
        names.sort_unstable();
        names
    }

    #[test]
    fn queries_define_each_fragment_they_spread_exactly_once() {
        for (query, fragments) in [
            (
                REPOSITORY_PULL_REQUESTS_QUERY,
                vec![
                    "HarborPullRequestSearchResults",
                    "HarborPullRequestStatus",
                    "HarborPullRequestSummary",
                ],
            ),
            (
                OPEN_PULL_REQUEST_SECTIONS_QUERY,
                vec![
                    "HarborPullRequestSearchResults",
                    "HarborPullRequestStatus",
                    "HarborPullRequestSummary",
                ],
            ),
            (
                PULL_REQUEST_ENRICHMENT_QUERY,
                vec!["HarborPullRequestStatus"],
            ),
            (
                PULL_REQUESTS_BY_NODE_ID_QUERY,
                vec!["HarborPullRequestStatus", "HarborPullRequestSummary"],
            ),
            (REVIEW_THREADS_QUERY, vec!["HarborReviewComment"]),
            (
                review_thread_comments_query(2).as_str(),
                vec!["HarborReviewComment"],
            ),
            (REPOSITORY_PULL_REQUEST_COUNT_QUERY, vec![]),
            (PULL_REQUEST_FILE_VIEWED_STATES_QUERY, vec![]),
            (
                pull_request_file_viewed_state_pages_query(2).as_str(),
                vec![],
            ),
        ] {
            let mut spreads = names_after(query, "...");
            spreads.dedup();

            assert_eq!(names_after(query, "\nfragment "), fragments, "{query}");
            assert_eq!(spreads, fragments, "{query}");
        }
    }

    #[test]
    fn pull_request_queries_select_the_fields_their_mapping_reads() {
        for query in [
            REPOSITORY_PULL_REQUESTS_QUERY,
            OPEN_PULL_REQUEST_SECTIONS_QUERY,
            PULL_REQUEST_ENRICHMENT_QUERY,
            PULL_REQUEST_SUMMARY_FRAGMENT,
        ] {
            for field in [
                "reviewDecision",
                "mergeStateStatus",
                "isMergeQueueEnabled",
                "isInMergeQueue",
                "viewerCanMergeAsAdmin",
                "viewerPermission",
                "autoMergeRequest",
                "statusCheckRollup",
            ] {
                assert!(query.contains(field), "{field} is missing from {query}");
            }
        }
    }

    #[test]
    fn review_comment_queries_select_reaction_counts() {
        for query in [
            REVIEW_THREADS_QUERY,
            review_thread_comments_query(2).as_str(),
        ] {
            let reactions = query
                .split_once("reactionGroups {")
                .map(|(_, rest)| rest)
                .unwrap_or_default();

            assert!(reactions.contains("viewerHasReacted"), "{query}");
            assert!(
                reactions.contains("reactors {\n      totalCount"),
                "{query}"
            );
        }
    }
}
