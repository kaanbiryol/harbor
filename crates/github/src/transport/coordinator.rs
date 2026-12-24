use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{GitHubApiFamily, GitHubError, GitHubRateLimitStatus, Result};

use super::{graphql_operation_name, is_graphql_mutation, rest_operation_name};

mod dedupe;
mod gh;
mod octocrab;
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
            // Reads sent before the change may answer with the old state, so later ones must not
            // join them.
            state.in_flight_json_reads.clear();
        }

        self.coordinator.state_changed.notify_all();
    }
}

pub(super) fn mutation_interval_remaining(state: &RequestCoordinatorState) -> Option<Duration> {
    let elapsed = state.last_mutation_completed_at?.elapsed();

    MUTATION_REQUEST_INTERVAL.checked_sub(elapsed)
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{atomic::AtomicUsize, mpsc},
        thread,
    };

    use futures::FutureExt;

    use super::*;

    pub(super) static NOT_CANCELLED: AtomicBool = AtomicBool::new(false);

    fn recent_mutation() -> RequestCoordinatorState {
        RequestCoordinatorState::with_last_mutation_completed_at(Instant::now())
    }

    pub(super) fn current_thread_runtime() -> Arc<tokio::runtime::Runtime> {
        Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap(),
        )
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
