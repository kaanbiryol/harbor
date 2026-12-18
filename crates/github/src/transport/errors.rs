use std::io::ErrorKind;

use http::{HeaderMap, StatusCode};
use serde_json::Value;

use crate::{GitHubError, GitHubRateLimit, GitHubRateLimitStatus};

use super::coordinator::GitHubRequestKind;
use super::response::{json_body, parse_response_metadata, response_metadata_from_headers};

/// Turns the `errors` of a GraphQL response, which GitHub sends with HTTP 200, into a failure.
/// A mutation fails on any error. A query keeps its data when every error sits inside a root
/// field that loaded, because GitHub reports the nodes it could not load next to the rest of
/// the result. An error on a root field such as `repository` leaves nothing to show, and
/// `data` is never null once a query selects `rateLimit`.
pub(super) fn graphql_error(
    value: &Value,
    kind: GitHubRequestKind,
    rate_limit: &GitHubRateLimitStatus,
) -> Option<GitHubError> {
    let errors = value
        .get("errors")?
        .as_array()
        .filter(|errors| !errors.is_empty())?;

    for error in errors {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("GitHub GraphQL request was rate limited");
        let error_type = error
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let lower_message = message.to_ascii_lowercase();

        if error_type.eq_ignore_ascii_case("RATE_LIMITED") || lower_message.contains("rate limit") {
            return Some(rate_limit_error(message.to_string(), rate_limit.clone()));
        }
    }

    let message =
        error_details(errors.iter()).unwrap_or_else(|| "GitHub GraphQL request failed".to_string());
    if kind == GitHubRequestKind::Read
        && let Some(data) = value.get("data").filter(|data| !data.is_null())
        && errors.iter().all(|error| root_field_loaded(error, data))
    {
        tracing::warn!(error = %message, "github graphql query returned partial data");
        return None;
    }

    Some(GitHubError::Http {
        status: StatusCode::OK.as_u16(),
        message,
    })
}

fn root_field_loaded(error: &Value, data: &Value) -> bool {
    error
        .pointer("/path/0")
        .and_then(Value::as_str)
        .and_then(|root| data.get(root))
        .is_some_and(|field| !field.is_null())
}

fn rate_limit_error(message: String, metadata: GitHubRateLimitStatus) -> GitHubError {
    let lower_message = message.to_ascii_lowercase();
    let limit = GitHubRateLimit {
        message,
        status: metadata,
    };

    if lower_message.contains("secondary") || lower_message.contains("abuse") {
        GitHubError::SecondaryRateLimited(Box::new(limit))
    } else {
        GitHubError::RateLimited(Box::new(limit))
    }
}

pub(super) fn map_spawn_error(error: std::io::Error) -> GitHubError {
    if error.kind() == ErrorKind::NotFound {
        GitHubError::MissingCli
    } else {
        GitHubError::Transport(error.to_string())
    }
}

pub(super) fn map_octocrab_error(error: octocrab::Error) -> GitHubError {
    match &error {
        octocrab::Error::GitHub { source, .. }
            if source.status_code == StatusCode::UNAUTHORIZED =>
        {
            GitHubError::Unauthenticated
        }
        octocrab::Error::GitHub { source, .. } => {
            let metadata = GitHubRateLimitStatus::default();
            let message =
                error_details(source.errors.iter().flatten()).unwrap_or(source.message.clone());
            if message.to_ascii_lowercase().contains("rate limit") {
                rate_limit_error(message, metadata)
            } else {
                let status = source.status_code.as_u16();
                GitHubError::Http {
                    status,
                    message: format!("{message} (HTTP {status})"),
                }
            }
        }
        _ => {
            let message = error.to_string();
            if is_connection_failure(&message) {
                GitHubError::ConnectionUnavailable
            } else {
                GitHubError::Transport(message)
            }
        }
    }
}

/// hyper reports a failed DNS lookup, TCP connect or TLS handshake as `client error (Connect)`,
/// which octocrab wraps without a typed variant.
pub(super) fn is_connection_failure(message: &str) -> bool {
    message.contains("client error (Connect)")
}

pub(super) fn map_http_failure(
    status: StatusCode,
    headers: &HeaderMap,
    body: &[u8],
) -> GitHubError {
    let rate_limit = response_metadata_from_headers(status, headers).rate_limit;
    let message = failure_message_from_body(body);

    if status == StatusCode::UNAUTHORIZED
        || status == StatusCode::FORBIDDEN
            && message.to_ascii_lowercase().contains("bad credentials")
    {
        GitHubError::Unauthenticated
    } else if let Some(error) = rate_limit_failure(&message, rate_limit) {
        error
    } else if message.is_empty() {
        GitHubError::Http {
            status: status.as_u16(),
            message: format!("github request failed with HTTP {status}"),
        }
    } else {
        GitHubError::Http {
            status: status.as_u16(),
            message: format!("{message} (HTTP {})", status.as_u16()),
        }
    }
}

/// A failed response is a rate limit when it says so or when it spent the last request of
/// the window.
fn rate_limit_failure(message: &str, rate_limit: GitHubRateLimitStatus) -> Option<GitHubError> {
    let lower_message = message.to_ascii_lowercase();
    let exhausted = rate_limit.remaining == Some(0);
    if !exhausted
        && !lower_message.contains("rate limit")
        && !lower_message.contains("too many requests")
    {
        return None;
    }

    let message = if message.is_empty() {
        "GitHub rate limit exceeded"
    } else {
        message
    };
    Some(rate_limit_error(message.to_string(), rate_limit))
}

fn failure_message_from_body(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body.trim_ascii())
        .ok()
        .and_then(|value| github_error_message(&value))
        .unwrap_or_default()
}

/// GitHub puts the specific reason, like "Can not approve your own pull request", in
/// `errors` and only a generic one, like "Unprocessable Entity", in `message`.
fn github_error_message(value: &Value) -> Option<String> {
    let errors = value.get("errors").and_then(Value::as_array);
    error_details(errors.into_iter().flatten()).or_else(|| {
        value
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

fn error_details<'a>(errors: impl Iterator<Item = &'a Value>) -> Option<String> {
    let details = errors
        .filter_map(|error| {
            error
                .as_str()
                .or_else(|| error.get("message").and_then(Value::as_str))
        })
        .filter(|detail| !detail.trim().is_empty())
        .collect::<Vec<_>>();
    (!details.is_empty()).then(|| details.join("; "))
}

pub(super) fn map_gh_auth_status_failure(stdout: &[u8], stderr: &[u8]) -> GitHubError {
    let message = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    if [
        "timeout trying to log in",
        "context deadline exceeded",
        "i/o timeout",
        "tls handshake timeout",
        "error connecting to",
        "no such host",
        "network is unreachable",
        "connection refused",
        "connection reset",
    ]
    .iter()
    .any(|pattern| message.contains(pattern))
    {
        GitHubError::ConnectionUnavailable
    } else {
        map_failed_status(stdout, stderr)
    }
}

pub(super) fn map_failed_status(stdout: &[u8], stderr: &[u8]) -> GitHubError {
    let metadata = parse_response_metadata(stdout);
    let message = failure_message(stdout, stderr);
    let lower_message = message.to_lowercase();
    let status = metadata
        .status_code
        .or_else(|| http_status_in_message(&message));

    // A 401 means gh's own token was revoked or expired.
    if lower_message.contains("not logged")
        || lower_message.contains("authentication")
        || lower_message.contains("gh auth login")
        || status == Some(StatusCode::UNAUTHORIZED.as_u16())
    {
        GitHubError::UnauthenticatedCli
    } else if let Some(error) = rate_limit_failure(&message, metadata.rate_limit) {
        error
    } else if message.is_empty() {
        GitHubError::Transport("gh command exited with a non-zero status".to_string())
    } else if let Some(status) = status {
        GitHubError::Http { status, message }
    } else {
        GitHubError::Transport(message)
    }
}

/// `gh` reports failed requests made without `--include` only as a `(HTTP 404)` suffix
/// on its error message.
fn http_status_in_message(message: &str) -> Option<u16> {
    let start = message.rfind("(HTTP ")? + "(HTTP ".len();
    let rest = message.get(start..)?;
    rest.get(..rest.find(')')?)?.parse().ok()
}

/// Prefers GitHub's response body over `gh`'s stderr, which only repeats the generic
/// status text, such as "gh: Unprocessable Entity (HTTP 422)".
fn failure_message(stdout: &[u8], stderr: &[u8]) -> String {
    json_body(stdout)
        .and_then(|body| serde_json::from_slice::<Value>(body.trim_ascii()).ok())
        .and_then(|value| github_error_message(&value))
        .unwrap_or_else(|| String::from_utf8_lossy(stderr).trim().to_string())
}
