use std::collections::HashMap;

use chrono::Datelike;
use serde_json::json;

use super::super::{
    GitHubClient, PullRequestListFilter,
    test_support::{PULL_REQUEST_FILE_PAGE_LIMIT, RecordingTransport},
};
use crate::{ConditionalFetch, PullRequestPageCursor, ViewerPullRequest};
use harbor_domain::{
    FileViewedState, MergeMethod, MergeQueueState, PullRequestStackMembership, PullRequestState,
    RepoId, preferences::InboxSections,
};

#[test]
fn updates_pull_request_body() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "updatePullRequest": {
                "pullRequest": {
                    "id": "pr-node",
                    "body": "Updated description"
                }
            }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.update_pull_request_body("pr-node", "Updated description")).unwrap();

    let calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(calls.len(), 1);
    assert!(calls[0].0.contains("HarborUpdatePullRequest"));
    assert_eq!(
        calls[0].1,
        json!({
            "input": {
                "pullRequestId": "pr-node",
                "body": "Updated description",
            }
        })
    );
}

#[test]
fn adds_pull_request_people_and_labels() {
    let transport = RecordingTransport::default();
    let client = GitHubClient::new(transport.clone());

    smol::block_on(
        client
            .request_pull_request_reviewer(&RepoId::new("acme", "app").pull_request(7), "reviewer"),
    )
    .unwrap();
    smol::block_on(
        client.add_pull_request_assignee(&RepoId::new("acme", "app").pull_request(7), "assignee"),
    )
    .unwrap();
    smol::block_on(
        client.add_pull_request_label(&RepoId::new("acme", "app").pull_request(7), "needs-review"),
    )
    .unwrap();

    let posts = transport
        .posts
        .lock()
        .expect("posts mutex should not be poisoned");
    assert_eq!(
        posts.as_slice(),
        [
            (
                "/repos/acme/app/pulls/7/requested_reviewers".to_string(),
                json!({ "reviewers": ["reviewer"] }),
            ),
            (
                "/repos/acme/app/issues/7/assignees".to_string(),
                json!({ "assignees": ["assignee"] }),
            ),
            (
                "/repos/acme/app/issues/7/labels".to_string(),
                json!({ "labels": ["needs-review"] }),
            ),
        ]
    );
}

#[test]
fn removes_pull_request_people_and_labels() {
    let transport = RecordingTransport::default();
    let client = GitHubClient::new(transport.clone());
    let pull_request = RepoId::new("acme", "app").pull_request(7);

    smol::block_on(client.remove_pull_request_reviewer(&pull_request, "reviewer")).unwrap();
    smol::block_on(client.remove_pull_request_assignee(&pull_request, "assignee")).unwrap();
    smol::block_on(client.remove_pull_request_label(&pull_request, "area/ui + needs review?"))
        .unwrap();

    let deletes = transport
        .deletes
        .lock()
        .expect("deletes mutex should not be poisoned");
    assert_eq!(
        deletes.as_slice(),
        [
            (
                "/repos/acme/app/pulls/7/requested_reviewers".to_string(),
                json!({ "reviewers": ["reviewer"] }),
            ),
            (
                "/repos/acme/app/issues/7/assignees".to_string(),
                json!({ "assignees": ["assignee"] }),
            ),
            (
                "/repos/acme/app/issues/7/labels/area%2Fui%20%2B%20needs%20review%3F".to_string(),
                json!({}),
            ),
        ]
    );
}

#[test]
fn queries_repository_pull_request_filters() {
    for (filter, query) in [
        (
            PullRequestListFilter::Open,
            "repo:acme/app is:pr is:open archived:false sort:created-desc",
        ),
        (
            PullRequestListFilter::Closed,
            "repo:acme/app is:pr is:closed archived:false sort:created-desc",
        ),
        (
            PullRequestListFilter::NeedsReview,
            "repo:acme/app is:pr is:open archived:false review-requested:@me sort:created-desc",
        ),
    ] {
        let transport = RecordingTransport::default();
        *transport
            .graphql_response
            .lock()
            .expect("graphql response mutex should not be poisoned") = Some(json!({
            "data": {
                "search": {
                    "pageInfo": {
                        "hasNextPage": false,
                        "endCursor": null
                    },
                    "nodes": []
                }
            }
        }));
        let client = GitHubClient::new(transport.clone());

        smol::block_on(client.list_repository_pull_request_page(
            &RepoId::new("acme", "app"),
            filter,
            None,
            100,
        ))
        .unwrap();

        let calls = transport
            .graphql_calls
            .lock()
            .expect("graphql calls mutex should not be poisoned");
        assert_eq!(calls.len(), 1);
        assert!(calls[0].0.contains("HarborRepositoryPullRequests"));
        assert!(calls[0].0.contains("first: $first"));
        assert!(calls[0].0.contains("checkRunCountsByState"));
        assert!(calls[0].0.contains("statusContextCountsByState"));
        assert!(calls[0].0.contains("isMergeQueueEnabled"));
        assert!(calls[0].0.contains("viewerPermission"));
        assert!(calls[0].0.contains("viewerCanMergeAsAdmin"));
        assert!(calls[0].0.contains("labels(first: 20) @include"));
        assert_eq!(
            calls[0].1,
            json!({
                "searchQuery": query,
                "first": 100,
                "after": null,
                "includeLabels": false,
            })
        );
    }
}

#[test]
fn searches_repository_pull_requests_without_loading_the_inbox() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "search": {
                "issueCount": 1,
                "pageInfo": {
                    "hasNextPage": true,
                    "endCursor": "search-cursor"
                },
                "nodes": []
            }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    let page = smol::block_on(client.search_repository_pull_request_page(
        &RepoId::new("acme", "app"),
        PullRequestListFilter::Open,
        "authentication in:title label:\"security\"",
        None,
        25,
    ))
    .unwrap();

    assert_eq!(page.total_count, Some(1));
    assert_eq!(
        page.next_cursor,
        Some(PullRequestPageCursor::GraphQl("search-cursor".to_string()))
    );
    let calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].1,
        json!({
            "searchQuery": "repo:acme/app is:pr is:open archived:false (authentication in:title label:\"security\") sort:created-desc",
            "first": 25,
            "after": null,
            "includeLabels": true,
        })
    );
}

#[test]
fn lists_open_pull_request_sections_in_one_request() {
    let transport = RecordingTransport::default();
    let section = |count: usize, cursor: Option<&str>| {
        json!({
            "issueCount": count,
            "pageInfo": { "hasNextPage": cursor.is_some(), "endCursor": cursor },
            "nodes": []
        })
    };
    let mut authored = section(1, None);
    authored["nodes"] = json!([{
        "__typename": "PullRequest",
        "id": "pr-node-7",
        "number": 7,
        "title": "Show review activity",
        "url": "https://github.com/acme/app/pull/7",
        "repository": { "name": "app", "owner": { "login": "acme" } },
        "headRefName": "show-review-activity",
        "baseRefName": "add-review-events",
        "headRefOid": "abc123",
        "stack": { "number": 41, "size": 4, "baseRefName": "main" },
        "stackEntry": { "position": 2 }
    }]);
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "reviewRequested": section(1, None),
            "authored": authored,
            "others": section(30, Some("others-cursor"))
        }
    }));
    let client = GitHubClient::new(transport.clone());

    let sections = smol::block_on(client.list_open_pull_request_sections(
        &RepoId::new("acme", "app"),
        InboxSections::default(),
        "",
        25,
    ))
    .unwrap();

    assert_eq!(sections.review_requested.total_count, Some(1));
    assert_eq!(sections.authored.total_count, Some(1));
    assert_eq!(
        sections.authored.pull_requests[0].stack,
        Some(PullRequestStackMembership {
            number: 41,
            position: 2,
            size: 4,
            base_ref: "main".to_string(),
        })
    );
    assert_eq!(
        sections.others.next_cursor,
        Some(PullRequestPageCursor::GraphQl("others-cursor".to_string()))
    );
    let calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0]
            .0
            .contains("fragment HarborPullRequestSearchResults")
    );
    assert!(calls[0].0.contains("stack {"));
    assert!(calls[0].0.contains("stackEntry {"));
    assert!(transport.gets.lock().unwrap().is_empty());
    assert_eq!(
        calls[0].1,
        json!({
            "reviewRequestedQuery": "repo:acme/app is:pr is:open archived:false review-requested:@me sort:created-desc",
            "authoredQuery": "repo:acme/app is:pr is:open archived:false author:@me sort:created-desc",
            "othersQuery": "repo:acme/app is:pr is:open archived:false -author:@me -review-requested:@me sort:created-desc",
            "pinnedFirst": 100,
            "othersFirst": 25,
            "includeReviewRequested": true,
            "includeAuthored": true,
            "includeOthers": true,
            "includeLabels": false,
        })
    );
}

#[test]
fn skips_disabled_inbox_searches_and_applies_filters_to_enabled_sections() {
    let transport = RecordingTransport::default();
    let page = json!({
        "issueCount": 3,
        "pageInfo": { "hasNextPage": false, "endCursor": null },
        "nodes": []
    });
    *transport.graphql_response.lock().unwrap() = Some(json!({
        "data": { "reviewRequested": page.clone(), "others": page }
    }));
    let client = GitHubClient::new(transport.clone());
    let sections = smol::block_on(client.list_open_pull_request_sections(
        &RepoId::new("acme", "app"),
        InboxSections {
            authored: false,
            ..InboxSections::default()
        },
        "label:bug",
        25,
    ))
    .unwrap();

    assert_eq!(sections.review_requested.total_count, Some(3));
    assert_eq!(sections.authored.total_count, Some(0));
    assert_eq!(sections.others.total_count, Some(3));
    let calls = transport.graphql_calls.lock().unwrap();
    let (query, variables) = &calls[0];
    assert!(query.contains("@include(if: $includeAuthored)"));
    assert_eq!(variables["includeAuthored"], false);
    assert_eq!(variables["includeReviewRequested"], true);
    assert_eq!(variables["includeOthers"], true);
    assert_eq!(variables["includeLabels"], true);
    assert!(
        variables["reviewRequestedQuery"]
            .as_str()
            .unwrap()
            .contains("review-requested:@me (label:bug)")
    );
    assert!(
        variables["othersQuery"]
            .as_str()
            .unwrap()
            .contains("-review-requested:@me (label:bug)")
    );
}

#[test]
fn lists_the_viewer_s_pull_requests_with_what_they_wait_on() {
    let node = |number: u64, extra: serde_json::Value| {
        let mut node = json!({
            "__typename": "PullRequest",
            "id": format!("pr-node-{number}"),
            "number": number,
            "title": "Show review activity",
            "url": format!("https://github.com/acme/app/pull/{number}"),
            "repository": { "name": "app", "owner": { "login": "acme" } },
            "headRefName": "show-review-activity",
            "baseRefName": "main",
            "headRefOid": "abc123"
        });
        node.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        node
    };
    let request = |day: u32, reviewer: serde_json::Value| json!({ "createdAt": format!("2026-06-{day:02}T00:00:00Z"), "requestedReviewer": reviewer });
    let from_viewer = json!({ "__typename": "User", "login": "octocat" });
    let from_other = json!({ "__typename": "User", "login": "hubot" });
    let from_team = json!({ "__typename": "Team" });
    let transport = RecordingTransport::default();
    *transport.graphql_response.lock().unwrap() = Some(json!({
        "data": {
            "viewer": { "login": "octocat" },
            "reviewRequested": { "nodes": [
                node(1, json!({
                    "viewerLatestReview": { "submittedAt": "2026-06-02T00:00:00Z" },
                    "timelineItems": { "nodes": [
                        request(1, from_viewer.clone()),
                        request(3, from_viewer.clone()),
                        request(5, from_other),
                        request(6, from_team.clone())
                    ] }
                })),
                node(2, json!({
                    "viewerLatestReview": null,
                    "timelineItems": { "nodes": [request(4, from_team)] }
                })),
                // Reviewed after the request, so only the search still lists it.
                node(3, json!({
                    "viewerLatestReview": { "submittedAt": "2026-06-09T00:00:00Z" },
                    "timelineItems": { "nodes": [request(8, from_viewer)] }
                }))
            ] },
            "authored": { "nodes": [node(4, json!({
                "reviewThreads": { "nodes": [
                    { "isResolved": false }, { "isResolved": true }, { "isResolved": false }
                ] },
                "reviews": { "nodes": [
                    { "author": { "login": "hubot" }, "submittedAt": "2026-06-07T00:00:00Z" },
                    { "author": { "login": "octocat" }, "submittedAt": "2026-06-08T00:00:00Z" }
                ] },
                "commits": { "nodes": [
                    { "commit": { "committedDate": "2026-06-05T00:00:00Z" } }
                ] }
            }))] }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    let pull_requests = smol::block_on(client.list_viewer_pull_requests()).unwrap();

    let waiting = |list: &[ViewerPullRequest]| {
        list.iter()
            .map(|waiting| {
                (
                    waiting.pull_request.number,
                    waiting.waiting_since.map(|since| since.day()),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        waiting(&pull_requests.review_requested),
        [(1, Some(3)), (2, Some(4))]
    );
    assert_eq!(waiting(&pull_requests.authored), [(4, Some(7))]);
    assert_eq!(pull_requests.authored[0].pull_request.unresolved_threads, 2);

    let calls = transport.graphql_calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    let variables = &calls[0].1;
    assert_eq!(
        variables["reviewRequestedQuery"],
        "is:pr is:open archived:false review-requested:@me sort:updated-desc"
    );
    assert_eq!(
        variables["authoredQuery"],
        "is:pr is:open archived:false author:@me sort:updated-desc"
    );
}

#[test]
fn counts_repository_pull_requests() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "search": {
                "issueCount": 12
            }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    let count = smol::block_on(client.count_repository_pull_requests(
        &RepoId::new("acme", "app"),
        PullRequestListFilter::NeedsReview,
    ))
    .unwrap();

    assert_eq!(count, 12);
    let calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(calls.len(), 1);
    assert!(calls[0].0.contains("HarborRepositoryPullRequestCount"));
    assert!(calls[0].0.contains("issueCount"));
    assert!(!calls[0].0.contains("nodes"));
    assert_eq!(
        calls[0].1,
        json!({
            "searchQuery": "repo:acme/app is:pr is:open archived:false review-requested:@me sort:created-desc",
        })
    );
}

#[test]
fn lists_light_pull_request_pages_with_twenty_rows() {
    let transport = RecordingTransport::default();
    *transport
        .get_response
        .lock()
        .expect("get response mutex should not be poisoned") = Some(json!([]));
    let client = GitHubClient::new(transport.clone());

    let result = smol::block_on(client.list_repository_pull_requests_light_page(
        &RepoId::new("acme", "app"),
        PullRequestListFilter::Open,
        Some(PullRequestPageCursor::RestPage(2)),
        20,
        None,
    ))
    .unwrap();

    let ConditionalFetch::Modified { value, .. } = result else {
        panic!("expected modified response");
    };
    assert!(value.pull_requests.is_empty());
    assert_eq!(value.next_cursor, None);

    let conditional_calls = transport
        .conditional_gets
        .lock()
        .expect("conditional gets mutex should not be poisoned");
    assert!(conditional_calls.is_empty());
    let calls = transport
        .gets
        .lock()
        .expect("gets mutex should not be poisoned");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "/repos/acme/app/pulls");
    assert!(
        calls[0]
            .1
            .contains(&("per_page".to_string(), "20".to_string()))
    );
    assert!(
        calls[0]
            .1
            .contains(&("sort".to_string(), "created".to_string()))
    );
    assert!(
        calls[0]
            .1
            .contains(&("direction".to_string(), "desc".to_string()))
    );
    assert!(calls[0].1.contains(&("page".to_string(), "2".to_string())));
}

#[test]
fn enriches_pull_requests_by_node_ids() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "nodes": [{
                "__typename": "PullRequest",
                "id": "pr-node",
                "reviewDecision": "APPROVED",
                "mergeStateStatus": "CLEAN",
                "isMergeQueueEnabled": true,
                "isInMergeQueue": false,
                "viewerCanMergeAsAdmin": false,
                "repository": {
                    "viewerPermission": "WRITE"
                },
                "autoMergeRequest": null,
                "statusCheckRollup": {
                    "contexts": {
                        "totalCount": 2,
                        "checkRunCountsByState": [{ "state": "FAILURE", "count": 1 }],
                        "statusContextCountsByState": null
                    }
                }
            }]
        }
    }));
    let client = GitHubClient::new(transport.clone());

    let enrichments =
        smol::block_on(client.enrich_pull_requests_by_node_ids(&["pr-node".into()])).unwrap();

    assert_eq!(enrichments.len(), 1);
    assert_eq!(enrichments[0].node_id, "pr-node");
    assert_eq!(enrichments[0].checks_summary.total, 2);
    assert_eq!(enrichments[0].checks_summary.failed, 1);
    assert_eq!(enrichments[0].checks_summary.pending, 1);
    assert_eq!(
        enrichments[0].merge_capabilities.queue_state,
        MergeQueueState::Enabled
    );
    assert!(enrichments[0].merge_capabilities.viewer_can_queue);

    let calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(calls.len(), 1);
    assert!(calls[0].0.contains("HarborPullRequestEnrichment"));
    assert_eq!(calls[0].1, json!({ "ids": ["pr-node"] }));
}

#[test]
fn lists_pull_requests_by_node_id_and_skips_unreadable_ones() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "nodes": [
                null,
                {
                    "__typename": "PullRequest",
                    "id": "pr-node",
                    "number": 7,
                    "title": "Refresh me",
                    "url": "https://github.com/acme/app/pull/7",
                    "state": "MERGED",
                    "isDraft": false,
                    "author": { "login": "octocat", "avatarUrl": null },
                    "repository": { "name": "app", "owner": { "login": "acme" } },
                    "headRefName": "feature",
                    "baseRefName": "main",
                    "headRefOid": "def456",
                    "isCrossRepository": false,
                    "createdAt": "2026-06-01T10:00:00Z",
                    "updatedAt": "2026-06-02T10:00:00Z"
                }
            ]
        }
    }));
    let client = GitHubClient::new(transport.clone());

    let pull_requests =
        smol::block_on(client.list_pull_requests_by_node_ids(&["gone".into(), "pr-node".into()]))
            .expect("list pull requests by node id");

    assert_eq!(pull_requests.len(), 1);
    assert_eq!(pull_requests[0].number, 7);
    assert_eq!(pull_requests[0].head_sha, "def456");
    assert_eq!(pull_requests[0].state, PullRequestState::Merged);
}

#[test]
fn enriches_twenty_five_pull_requests_in_one_request() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "nodes": []
        }
    }));
    let client = GitHubClient::new(transport.clone());
    let node_ids = (1..=25)
        .map(|number| format!("pr-node-{number}"))
        .collect::<Vec<_>>();

    smol::block_on(client.enrich_pull_requests_by_node_ids(&node_ids)).unwrap();

    let calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1, json!({ "ids": node_ids }));
}

#[test]
fn lists_every_page_of_the_files_in_a_commit() {
    let page = |numbers: std::ops::Range<usize>| {
        let files = numbers
            .map(|number| {
                json!({
                    "filename": format!("src/{number}.rs"),
                    "status": "modified",
                    "additions": 1,
                    "deletions": 0,
                    "changes": 1,
                })
            })
            .collect::<Vec<_>>();
        json!({ "sha": "abc123", "files": files })
    };
    let transport = RecordingTransport::default();
    *transport
        .get_responses
        .lock()
        .expect("get responses mutex should not be poisoned") = vec![page(0..100), page(100..101)];
    *transport
        .get_response
        .lock()
        .expect("get response mutex should not be poisoned") = Some(page(0..0));
    let client = GitHubClient::new(transport.clone());

    let files =
        smol::block_on(client.list_commit_files(&RepoId::new("acme", "app"), "abc123")).unwrap();

    assert_eq!(files.len(), 101);
    assert_eq!(files[100].path, "src/100.rs");
    let gets = transport
        .gets
        .lock()
        .expect("gets mutex should not be poisoned");
    assert_eq!(gets[1].0, "/repos/acme/app/commits/abc123");
    assert!(gets[1].1.contains(&("page".to_string(), "2".to_string())));
}

#[test]
fn lists_pull_request_files_without_loading_viewed_states() {
    let transport = RecordingTransport::default();
    *transport
        .get_response
        .lock()
        .expect("get response mutex should not be poisoned") = Some(json!([
        {
            "filename": "src/lib.rs",
            "status": "modified",
            "additions": 2,
            "deletions": 1,
            "changes": 3,
            "patch": "@@ -1 +1 @@\n-old\n+new\n"
        }
    ]));
    let client = GitHubClient::new(transport.clone());

    let files =
        smol::block_on(client.list_pull_request_files(&RepoId::new("acme", "app").pull_request(7)))
            .unwrap();

    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "src/lib.rs");
    assert_eq!(files[0].viewed_state, FileViewedState::Unviewed);
    assert!(files[0].patch.is_some());
    let gets = transport
        .gets
        .lock()
        .expect("gets mutex should not be poisoned");
    assert_eq!(gets.len(), 1);
    assert_eq!(gets[0].0, "/repos/acme/app/pulls/7/files");
    assert!(gets[0].1.contains(&("per_page".into(), "100".into())));
    assert!(gets[0].1.contains(&("page".into(), "1".into())));
    assert!(
        transport
            .graphql_calls
            .lock()
            .expect("graphql calls mutex should not be poisoned")
            .is_empty()
    );
}

#[test]
fn lists_pull_request_file_viewed_states_by_path() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "repository": {
                "pullRequest": {
                    "id": "pr-node",
                    "files": {
                        "pageInfo": {
                            "hasNextPage": false,
                            "endCursor": null
                        },
                        "nodes": [
                            {
                                "path": "src/lib.rs",
                                "viewerViewedState": "VIEWED"
                            },
                            {
                                "path": "src/new.rs",
                                "viewerViewedState": "DISMISSED"
                            }
                        ]
                    }
                }
            }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    let viewed_states = smol::block_on(
        client.list_pull_request_file_viewed_states(&RepoId::new("acme", "app").pull_request(7)),
    )
    .unwrap();

    assert_eq!(
        viewed_states,
        HashMap::from([
            ("src/lib.rs".to_string(), FileViewedState::Viewed),
            (
                "src/new.rs".to_string(),
                FileViewedState::ChangedSinceViewed
            ),
        ])
    );
    let graphql_calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(graphql_calls.len(), 1);
    assert!(
        graphql_calls[0]
            .0
            .contains("HarborPullRequestFileViewedStates")
    );
    assert_eq!(
        graphql_calls[0].1,
        json!({
            "owner": "acme",
            "repo": "app",
            "number": 7,
            "first": 100,
            "after": null,
        })
    );
}

fn file_viewed_states_page(end_cursor: &str, has_next_page: bool, path: &str) -> serde_json::Value {
    json!({
        "pageInfo": { "hasNextPage": has_next_page, "endCursor": end_cursor },
        "totalCount": 250,
        "nodes": [{ "path": path, "viewerViewedState": "VIEWED" }]
    })
}

#[test]
fn loads_later_file_viewed_state_pages_in_one_query() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_responses
        .lock()
        .expect("graphql responses mutex should not be poisoned") = vec![
        json!({ "data": { "repository": { "pullRequest": {
            "files": file_viewed_states_page("MTAw", true, "a.rs")
        } } } }),
        json!({ "data": { "repository": { "pullRequest": {
            "page0": file_viewed_states_page("MjAw", true, "b.rs"),
            "page1": file_viewed_states_page("MjUw", false, "c.rs")
        } } } }),
    ];
    let client = GitHubClient::new(transport.clone());

    let viewed_states = smol::block_on(
        client.list_pull_request_file_viewed_states(&RepoId::new("acme", "app").pull_request(7)),
    )
    .unwrap();

    assert_eq!(
        viewed_states
            .into_keys()
            .collect::<std::collections::BTreeSet<_>>(),
        ["a.rs", "b.rs", "c.rs"].map(String::from).into()
    );
    let graphql_calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(graphql_calls.len(), 2);
    assert!(
        graphql_calls[1]
            .0
            .contains("HarborPullRequestFileViewedStatePages")
    );
    assert_eq!(
        graphql_calls[1].1,
        json!({
            "owner": "acme",
            "repo": "app",
            "number": 7,
            "first": 100,
            "after0": "MTAw",
            "after1": "MjAw",
        })
    );
}

#[test]
fn follows_file_viewed_state_cursors_that_are_not_file_offsets() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_responses
        .lock()
        .expect("graphql responses mutex should not be poisoned") = vec![
        json!({ "data": { "repository": { "pullRequest": {
            "files": file_viewed_states_page("opaque-1", true, "a.rs")
        } } } }),
        json!({ "data": { "repository": { "pullRequest": {
            "files": file_viewed_states_page("opaque-2", false, "b.rs")
        } } } }),
    ];
    let client = GitHubClient::new(transport.clone());

    let viewed_states = smol::block_on(
        client.list_pull_request_file_viewed_states(&RepoId::new("acme", "app").pull_request(7)),
    )
    .unwrap();

    assert_eq!(viewed_states.len(), 2);
    let graphql_calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(graphql_calls.len(), 2);
    assert!(
        graphql_calls[1]
            .0
            .contains("HarborPullRequestFileViewedStates(")
    );
    assert_eq!(graphql_calls[1].1["after"], json!("opaque-1"));
}

#[test]
fn stops_loading_file_viewed_states_at_the_page_limit() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "repository": {
                "pullRequest": {
                    "files": {
                        "pageInfo": { "hasNextPage": true, "endCursor": "file-cursor" },
                        "nodes": []
                    }
                }
            }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    let result = smol::block_on(
        client.list_pull_request_file_viewed_states(&RepoId::new("acme", "app").pull_request(7)),
    );

    assert!(result.unwrap().is_empty());
    assert_eq!(
        transport
            .graphql_calls
            .lock()
            .expect("graphql calls mutex should not be poisoned")
            .len(),
        PULL_REQUEST_FILE_PAGE_LIMIT
    );
}

#[test]
fn marks_pull_request_file_viewed() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "markFileAsViewed": {
                "pullRequest": {
                    "id": "pr-node"
                }
            }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.mark_pull_request_file_viewed("pr-node", "src/lib.rs")).unwrap();

    let graphql_calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(graphql_calls.len(), 1);
    assert!(graphql_calls[0].0.contains("HarborMarkFileAsViewed"));
    assert_eq!(
        graphql_calls[0].1,
        json!({
            "input": {
                "pullRequestId": "pr-node",
                "path": "src/lib.rs",
            }
        })
    );
}

#[test]
fn unmarks_pull_request_file_viewed() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "unmarkFileAsViewed": {
                "pullRequest": {
                    "id": "pr-node"
                }
            }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.unmark_pull_request_file_viewed("pr-node", "src/lib.rs")).unwrap();

    let graphql_calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(graphql_calls.len(), 1);
    assert!(graphql_calls[0].0.contains("HarborUnmarkFileAsViewed"));
    assert_eq!(
        graphql_calls[0].1,
        json!({
            "input": {
                "pullRequestId": "pr-node",
                "path": "src/lib.rs",
            }
        })
    );
}

#[test]
fn posts_pull_request_approval() {
    let transport = RecordingTransport::default();
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.approve_pull_request(
        &RepoId::new("acme", "app").pull_request(7),
        "abc123",
        None,
    ))
    .unwrap();

    let posts = transport
        .posts
        .lock()
        .expect("posts mutex should not be poisoned");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].0, "/repos/acme/app/pulls/7/reviews");
    assert_eq!(
        posts[0].1,
        json!({ "event": "APPROVE", "commit_id": "abc123" })
    );
}

#[test]
fn posts_pull_request_approval_with_body() {
    let transport = RecordingTransport::default();
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.approve_pull_request(
        &RepoId::new("acme", "app").pull_request(7),
        "abc123",
        Some("Looks good."),
    ))
    .unwrap();

    let posts = transport
        .posts
        .lock()
        .expect("posts mutex should not be poisoned");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].0, "/repos/acme/app/pulls/7/reviews");
    assert_eq!(
        posts[0].1,
        json!({
            "event": "APPROVE",
            "commit_id": "abc123",
            "body": "Looks good.",
        })
    );
}

#[test]
fn posts_pull_request_change_request() {
    let transport = RecordingTransport::default();
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.request_pull_request_changes(
        &RepoId::new("acme", "app").pull_request(7),
        "Please address the failing path.",
    ))
    .unwrap();

    let posts = transport
        .posts
        .lock()
        .expect("posts mutex should not be poisoned");
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].0, "/repos/acme/app/pulls/7/reviews");
    assert_eq!(
        posts[0].1,
        json!({
            "event": "REQUEST_CHANGES",
            "body": "Please address the failing path.",
        })
    );
}

#[test]
fn puts_pull_request_squash_merge() {
    let transport = RecordingTransport::default();
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.merge_pull_request(
        &RepoId::new("acme", "app").pull_request(7),
        "abc123",
        MergeMethod::Squash,
    ))
    .unwrap();

    let puts = transport
        .puts
        .lock()
        .expect("puts mutex should not be poisoned");
    assert_eq!(puts.len(), 1);
    assert_eq!(puts[0].0, "/repos/acme/app/pulls/7/merge");
    assert_eq!(
        puts[0].1,
        json!({
            "sha": "abc123",
            "merge_method": "squash",
        })
    );
}

#[test]
fn enables_pull_request_merge_when_ready() {
    let transport = RecordingTransport::default();
    *transport
        .graphql_response
        .lock()
        .expect("graphql response mutex should not be poisoned") = Some(json!({
        "data": {
            "enablePullRequestAutoMerge": {
                "pullRequest": { "id": "pr-node" }
            }
        }
    }));
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.merge_pull_request_when_ready("pr-node", "abc123")).unwrap();

    let calls = transport
        .graphql_calls
        .lock()
        .expect("graphql calls mutex should not be poisoned");
    assert_eq!(calls.len(), 1);
    assert!(calls[0].0.contains("HarborMergePullRequestWhenReady"));
    assert!(calls[0].0.contains("enablePullRequestAutoMerge"));
    assert_eq!(
        calls[0].1,
        json!({
            "input": {
                "pullRequestId": "pr-node",
                "expectedHeadOid": "abc123",
            }
        })
    );
}

#[test]
fn dequeues_a_pull_request_by_node_id() {
    let transport = RecordingTransport::default();
    *transport.graphql_response.lock().unwrap() = Some(json!({
        "data": {"dequeuePullRequest": {"mergeQueueEntry": {"id": "queue-entry"}}}
    }));
    let client = GitHubClient::new(transport.clone());

    smol::block_on(client.dequeue_pull_request("pr-node")).unwrap();

    let calls = transport.graphql_calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    let (query, variables) = &calls[0];
    assert!(query.contains("dequeuePullRequest(input: $input)"));
    assert_eq!(*variables, json!({"input": {"id": "pr-node"}}));
}

#[test]
fn changes_pull_request_draft_status_and_checks_the_result() {
    let transport = RecordingTransport::default();
    let client = GitHubClient::new(transport.clone());

    for (is_draft, mutation) in [
        (false, "markPullRequestReadyForReview"),
        (true, "convertPullRequestToDraft"),
    ] {
        for reported_draft in [false, true] {
            *transport.graphql_response.lock().unwrap() = Some(json!({
                "data": {(mutation): {"pullRequest": {"isDraft": reported_draft}}}
            }));
            assert_eq!(
                smol::block_on(client.set_pull_request_draft("pr-node", is_draft)).is_ok(),
                is_draft == reported_draft
            );
        }
        let calls = std::mem::take(&mut *transport.graphql_calls.lock().unwrap());
        assert_eq!(calls.len(), 2);
        for (query, variables) in calls {
            assert!(query.contains(&format!("{mutation}(input: $input)")));
            assert_eq!(variables, json!({"input": {"pullRequestId": "pr-node"}}));
        }
    }
}

#[test]
fn puts_pull_request_merge_methods() {
    for (method, expected) in [
        (MergeMethod::Merge, "merge"),
        (MergeMethod::Rebase, "rebase"),
    ] {
        let transport = RecordingTransport::default();
        let client = GitHubClient::new(transport.clone());

        smol::block_on(client.merge_pull_request(
            &RepoId::new("acme", "app").pull_request(7),
            "abc123",
            method,
        ))
        .unwrap();

        let puts = transport
            .puts
            .lock()
            .expect("puts mutex should not be poisoned");
        assert_eq!(puts.len(), 1);
        assert_eq!(puts[0].0, "/repos/acme/app/pulls/7/merge");
        assert_eq!(
            puts[0].1,
            json!({
                "sha": "abc123",
                "merge_method": expected,
            })
        );
    }
}

#[test]
fn lists_and_updates_notification_threads() {
    use harbor_domain::notifications::NotificationThreadAction;

    let transport = RecordingTransport::default();
    *transport
        .conditional_get_response
        .lock()
        .expect("conditional get response mutex should not be poisoned") =
        Some(ConditionalFetch::Modified {
            value: json!([]),
            validator: None,
        });
    let client = GitHubClient::new(transport.clone());

    let threads = smol::block_on(client.list_notifications(None)).unwrap();
    assert!(matches!(threads, ConditionalFetch::Modified { value, .. } if value.is_empty()));
    smol::block_on(client.update_notification_thread("9", NotificationThreadAction::MarkRead))
        .unwrap();
    smol::block_on(client.update_notification_thread("9", NotificationThreadAction::MarkDone))
        .unwrap();
    smol::block_on(client.update_notification_thread("9", NotificationThreadAction::Unsubscribe))
        .unwrap();
    let last_read_at = chrono::DateTime::parse_from_rfc3339("2026-01-02T03:04:05Z")
        .unwrap()
        .to_utc();
    smol::block_on(client.mark_all_notifications_read(last_read_at)).unwrap();

    let gets = transport
        .conditional_gets
        .lock()
        .expect("conditional gets mutex should not be poisoned");
    assert_eq!(gets[0].0, "/notifications");
    assert!(gets[0].1.contains(&("all".to_string(), "true".to_string())));
    let patches = transport
        .patches
        .lock()
        .expect("patches mutex should not be poisoned");
    assert_eq!(patches[0].0, "/notifications/threads/9");
    assert_eq!(
        *transport
            .deletes
            .lock()
            .expect("deletes mutex should not be poisoned"),
        vec![
            ("/notifications/threads/9".to_string(), json!({})),
            (
                "/notifications/threads/9/subscription".to_string(),
                json!({}),
            ),
        ]
    );
    let puts = transport
        .puts
        .lock()
        .expect("puts mutex should not be poisoned");
    assert_eq!(puts[0].0, "/notifications");
    assert_eq!(puts[0].1["last_read_at"], "2026-01-02T03:04:05Z");
}
