use serde_json::json;

use super::coordinator::{GitHubRequest, GitHubRequestKind};
use super::errors::{is_connection_failure, map_gh_auth_status_failure, map_http_failure};
use super::*;

#[test]
fn parses_included_rate_limit_headers_and_json_body() {
    let output = concat!(
        "HTTP/2 200 OK\r\n",
        "x-ratelimit-limit: 5000\r\n",
        "x-ratelimit-remaining: 42\r\n",
        "x-ratelimit-reset: 1770000000\r\n",
        "x-ratelimit-resource: graphql\r\n",
        "x-ratelimit-used: 12\r\n",
        "retry-after: 5\r\n",
        "\r\n",
        "{\"data\":{\"viewer\":{\"login\":\"octocat\"}}}"
    );

    let parsed = parse_json_output(output.as_bytes()).unwrap();

    assert_eq!(
        parsed.value,
        json!({ "data": { "viewer": { "login": "octocat" } } })
    );
    assert_eq!(parsed.metadata.status_code, Some(200));
    assert_eq!(parsed.metadata.rate_limit.remaining, Some(42));
    assert_eq!(parsed.metadata.rate_limit.limit, Some(5000));
    assert_eq!(
        parsed.metadata.rate_limit.reset_epoch_seconds,
        Some(1_770_000_000)
    );
    assert_eq!(
        parsed.metadata.rate_limit.resource.as_deref(),
        Some("graphql")
    );
    assert_eq!(parsed.metadata.rate_limit.used, Some(12));
    assert_eq!(parsed.metadata.rate_limit.retry_after_seconds, Some(5));
}

#[test]
fn treats_header_only_success_as_null_json() {
    let output = concat!(
        "HTTP/2 204 No Content\r\n",
        "x-ratelimit-remaining: 41\r\n",
        "\r\n"
    );

    let parsed = parse_json_output(output.as_bytes()).unwrap();

    assert_eq!(parsed.value, Value::Null);
    assert_eq!(parsed.metadata.status_code, Some(204));
    assert_eq!(parsed.metadata.rate_limit.remaining, Some(41));
}

#[test]
fn parses_conditional_not_modified_metadata() {
    let output = concat!(
        "HTTP/2 304 Not Modified\r\n",
        "etag: \"abc\"\r\n",
        "last-modified: Wed, 01 May 2026 10:00:00 GMT\r\n",
        "x-ratelimit-resource: core\r\n",
        "x-ratelimit-remaining: 4999\r\n",
        "\r\n"
    );

    let parsed = parse_json_output(output.as_bytes()).unwrap();

    assert_eq!(parsed.value, Value::Null);
    assert_eq!(parsed.metadata.status_code, Some(304));
    assert_eq!(
        parsed.metadata.validator,
        Some(HttpCacheValidator {
            etag: Some("\"abc\"".to_string()),
            last_modified: Some("Wed, 01 May 2026 10:00:00 GMT".to_string()),
        })
    );
    assert_eq!(parsed.metadata.rate_limit.resource.as_deref(), Some("core"));
    assert_eq!(parsed.metadata.rate_limit.remaining, Some(4999));
}

#[test]
fn maps_graphql_primary_rate_limit_errors() {
    let metadata = GitHubRateLimitStatus {
        retry_after_seconds: None,
        reset_epoch_seconds: Some(1_770_000_000),
        resource: Some("graphql".to_string()),
        remaining: Some(0),
        limit: Some(5000),
        used: None,
    };
    let value = json!({
        "data": { "viewer": { "login": "octocat" } },
        "errors": [
            {
                "type": "RATE_LIMITED",
                "message": "API rate limit exceeded"
            }
        ]
    });

    let error = graphql_error(&value, GitHubRequestKind::Read, &metadata).unwrap();

    match error {
        GitHubError::RateLimited(limit) => {
            assert_eq!(limit.message, "API rate limit exceeded");
            assert_eq!(limit.status.reset_epoch_seconds, Some(1_770_000_000));
            assert_eq!(limit.status.remaining, Some(0));
            assert_eq!(limit.status.limit, Some(5000));
            assert_eq!(limit.status.resource.as_deref(), Some("graphql"));
        }
        other => panic!("expected primary rate limit error, got {other:?}"),
    }
}

#[test]
fn graphql_errors_fail_mutations_and_queries_without_data() {
    let rate_limit = GitHubRateLimitStatus::default();
    let errors = json!([
        { "type": "UNPROCESSABLE", "message": "Pull request is in clean status" },
        { "message": "Second problem" }
    ]);
    let partial = json!({ "data": { "nodes": [null] }, "errors": errors });
    let rejected = json!({ "data": null, "errors": errors });
    let without_data = json!({ "errors": errors });
    let root_errors = json!([
        { "type": "UNPROCESSABLE", "path": ["nodes", 0], "message": "Pull request is in clean status" },
        { "path": ["repository"], "message": "Second problem" }
    ]);
    let missing_root = json!({
        "data": { "nodes": [null], "repository": null, "rateLimit": { "cost": 1 } },
        "errors": root_errors
    });

    for (value, kind) in [
        (&partial, GitHubRequestKind::Mutation),
        (&rejected, GitHubRequestKind::Mutation),
        (&rejected, GitHubRequestKind::Read),
        (&without_data, GitHubRequestKind::Read),
        (&partial, GitHubRequestKind::Read),
        (&missing_root, GitHubRequestKind::Read),
    ] {
        match graphql_error(value, kind, &rate_limit) {
            Some(GitHubError::Http { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "Pull request is in clean status; Second problem");
            }
            other => panic!("expected {kind:?} to fail for {value}, got {other:?}"),
        }
    }
}

#[test]
fn graphql_queries_keep_partial_data_and_clean_responses_pass() {
    let rate_limit = GitHubRateLimitStatus::default();
    let partial = json!({
        "data": { "nodes": [null] },
        "errors": [{
            "type": "NOT_FOUND",
            "path": ["nodes", 0],
            "message": "Could not resolve to a node"
        }]
    });
    let clean = json!({ "data": { "viewer": { "login": "octocat" } } });
    let empty_errors = json!({ "data": null, "errors": [] });

    assert!(graphql_error(&partial, GitHubRequestKind::Read, &rate_limit).is_none());
    for kind in [GitHubRequestKind::Read, GitHubRequestKind::Mutation] {
        assert!(graphql_error(&clean, kind, &rate_limit).is_none());
        assert!(graphql_error(&empty_errors, kind, &rate_limit).is_none());
    }
}

#[test]
fn classifies_graphql_documents_by_their_first_operation_keyword() {
    for mutation in [
        "mutation HarborAddReaction($input: AddReactionInput!) { addReaction(input: $input) { reaction { id } } }",
        "\n  mutation HarborAddReaction { addReaction { reaction { id } } }",
        "# Adds a reaction.\n# query is not the keyword here\nmutation HarborAddReaction { addReaction { reaction { id } } }",
        "mutation{ addReaction { reaction { id } } }",
        "mutation($input: AddReactionInput!) { addReaction(input: $input) { reaction { id } } }",
    ] {
        assert!(is_graphql_mutation(mutation), "{mutation}");
        assert_eq!(
            GitHubRequest::graphql(mutation).kind,
            GitHubRequestKind::Mutation
        );
    }

    for query in [
        "query HarborViewer { viewer { login } }",
        "{ viewer { login } }",
        "# mutation in a comment\nquery HarborViewer { viewer { login } }",
        "query mutationCount { viewer { login } }",
        "mutationCount { viewer { login } }",
        "#mutation",
        "",
    ] {
        assert!(!is_graphql_mutation(query), "{query}");
        assert_eq!(GitHubRequest::graphql(query).kind, GitHubRequestKind::Read);
    }
}

#[test]
fn names_graphql_operations_for_attribution() {
    assert_eq!(
        graphql_operation_name("\nquery HarborRepositoryPullRequests($first: Int!) { search }"),
        "HarborRepositoryPullRequests"
    );
    assert_eq!(
        graphql_operation_name("mutation HarborAddReaction($input: AddReactionInput!) { x }"),
        "HarborAddReaction"
    );
    assert_eq!(
        graphql_operation_name("{ viewer { login } }"),
        "GraphQL query"
    );
}

#[test]
fn records_latest_successful_rate_limit() {
    let coordinator = RequestCoordinator::default();
    coordinator.record_rate_limit_and_attribution(
        GitHubApiFamily::GraphQl,
        "HarborRepositoryPullRequests".to_string(),
        &GitHubRateLimitStatus {
            retry_after_seconds: None,
            reset_epoch_seconds: Some(1_770_000_000),
            resource: Some("graphql".to_string()),
            remaining: Some(42),
            limit: Some(5000),
            used: Some(12),
        },
        Duration::from_millis(25),
        Some(7),
    );

    let rate_limit = coordinator.latest_rate_limit().unwrap();

    assert_eq!(rate_limit.resource.as_deref(), Some("graphql"));
    assert_eq!(rate_limit.remaining, Some(42));
    assert_eq!(rate_limit.limit, Some(5000));
    assert_eq!(rate_limit.reset_epoch_seconds, Some(1_770_000_000));
    assert_eq!(rate_limit.used, Some(12));
}

#[test]
fn mutation_interval_remaining_expires_without_overflow() {
    let state = RequestCoordinatorState::with_last_mutation_completed_at(
        Instant::now() - MUTATION_REQUEST_INTERVAL * 2,
    );

    assert_eq!(mutation_interval_remaining(&state), None);
}

#[test]
fn maps_secondary_rate_limit_failures() {
    let error = map_failed_status(
        b"HTTP/2 403\r\nretry-after: 60\r\n\r\n",
        b"You have exceeded a secondary rate limit",
    );

    match error {
        GitHubError::SecondaryRateLimited(limit) => {
            assert_eq!(limit.status.retry_after_seconds, Some(60));
        }
        other => panic!("expected secondary rate limit error, got {other:?}"),
    }
}

#[test]
fn gh_auth_status_distinguishes_connection_failures_from_missing_auth() {
    let timeout = b"github.com\n  X Timeout trying to log in to github.com account octocat (keyring)\n  - Active account: true";
    let dns_failure =
        b"Get \"https://api.github.com/\": dial tcp: lookup api.github.com: no such host";
    for diagnostic in [timeout.as_slice(), dns_failure.as_slice()] {
        assert!(matches!(
            map_gh_auth_status_failure(b"", diagnostic),
            GitHubError::ConnectionUnavailable
        ));
    }

    assert!(matches!(
        map_gh_auth_status_failure(b"", b"You are not logged in. To log in, run: gh auth login"),
        GitHubError::UnauthenticatedCli
    ));
}

#[test]
fn recognizes_a_failed_http_connection() {
    assert!(is_connection_failure(
        "Service Error: client error (Connect)"
    ));
    assert!(!is_connection_failure("Service Error: operation timed out"));
}

#[test]
fn maps_a_gh_401_to_unauthenticated_cli() {
    for (stdout, stderr) in [
        (
            b"HTTP/2 401\r\n\r\n{\"message\":\"Bad credentials\"}".as_slice(),
            b"gh: Bad credentials (HTTP 401)".as_slice(),
        ),
        (b"".as_slice(), b"gh: Bad credentials (HTTP 401)".as_slice()),
    ] {
        assert!(matches!(
            map_failed_status(stdout, stderr),
            GitHubError::UnauthenticatedCli
        ));
    }
}

#[test]
fn maps_gh_failures_to_http_status() {
    let from_headers = map_failed_status(b"HTTP/2 410\r\n\r\n", b"gh: Gone");
    assert!(matches!(
        from_headers,
        GitHubError::Http { status: 410, .. }
    ));

    let from_message = map_failed_status(b"", b"gh: Not Found (HTTP 404)");
    assert!(matches!(
        from_message,
        GitHubError::Http { status: 404, .. }
    ));
    assert_eq!(from_message.to_string(), "gh: Not Found (HTTP 404)");

    let validation = map_failed_status(
        b"HTTP/2 422\r\n\r\n{\"message\":\"Unprocessable Entity\",\"errors\":[\"Can not approve your own pull request\"]}",
        b"gh: Unprocessable Entity (HTTP 422)",
    );
    assert!(matches!(validation, GitHubError::Http { status: 422, .. }));
    assert_eq!(
        validation.to_string(),
        "Can not approve your own pull request"
    );

    let http = map_http_failure(
        http::StatusCode::UNPROCESSABLE_ENTITY,
        &http::HeaderMap::new(),
        br#"{"message":"Validation Failed","errors":[{"resource":"Label","code":"custom","message":"Label does not exist"}]}"#,
    );
    assert_eq!(http.to_string(), "Label does not exist (HTTP 422)");

    let without_status = map_failed_status(b"", b"connection reset");
    assert!(matches!(without_status, GitHubError::Transport(_)));
}
