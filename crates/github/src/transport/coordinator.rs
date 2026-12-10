use std::{
    collections::HashMap,
    io::Write,
    process::{Output, Stdio},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use http::StatusCode;
use serde_json::Value;

use crate::{ConditionalFetch, GitHubApiFamily, GitHubError, GitHubRateLimitStatus, Result};

use super::errors::{graphql_error, map_failed_status, map_spawn_error};
use super::gh_command::gh_command;
use super::octocrab::{OctocrabRequestFuture, OctocrabResponse};
use super::response::{
    graphql_response_cost, json_value_from_body, parse_json_output, parse_response_metadata,
    response_metadata_from_headers,
};
use super::{graphql_operation_name, is_graphql_mutation, rest_operation_name};

mod dedupe;
mod rate_limit;

use dedupe::InFlightJsonRequest;

const MAX_CONCURRENT_GITHUB_REQUESTS: usize = 4;
pub(super) const MUTATION_REQUEST_INTERVAL: Duration = Duration::from_secs(1);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Text responses are workflow log archives, which can be far larger than an API response.
const TEXT_REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum GitHubRequestKind {
    Read,
    Mutation,
}

#[derive(Default)]
pub(super) struct RequestCoordinator {
    state: Mutex<RequestCoordinatorState>,
    state_changed: Condvar,
}

#[derive(Default)]
pub(super) struct RequestCoordinatorState {
    active_requests: usize,
    mutation_active: bool,
    last_mutation_completed_at: Option<Instant>,
    in_flight_json_reads: HashMap<String, Arc<InFlightJsonRequest>>,
    latest_rate_limit: Option<GitHubRateLimitStatus>,
    latest_rate_limits: HashMap<String, GitHubRateLimitStatus>,
}

#[cfg(test)]
impl RequestCoordinatorState {
    pub(super) fn with_last_mutation_completed_at(last_mutation_completed_at: Instant) -> Self {
        Self {
            last_mutation_completed_at: Some(last_mutation_completed_at),
            ..Default::default()
        }
    }
}

pub(super) struct GitHubRequest {
    pub(super) kind: GitHubRequestKind,
    family: GitHubApiFamily,
    operation_name: String,
}

impl GitHubRequest {
    pub(super) fn rest(kind: GitHubRequestKind, method: &str, path: &str) -> Self {
        Self {
            kind,
            family: GitHubApiFamily::Rest,
            operation_name: rest_operation_name(method, path),
        }
    }

    pub(super) fn graphql(query: &str) -> Self {
        let kind = if is_graphql_mutation(query) {
            GitHubRequestKind::Mutation
        } else {
            GitHubRequestKind::Read
        };
        Self {
            kind,
            family: GitHubApiFamily::GraphQl,
            operation_name: graphql_operation_name(query),
        }
    }

    /// The kind of a GraphQL request, whose rejections arrive in the body of a successful
    /// response.
    fn graphql_kind(&self) -> Option<GitHubRequestKind> {
        (self.family == GitHubApiFamily::GraphQl).then_some(self.kind)
    }
}

impl RequestCoordinator {
    pub(super) async fn run_json(
        self: &Arc<Self>,
        request: GitHubRequest,
        read_key: Option<String>,
        args: Vec<String>,
        input: Option<String>,
    ) -> Result<Value> {
        let coordinator = self.clone();

        smol::unblock(move || {
            coordinator.run_deduped_json(request.kind, read_key, || {
                coordinator.run_json_without_dedupe(request, args, input)
            })
        })
        .await
    }

    pub(super) async fn run_conditional_json(
        self: &Arc<Self>,
        request: GitHubRequest,
        args: Vec<String>,
        input: Option<String>,
    ) -> Result<ConditionalFetch<Value>> {
        let coordinator = self.clone();

        smol::unblock(move || {
            let _request_guard = coordinator.acquire(request.kind);
            let started_at = Instant::now();
            let output = run_gh_command(args, input)?;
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

    pub(super) async fn run_text(self: &Arc<Self>, args: Vec<String>) -> Result<String> {
        let coordinator = self.clone();

        smol::unblock(move || {
            let _request_guard = coordinator.acquire(GitHubRequestKind::Read);
            let output = gh_command().args(args).output().map_err(map_spawn_error)?;

            if !output.status.success() {
                return Err(map_failed_status(&output.stdout, &output.stderr));
            }

            String::from_utf8(output.stdout)
                .map_err(|error| GitHubError::Mapping(error.to_string()))
        })
        .await
    }

    pub(super) async fn run_octocrab_json<F>(
        self: &Arc<Self>,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        read_key: Option<String>,
        send: F,
    ) -> Result<Value>
    where
        F: FnOnce() -> OctocrabRequestFuture + Send + 'static,
    {
        let coordinator = self.clone();

        smol::unblock(move || {
            coordinator.run_deduped_json(request.kind, read_key, || {
                coordinator.run_octocrab_json_without_dedupe(runtime, request, send)
            })
        })
        .await
    }

    pub(super) async fn run_octocrab_conditional_json<F>(
        self: &Arc<Self>,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        send: F,
    ) -> Result<ConditionalFetch<Value>>
    where
        F: FnOnce() -> OctocrabRequestFuture + Send + 'static,
    {
        let coordinator = self.clone();

        smol::unblock(move || {
            let response =
                coordinator.run_octocrab_response(runtime, request, REQUEST_TIMEOUT, send)?;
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

    pub(super) async fn run_octocrab_text<F, M>(
        self: &Arc<Self>,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        send: F,
        map_body: M,
    ) -> Result<String>
    where
        F: FnOnce() -> OctocrabRequestFuture + Send + 'static,
        M: FnOnce(&[u8]) -> Result<String> + Send + 'static,
    {
        let coordinator = self.clone();

        smol::unblock(move || {
            let response = coordinator
                .run_octocrab_response(runtime, request, TEXT_REQUEST_TIMEOUT, send)?
                .into_success()?;

            map_body(&response.body)
        })
        .await
    }

    fn run_octocrab_json_without_dedupe<F>(
        &self,
        runtime: Arc<tokio::runtime::Runtime>,
        request: GitHubRequest,
        send: F,
    ) -> Result<Value>
    where
        F: FnOnce() -> OctocrabRequestFuture + Send + 'static,
    {
        let graphql_kind = request.graphql_kind();
        let response = self
            .run_octocrab_response(runtime, request, REQUEST_TIMEOUT, send)?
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
        send: F,
    ) -> Result<OctocrabResponse>
    where
        F: FnOnce() -> OctocrabRequestFuture + Send + 'static,
    {
        let _request_guard = self.acquire(request.kind);
        let started_at = Instant::now();
        // octocrab sets no deadline, and its read timeout keeps counting while a pooled
        // connection sits idle, so it would also fail requests that are not stalled.
        let response = runtime
            .block_on(async { tokio::time::timeout(timeout, send()).await })
            .map_err(|_| {
                GitHubError::Transport(format!(
                    "request timed out after {} seconds",
                    timeout.as_secs()
                ))
            })??;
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

    fn run_json_without_dedupe(
        &self,
        request: GitHubRequest,
        args: Vec<String>,
        input: Option<String>,
    ) -> Result<Value> {
        let graphql_kind = request.graphql_kind();
        let _request_guard = self.acquire(request.kind);
        let started_at = Instant::now();
        let output = run_gh_command(args, input)?;

        if !output.status.success() {
            let metadata = parse_response_metadata(&output.stdout);
            self.record_rate_limit_and_attribution(
                request.family,
                request.operation_name,
                &metadata.rate_limit,
                started_at.elapsed(),
                None,
            );
            return Err(map_failed_status(&output.stdout, &output.stderr));
        }

        let parsed = parse_json_output(&output.stdout)?;
        let graphql_cost = (request.family == GitHubApiFamily::GraphQl)
            .then(|| graphql_response_cost(&parsed.value));
        self.record_rate_limit_and_attribution(
            request.family,
            request.operation_name,
            &parsed.metadata.rate_limit,
            started_at.elapsed(),
            graphql_cost.flatten(),
        );
        if let Some(kind) = graphql_kind
            && let Some(error) = graphql_error(&parsed.value, kind, &parsed.metadata.rate_limit)
        {
            return Err(error);
        }

        Ok(parsed.value)
    }

    fn acquire(&self, kind: GitHubRequestKind) -> RequestGuard<'_> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        loop {
            state = match admission(&state, kind) {
                Admission::Granted => {
                    state.active_requests += 1;
                    if kind == GitHubRequestKind::Mutation {
                        state.mutation_active = true;
                    }

                    return RequestGuard {
                        coordinator: self,
                        kind,
                    };
                }
                Admission::WaitForMutationInterval(remaining) => {
                    self.state_changed
                        .wait_timeout(state, remaining)
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .0
                }
                Admission::WaitForRelease => self
                    .state_changed
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner()),
            };
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Admission {
    Granted,
    /// Another request has to finish first.
    WaitForRelease,
    /// Nothing is in the way except the pause GitHub asks for between mutations.
    WaitForMutationInterval(Duration),
}

fn admission(state: &RequestCoordinatorState, kind: GitHubRequestKind) -> Admission {
    let has_capacity = state.active_requests < MAX_CONCURRENT_GITHUB_REQUESTS;
    let is_mutation = kind == GitHubRequestKind::Mutation;

    if !has_capacity || (is_mutation && state.mutation_active) {
        Admission::WaitForRelease
    } else if is_mutation && let Some(remaining) = mutation_interval_remaining(state) {
        Admission::WaitForMutationInterval(remaining)
    } else {
        Admission::Granted
    }
}

struct RequestGuard<'a> {
    coordinator: &'a RequestCoordinator,
    kind: GitHubRequestKind,
}

impl Drop for RequestGuard<'_> {
    fn drop(&mut self) {
        let mut state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        state.active_requests = state.active_requests.saturating_sub(1);
        if self.kind == GitHubRequestKind::Mutation {
            state.mutation_active = false;
            state.last_mutation_completed_at = Some(Instant::now());
        }

        self.coordinator.state_changed.notify_all();
    }
}

pub(super) fn mutation_interval_remaining(state: &RequestCoordinatorState) -> Option<Duration> {
    let elapsed = state.last_mutation_completed_at?.elapsed();

    MUTATION_REQUEST_INTERVAL.checked_sub(elapsed)
}

fn run_gh_command(args: Vec<String>, input: Option<String>) -> Result<Output> {
    let mut command = gh_command();
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if input.is_some() {
        command.stdin(Stdio::piped());
    }

    let mut child = command.spawn().map_err(map_spawn_error)?;

    if let Some(input) = input
        && let Some(mut stdin) = child.stdin.take()
    {
        stdin
            .write_all(input.as_bytes())
            .map_err(|error| GitHubError::Transport(error.to_string()))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|error| GitHubError::Transport(error.to_string()))?;

    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread};

    use super::*;

    fn recent_mutation() -> RequestCoordinatorState {
        RequestCoordinatorState::with_last_mutation_completed_at(Instant::now())
    }

    #[test]
    fn admits_requests_up_to_the_concurrency_limit() {
        let free = RequestCoordinatorState {
            active_requests: MAX_CONCURRENT_GITHUB_REQUESTS - 1,
            ..Default::default()
        };
        let full = RequestCoordinatorState {
            active_requests: MAX_CONCURRENT_GITHUB_REQUESTS,
            ..Default::default()
        };

        for kind in [GitHubRequestKind::Read, GitHubRequestKind::Mutation] {
            assert_eq!(admission(&free, kind), Admission::Granted);
            assert_eq!(admission(&full, kind), Admission::WaitForRelease);
        }
    }

    #[test]
    fn runs_one_mutation_at_a_time_without_holding_back_reads() {
        let state = RequestCoordinatorState {
            active_requests: 1,
            mutation_active: true,
            ..recent_mutation()
        };

        assert_eq!(
            admission(&state, GitHubRequestKind::Mutation),
            Admission::WaitForRelease
        );
        assert_eq!(
            admission(&state, GitHubRequestKind::Read),
            Admission::Granted
        );
    }

    #[test]
    fn paces_mutations_but_not_reads() {
        let paced = recent_mutation();
        let rested = RequestCoordinatorState::with_last_mutation_completed_at(
            Instant::now() - MUTATION_REQUEST_INTERVAL * 2,
        );

        match admission(&paced, GitHubRequestKind::Mutation) {
            Admission::WaitForMutationInterval(remaining) => {
                assert!(remaining <= MUTATION_REQUEST_INTERVAL);
            }
            other => panic!("expected the mutation to wait for the interval, got {other:?}"),
        }
        assert_eq!(
            admission(&paced, GitHubRequestKind::Read),
            Admission::Granted
        );
        assert_eq!(
            admission(&rested, GitHubRequestKind::Mutation),
            Admission::Granted
        );
    }

    #[test]
    fn finished_request_hands_its_slot_to_a_waiter() {
        let coordinator = Arc::new(RequestCoordinator::default());
        let mut guards = (0..MAX_CONCURRENT_GITHUB_REQUESTS)
            .map(|_| coordinator.acquire(GitHubRequestKind::Read))
            .collect::<Vec<_>>();
        let (acquired_sender, acquired_receiver) = mpsc::channel();
        let waiter = thread::spawn({
            let coordinator = coordinator.clone();
            move || {
                let _guard = coordinator.acquire(GitHubRequestKind::Read);
                acquired_sender.send(()).unwrap();
            }
        });

        assert!(
            acquired_receiver
                .recv_timeout(Duration::from_millis(50))
                .is_err()
        );
        guards.pop();

        acquired_receiver
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        waiter.join().unwrap();
        drop(guards);
        assert_eq!(coordinator.state.lock().unwrap().active_requests, 0);
    }

    #[test]
    fn stalled_octocrab_request_fails_at_its_deadline_and_frees_its_slot() {
        let coordinator = RequestCoordinator::default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();

        let result = coordinator.run_octocrab_response(
            Arc::new(runtime),
            GitHubRequest::rest(GitHubRequestKind::Mutation, "POST", "/stalled"),
            Duration::from_millis(20),
            || Box::pin(std::future::pending()),
        );

        match result {
            Err(GitHubError::Transport(message)) => assert!(message.contains("timed out")),
            Err(other) => panic!("expected a timeout, got {other:?}"),
            Ok(_) => panic!("expected a timeout, got a response"),
        }
        let state = coordinator.state.lock().unwrap();
        assert_eq!(state.active_requests, 0);
        assert!(!state.mutation_active);
    }

    #[test]
    fn finished_mutation_starts_the_pacing_interval() {
        let coordinator = RequestCoordinator::default();

        let guard = coordinator.acquire(GitHubRequestKind::Mutation);
        {
            let state = coordinator.state.lock().unwrap();
            assert!(state.mutation_active);
            assert_eq!(state.last_mutation_completed_at, None);
        }
        drop(guard);

        let state = coordinator.state.lock().unwrap();
        assert!(!state.mutation_active);
        assert!(mutation_interval_remaining(&state).is_some());
    }
}
