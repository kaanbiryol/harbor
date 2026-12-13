use std::{
    process::Output,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use http::StatusCode;
use serde_json::Value;

use crate::{
    ConditionalFetch, GitHubApiFamily, GitHubError, Result,
    transport::{
        errors::{graphql_error, map_failed_status},
        gh_command::run_gh_command,
        response::{graphql_response_cost, parse_json_output, parse_response_metadata},
    },
};

use super::{
    GitHubRequest, GitHubRequestKind, REQUEST_TIMEOUT, RequestCoordinator, TEXT_REQUEST_TIMEOUT,
    log_request_failure, request_span,
};

impl RequestCoordinator {
    pub(in crate::transport) async fn run_json(
        self: &Arc<Self>,
        request: GitHubRequest,
        read_key: Option<String>,
        args: Vec<String>,
        input: Option<String>,
    ) -> Result<Value> {
        self.unblock(move |coordinator, cancelled| {
            coordinator.run_deduped_json(request.kind, read_key, || {
                coordinator.run_json_without_dedupe(request, args, input, cancelled)
            })
        })
        .await
    }

    pub(in crate::transport) async fn run_conditional_json(
        self: &Arc<Self>,
        request: GitHubRequest,
        args: Vec<String>,
        input: Option<String>,
    ) -> Result<ConditionalFetch<Value>> {
        self.unblock(move |coordinator, cancelled| {
            let _request_guard = coordinator.acquire(request.kind, cancelled)?;
            let started_at = Instant::now();
            let output = run_gh_command(args, input, REQUEST_TIMEOUT)?;
            let parsed = parse_json_output(&output.stdout)?;

            coordinator.record_rate_limit_and_attribution(
                request.family,
                request.operation_name,
                &parsed.metadata.rate_limit,
                started_at.elapsed(),
                None,
            );

            if parsed.metadata.status_code == Some(304) {
                return Ok(ConditionalFetch::NotModified {
                    validator: parsed.metadata.validator,
                });
            }

            if !output.status.success() {
                return Err(map_failed_status(&output.stdout, &output.stderr));
            }

            Ok(ConditionalFetch::Modified {
                value: parsed.value,
                validator: parsed.metadata.validator,
            })
        })
        .await
    }

    pub(in crate::transport) async fn run_text(
        self: &Arc<Self>,
        args: Vec<String>,
    ) -> Result<String> {
        self.unblock(move |coordinator, cancelled| {
            let _request_guard = coordinator.acquire(GitHubRequestKind::Read, cancelled)?;
            let output = run_gh_command(args, None, TEXT_REQUEST_TIMEOUT)?;

            if !output.status.success() {
                return Err(map_failed_status(&output.stdout, &output.stderr));
            }

            String::from_utf8(output.stdout)
                .map_err(|error| GitHubError::Mapping(error.to_string()))
        })
        .await
    }

    fn run_json_without_dedupe(
        &self,
        request: GitHubRequest,
        args: Vec<String>,
        input: Option<String>,
        cancelled: &AtomicBool,
    ) -> Result<Value> {
        let _span = request_span(&request).entered();
        let _request_guard = self.acquire(request.kind, cancelled)?;
        let started_at = Instant::now();
        let output =
            run_gh_command(args, input, REQUEST_TIMEOUT).inspect_err(log_request_failure)?;
        tracing::debug!(
            exit_code = output.status.code(),
            elapsed_ms = started_at.elapsed().as_millis(),
            "github request finished"
        );

        self.json_from_gh_output(request, &output, started_at.elapsed())
    }

    fn json_from_gh_output(
        &self,
        request: GitHubRequest,
        output: &Output,
        elapsed: Duration,
    ) -> Result<Value> {
        let graphql_kind = request.graphql_kind();
        if !output.status.success() {
            let metadata = parse_response_metadata(&output.stdout);
            // `gh api graphql` also exits non-zero for a 200 whose `errors` sit next to data,
            // which `graphql_error` judges the same way as on the token path.
            if graphql_kind.is_none() || metadata.status_code != Some(StatusCode::OK.as_u16()) {
                self.record_rate_limit_and_attribution(
                    request.family,
                    request.operation_name,
                    &metadata.rate_limit,
                    elapsed,
                    None,
                );
                return Err(map_failed_status(&output.stdout, &output.stderr));
            }
        }

        let parsed = parse_json_output(&output.stdout)?;
        let graphql_cost = (request.family == GitHubApiFamily::GraphQl)
            .then(|| graphql_response_cost(&parsed.value));
        self.record_rate_limit_and_attribution(
            request.family,
            request.operation_name,
            &parsed.metadata.rate_limit,
            elapsed,
            graphql_cost.flatten(),
        );
        if let Some(kind) = graphql_kind
            && let Some(error) = graphql_error(&parsed.value, kind, &parsed.metadata.rate_limit)
        {
            return Err(error);
        }

        Ok(parsed.value)
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use serde_json::json;

    use super::*;

    #[test]
    fn gh_graphql_errors_next_to_data_keep_query_data_and_fail_mutations() {
        let coordinator = RequestCoordinator::default();
        let response = concat!(
            "HTTP/2.0 200 OK\r\n",
            "X-Ratelimit-Remaining: 4999\r\n",
            "\r\n",
            r#"{"data":{"nodes":[null],"rateLimit":{"cost":1}},"errors":[{"type":"NOT_FOUND","path":["nodes",0],"message":"Could not resolve to a node"}]}"#,
        );
        // `gh api graphql` exits 1 whenever the response carries `errors`.
        let gh_output = || {
            Command::new("sh")
                .args(["-c", r#"printf '%s' "$0"; exit 1"#])
                .arg(response)
                .output()
                .unwrap()
        };

        let query = coordinator.json_from_gh_output(
            GitHubRequest::graphql("query HarborNodes($ids: [ID!]!) { nodes(ids: $ids) { id } }"),
            &gh_output(),
            Duration::ZERO,
        );
        let mutation = coordinator.json_from_gh_output(
            GitHubRequest::graphql(
                "mutation HarborAddReaction($input: AddReactionInput!) { addReaction(input: $input) { reaction { id } } }",
            ),
            &gh_output(),
            Duration::ZERO,
        );

        assert_eq!(query.unwrap()["data"]["nodes"], json!([null]));
        match mutation {
            Err(GitHubError::Http { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "Could not resolve to a node");
            }
            other => panic!("expected the mutation to fail, got {other:?}"),
        }
        assert_eq!(
            coordinator.latest_rate_limit().unwrap().remaining,
            Some(4999)
        );
    }
}
