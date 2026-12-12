use std::{
    collections::HashMap,
    process::{Command, Output, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use http::StatusCode;
use serde_json::Value;
use smol::io::AsyncWriteExt;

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
pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Text responses are workflow log archives, which can be far larger than an API response.
const TEXT_REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
const READ_RETRY_DELAY: Duration = Duration::from_secs(1);
const REQUEST_CANCELLED: &str = "request cancelled";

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

/// Marks a request cancelled once the future awaiting it is dropped, such as when the user
/// moves on to another pull request, so it gives up its place in the queue instead of running
/// for nobody.
struct CancelOnDrop {
    coordinator: Arc<RequestCoordinator>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        // Holding the lock while notifying means a waiter either sees the flag before it waits
        // or is already waiting and gets woken.
        let _state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.coordinator.state_changed.notify_all();
    }
}

/// Groups a request's own events and octocrab's under its operation, for `HARBOR_LOG` traces.
fn request_span(request: &GitHubRequest) -> tracing::Span {
    tracing::debug_span!(
        "github_request",
        operation = %request.operation_name,
        kind = ?request.kind
    )
}

fn log_request_failure(error: &GitHubError) {
    tracing::debug!(%error, "github request failed");
}

fn cancelled_error() -> GitHubError {
    GitHubError::Transport(REQUEST_CANCELLED.to_string())
}

fn is_cancelled_error(error: &GitHubError) -> bool {
    matches!(error, GitHubError::Transport(message) if message == REQUEST_CANCELLED)
}

impl RequestCoordinator {
    /// Runs `run` on the blocking pool with a flag that is set when the returned future is
    /// dropped. A request admitted before that still runs to completion.
    async fn unblock<T>(
        self: &Arc<Self>,
        run: impl FnOnce(&RequestCoordinator, &AtomicBool) -> T + Send + 'static,
    ) -> T
    where
        T: Send + 'static,
    {
        let cancelled = Arc::new(AtomicBool::new(false));
        let _cancel_on_drop = CancelOnDrop {
            coordinator: self.clone(),
            cancelled: cancelled.clone(),
        };
        let coordinator = self.clone();

        smol::unblock(move || run(&coordinator, &cancelled)).await
    }

    pub(super) async fn run_json(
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

    pub(super) async fn run_conditional_json(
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

    pub(super) async fn run_text(self: &Arc<Self>, args: Vec<String>) -> Result<String> {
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

    pub(super) async fn run_octocrab_json<F>(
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

    pub(super) async fn run_octocrab_conditional_json<F>(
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

    pub(super) async fn run_octocrab_text<F, M>(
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

    fn acquire(&self, kind: GitHubRequestKind, cancelled: &AtomicBool) -> Result<RequestGuard<'_>> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        loop {
            if cancelled.load(Ordering::SeqCst) {
                return Err(cancelled_error());
            }

            state = match admission(&state, kind) {
                Admission::Granted => {
                    state.active_requests += 1;
                    if kind == GitHubRequestKind::Mutation {
                        state.mutation_active = true;
                    }

                    return Ok(RequestGuard {
                        coordinator: self,
                        kind,
                    });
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
    let is_mutation = kind == GitHubRequestKind::Mutation;
    // A mutation is something the user just did, so it never queues behind background reads.
    // Mutations already run one at a time, so at most one request goes over the cap.
    let has_capacity = is_mutation || state.active_requests < MAX_CONCURRENT_GITHUB_REQUESTS;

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

/// A read that failed on the connection, or that a gateway in front of GitHub turned away, is
/// worth one more try. Rate limits and other answers from GitHub itself are not.
fn is_transient_failure(response: &Result<OctocrabResponse>) -> bool {
    match response {
        Ok(response) => matches!(
            response.status,
            StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
        ),
        Err(error) => matches!(error, GitHubError::Transport(_)),
    }
}

pub(super) fn run_gh_command(
    args: Vec<String>,
    input: Option<String>,
    timeout: Duration,
) -> Result<Output> {
    let mut command = gh_command();
    command.args(args);
    run_command(command, input, timeout)
}

/// Runs `command` to completion, or kills it at `timeout` so a hung `gh` cannot hold its
/// request slot forever.
fn run_command(command: Command, input: Option<String>, timeout: Duration) -> Result<Output> {
    let mut command = smol::process::Command::from(command);
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Dropping the child, at the deadline or after a failed stdin write, kills and reaps it.
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(map_spawn_error)?;
    let stdin = child.stdin.take();

    let output = async move {
        if let (Some(input), Some(mut stdin)) = (input, stdin) {
            stdin
                .write_all(input.as_bytes())
                .await
                .map_err(|error| GitHubError::Transport(error.to_string()))?;
        }
        child
            .output()
            .await
            .map_err(|error| GitHubError::Transport(error.to_string()))
    };
    let deadline = async {
        smol::Timer::after(timeout).await;
        Err(GitHubError::Transport(format!(
            "gh command timed out after {} seconds",
            timeout.as_secs()
        )))
    };

    smol::block_on(smol::future::or(output, deadline))
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::Path,
        sync::{atomic::AtomicUsize, mpsc},
    };

    use futures::FutureExt;
    use serde_json::json;

    use super::*;

    static NOT_CANCELLED: AtomicBool = AtomicBool::new(false);

    fn recent_mutation() -> RequestCoordinatorState {
        RequestCoordinatorState::with_last_mutation_completed_at(Instant::now())
    }

    fn current_thread_runtime() -> Arc<tokio::runtime::Runtime> {
        Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap(),
        )
    }

    /// A shell that records its process id in `pid_file` before running `script`.
    fn fake_gh(pid_file: &Path, script: &str) -> Command {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(format!(r#"echo $$ > "$0"; {script}"#))
            .arg(pid_file);
        command
    }

    /// Waits until the process recorded in `pid_file` has been reaped. A zombie still answers
    /// `kill -0`, so this also fails for a child that was killed but never waited on.
    fn assert_process_reaped(pid_file: &Path) {
        let pid = fs::read_to_string(pid_file).unwrap();
        let pid = pid.trim();
        fs::remove_file(pid_file).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
        {
            assert!(Instant::now() < deadline, "process {pid} is still around");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn caps_reads_but_not_mutations_at_the_concurrency_limit() {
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
        }
        assert_eq!(
            admission(&full, GitHubRequestKind::Read),
            Admission::WaitForRelease
        );
        assert_eq!(
            admission(&full, GitHubRequestKind::Mutation),
            Admission::Granted
        );
    }

    #[test]
    fn dropped_request_gives_up_its_place_in_the_queue() {
        let coordinator = Arc::new(RequestCoordinator::default());
        let guards = (0..MAX_CONCURRENT_GITHUB_REQUESTS)
            .map(|_| {
                coordinator
                    .acquire(GitHubRequestKind::Read, &NOT_CANCELLED)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let sends = Arc::new(AtomicUsize::new(0));
        let mut request = Box::pin(coordinator.run_octocrab_json(
            current_thread_runtime(),
            GitHubRequest::rest(GitHubRequestKind::Read, "GET", "/queued"),
            None,
            {
                let sends = sends.clone();
                move || {
                    sends.fetch_add(1, Ordering::SeqCst);
                    Box::pin(std::future::pending())
                }
            },
        ));

        assert!((&mut request).now_or_never().is_none());
        // Lets the request reach the queue before its caller goes away.
        thread::sleep(Duration::from_millis(50));
        drop(request);
        drop(guards);
        thread::sleep(Duration::from_millis(100));

        assert_eq!(sends.load(Ordering::SeqCst), 0);
        assert_eq!(coordinator.state.lock().unwrap().active_requests, 0);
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
            .map(|_| {
                coordinator
                    .acquire(GitHubRequestKind::Read, &NOT_CANCELLED)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let (acquired_sender, acquired_receiver) = mpsc::channel();
        let waiter = thread::spawn({
            let coordinator = coordinator.clone();
            move || {
                let _guard = coordinator
                    .acquire(GitHubRequestKind::Read, &NOT_CANCELLED)
                    .unwrap();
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

    #[test]
    fn hung_gh_command_is_killed_at_its_deadline() {
        let pid_file = std::env::temp_dir().join(format!("harbor-hung-gh-{}", std::process::id()));
        let started_at = Instant::now();

        let result = run_command(
            fake_gh(&pid_file, "exec sleep 30"),
            None,
            Duration::from_millis(500),
        );

        match result {
            Err(GitHubError::Transport(message)) => assert!(message.contains("timed out")),
            other => panic!("expected a timeout, got {other:?}"),
        }
        assert!(started_at.elapsed() < Duration::from_secs(10));
        assert_process_reaped(&pid_file);
    }

    #[test]
    fn gh_command_that_stops_reading_its_input_is_reaped() {
        let pid_file =
            std::env::temp_dir().join(format!("harbor-closed-stdin-gh-{}", std::process::id()));

        let result = run_command(
            fake_gh(&pid_file, "exit 0"),
            Some("x".repeat(1 << 20)),
            Duration::from_secs(10),
        );

        assert!(matches!(result, Err(GitHubError::Transport(_))));
        assert_process_reaped(&pid_file);
    }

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
            run_command(
                {
                    let mut command = Command::new("sh");
                    command
                        .args(["-c", r#"printf '%s' "$0"; exit 1"#])
                        .arg(response);
                    command
                },
                None,
                Duration::from_secs(10),
            )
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

    #[test]
    fn finished_mutation_starts_the_pacing_interval() {
        let coordinator = RequestCoordinator::default();

        let guard = coordinator
            .acquire(GitHubRequestKind::Mutation, &NOT_CANCELLED)
            .unwrap();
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
