use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use http::StatusCode;
use serde_json::Value;

use crate::{
    ConditionalFetch, GitHubApiFamily, GitHubError, Result,
    transport::{
        errors::graphql_error,
        octocrab::{OctocrabRequestFuture, OctocrabResponse},
        response::{graphql_response_cost, json_value_from_body, response_metadata_from_headers},
    },
};

use super::{
    GitHubRequest, GitHubRequestKind, READ_RETRY_DELAY, REQUEST_TIMEOUT, RequestCoordinator,
    TEXT_REQUEST_TIMEOUT, cancelled_error, log_request_failure, request_span,
};

impl RequestCoordinator {
    pub(in crate::transport) async fn run_octocrab_json<F>(
        self: &Arc<Self>,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        read_key: Option<String>,
        send: F,
    ) -> Result<Value>
    where
        F: Fn() -> OctocrabRequestFuture + Send + 'static,
    {
        self.unblock(move |coordinator, cancelled| {
            coordinator.run_deduped_json(request.kind, read_key, || {
                coordinator.run_octocrab_json_without_dedupe(runtime, request, cancelled, send)
            })
        })
        .await
    }

    pub(in crate::transport) async fn run_octocrab_conditional_json<F>(
        self: &Arc<Self>,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        send: F,
    ) -> Result<ConditionalFetch<Value>>
    where
        F: Fn() -> OctocrabRequestFuture + Send + 'static,
    {
        self.unblock(move |coordinator, cancelled| {
            let response = coordinator.run_octocrab_response(
                runtime,
                request,
                REQUEST_TIMEOUT,
                cancelled,
                send,
            )?;
            let metadata = response_metadata_from_headers(response.status, &response.headers);

            if response.status == StatusCode::NOT_MODIFIED {
                return Ok(ConditionalFetch::NotModified {
                    validator: metadata.validator,
                });
            }

            Ok(ConditionalFetch::Modified {
                value: json_value_from_body(&response.into_success()?.body)?,
                validator: metadata.validator,
            })
        })
        .await
    }

    pub(in crate::transport) async fn run_octocrab_text<F, M>(
        self: &Arc<Self>,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        send: F,
        map_body: M,
    ) -> Result<String>
    where
        F: Fn() -> OctocrabRequestFuture + Send + 'static,
        M: FnOnce(&[u8]) -> Result<String> + Send + 'static,
    {
        self.unblock(move |coordinator, cancelled| {
            let response = coordinator
                .run_octocrab_response(runtime, request, TEXT_REQUEST_TIMEOUT, cancelled, send)?
                .into_success()?;

            map_body(&response.body)
        })
        .await
    }

    fn run_octocrab_json_without_dedupe<F>(
        &self,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        cancelled: &AtomicBool,
        send: F,
    ) -> Result<Value>
    where
        F: Fn() -> OctocrabRequestFuture + Send + 'static,
    {
        let graphql_kind = request.graphql_kind();
        let response = self
            .run_octocrab_response(runtime, request, REQUEST_TIMEOUT, cancelled, send)?
            .into_success()?;
        let metadata = response_metadata_from_headers(response.status, &response.headers);

        let value = json_value_from_body(&response.body)?;
        if let Some(kind) = graphql_kind
            && let Some(error) = graphql_error(&value, kind, &metadata.rate_limit)
        {
            return Err(error);
        }

        Ok(value)
    }

    fn run_octocrab_response<F>(
        &self,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        timeout: Duration,
        cancelled: &AtomicBool,
        send: F,
    ) -> Result<OctocrabResponse>
    where
        F: Fn() -> OctocrabRequestFuture + Send + 'static,
    {
        let _span = request_span(&request).entered();
        let _request_guard = self.acquire(request.kind, cancelled)?;
        let started_at = Instant::now();
        // octocrab sets no deadline, and its read timeout keeps counting while a pooled
        // connection sits idle, so it would also fail requests that are not stalled.
        let send_before_deadline = || {
            runtime
                .block_on(async { tokio::time::timeout(timeout, send()).await })
                .map_err(|_| {
                    GitHubError::Transport(format!(
                        "request timed out after {} seconds",
                        timeout.as_secs()
                    ))
                })
        };
        let mut retried = false;
        let mut response = send_before_deadline().inspect_err(log_request_failure)?;
        // octocrab's own retries are off because they would resend mutations, so reads get
        // their one retry here.
        if request.kind == GitHubRequestKind::Read && is_transient_failure(&response) {
            thread::sleep(READ_RETRY_DELAY);
            // Nobody waits for a retry whose caller went away.
            if cancelled.load(Ordering::SeqCst) {
                return Err(cancelled_error());
            }
            retried = true;
            response = send_before_deadline().inspect_err(log_request_failure)?;
        }
        let response = response.inspect_err(log_request_failure)?;
        tracing::debug!(
            status = response.status.as_u16(),
            elapsed_ms = started_at.elapsed().as_millis(),
            retried,
            "github request finished"
        );
        let metadata = response_metadata_from_headers(response.status, &response.headers);
        let graphql_cost = (request.family == GitHubApiFamily::GraphQl)
            .then(|| {
                json_value_from_body(&response.body)
                    .ok()
                    .and_then(|value| graphql_response_cost(&value))
            })
            .flatten();

        self.record_rate_limit_and_attribution(
            request.family,
            request.operation_name,
            &metadata.rate_limit,
            started_at.elapsed(),
            graphql_cost,
        );

        Ok(response)
    }
}

/// A read that failed on the connection, or that a gateway in front of GitHub turned away, is
/// worth one more try. Rate limits and other answers from GitHub itself are not.
fn is_transient_failure(response: &Result<OctocrabResponse>) -> bool {
    match response {
        Ok(response) => matches!(
            response.status,
            StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
        ),
        Err(error) => matches!(
            error,
            GitHubError::Transport(_) | GitHubError::ConnectionUnavailable
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::super::{
        is_cancelled_error,
        tests::{NOT_CANCELLED, current_thread_runtime},
    };
    use super::*;

    #[test]
    fn stalled_octocrab_request_fails_at_its_deadline_and_frees_its_slot() {
        for kind in [GitHubRequestKind::Read, GitHubRequestKind::Mutation] {
            let coordinator = RequestCoordinator::default();
            let sends = Arc::new(AtomicUsize::new(0));

            let result = coordinator.run_octocrab_response(
                current_thread_runtime(),
                GitHubRequest::rest(kind, "POST", "/stalled"),
                Duration::from_millis(20),
                &NOT_CANCELLED,
                {
                    let sends = sends.clone();
                    move || {
                        sends.fetch_add(1, Ordering::SeqCst);
                        Box::pin(std::future::pending())
                    }
                },
            );

            match result {
                Err(GitHubError::Transport(message)) => assert!(message.contains("timed out")),
                Err(other) => panic!("expected a timeout, got {other:?}"),
                Ok(_) => panic!("expected a timeout, got a response"),
            }
            // A read that hit its deadline is not retried.
            assert_eq!(sends.load(Ordering::SeqCst), 1);
            let state = coordinator.state.lock().unwrap();
            assert_eq!(state.active_requests, 0);
            assert!(!state.mutation_active);
        }
    }

    #[test]
    fn read_dropped_during_a_failed_attempt_is_not_retried() {
        let coordinator = RequestCoordinator::default();
        let cancelled = Arc::new(AtomicBool::new(false));
        let sends = Arc::new(AtomicUsize::new(0));

        let result = coordinator.run_octocrab_response(
            current_thread_runtime(),
            GitHubRequest::rest(GitHubRequestKind::Read, "GET", "/flaky"),
            Duration::from_secs(5),
            &cancelled,
            {
                let cancelled = cancelled.clone();
                let sends = sends.clone();
                move || {
                    sends.fetch_add(1, Ordering::SeqCst);
                    // The caller goes away while the first attempt fails.
                    cancelled.store(true, Ordering::SeqCst);
                    Box::pin(std::future::ready(Err(GitHubError::Transport(
                        "connection reset".to_string(),
                    ))))
                }
            },
        );

        assert!(matches!(result, Err(error) if is_cancelled_error(&error)));
        assert_eq!(sends.load(Ordering::SeqCst), 1);
    }
}
