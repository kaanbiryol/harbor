use std::io::{Cursor, Write};

use serde_json::json;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::errors::{map_gh_auth_status_failure, map_http_failure};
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
        "errors": [
            {
                "type": "RATE_LIMITED",
                "message": "API rate limit exceeded"
            }
        ]
    });

    let error = graphql_rate_limit_error(&value, &metadata).unwrap();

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

#[test]
fn extracts_workflow_log_archive_in_name_order() {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .start_file("2_test.txt", SimpleFileOptions::default())
        .unwrap();
    archive.write_all(b"test\n").unwrap();
    archive
        .start_file("1_build.txt", SimpleFileOptions::default())
        .unwrap();
    archive.write_all(b"build").unwrap();
    let bytes = archive.finish().unwrap().into_inner();

    let text = workflow_log_text_from_zip(&bytes).unwrap();

    assert_eq!(text, "build\tOutput\tbuild\ntest\tOutput\ttest\n");
}

#[test]
fn preserves_step_context_and_numeric_order_without_duplicate_job_logs() {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("0_test.txt", "duplicate"),
        ("test/10_Cleanup.txt", "cleanup"),
        ("test/2_Build.txt", "build"),
        ("1_other.txt", "other"),
    ] {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(text.as_bytes()).unwrap();
    }
    let bytes = archive.finish().unwrap().into_inner();
    assert_eq!(
        workflow_log_text_from_zip(&bytes).unwrap(),
        "other\tOutput\tother\ntest\tBuild\tbuild\ntest\tCleanup\tcleanup\n"
    );
}

#[test]
fn system_logs_do_not_replace_the_main_job_output() {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("2_profile _ branch.txt", "\u{feff}build\ntests"),
        ("profile _ branch/system.txt", "runner ready"),
    ] {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(text.as_bytes()).unwrap();
    }
    let bytes = archive.finish().unwrap().into_inner();
    let text = workflow_log_text_from_zip(&bytes).unwrap();
    assert!(text.contains("profile _ branch\tOutput\tbuild\n"));
    assert!(text.contains("profile _ branch\tOutput\ttests\n"));
    assert!(!text.contains("runner ready"));
    assert_eq!(text.lines().count(), 2);
}
