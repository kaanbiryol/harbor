/// Rows of a pull request search, shared by every query that lists pull requests.
/// The rollup counts cover all checks even though the connection requires a page size.
macro_rules! pull_request_search_results_fragment {
    () => {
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
        viewerPermission
        owner {
          login
        }
      }
      headRefName
      baseRefName
      headRefOid
      stack {
        number
        size
        baseRefName
      }
      stackEntry {
        position
      }
      createdAt
      updatedAt
      reviewDecision
      mergeStateStatus
      isMergeQueueEnabled
      isInMergeQueue
      viewerCanMergeAsAdmin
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
      assignees(first: 20) {
        nodes {
          login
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

pub(super) const REVIEW_THREADS_QUERY: &str = r#"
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
              }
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
"#;

pub(super) const PULL_REQUEST_ENRICHMENT_QUERY: &str = r#"
query HarborPullRequestEnrichment($ids: [ID!]!) {
  nodes(ids: $ids) {
    __typename
    ... on PullRequest {
      id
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
  }
  rateLimit {
    cost
    remaining
    limit
    used
  }
}
"#;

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

pub(super) const REVIEW_THREAD_COMMENTS_QUERY: &str = r#"
query HarborPullRequestReviewThreadComments($threadId: ID!, $after: String, $commentPageSize: Int!) {
  node(id: $threadId) {
    ... on PullRequestReviewThread {
      comments(first: $commentPageSize, after: $after) {
        pageInfo {
          hasNextPage
          endCursor
        }
        nodes {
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
"#;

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
