use std::sync::{Arc, Condvar, Mutex};

use serde_json::Value;

use crate::{GitHubError, Result};

use super::{GitHubRequestKind, RequestCoordinator, is_cancelled_error};

#[derive(Default)]
pub(super) struct InFlightJsonRequest {
    result: Mutex<Option<Result<Value>>>,
    completed: Condvar,
}

enum JsonDedupeRole {
    Leader(Arc<InFlightJsonRequest>, String),
    Follower(Arc<InFlightJsonRequest>),
    Disabled,
}

/// Completes the in-flight request and releases its key even if the leader's request panics,
/// so followers never wait forever.
struct DedupeLeader<'a> {
    coordinator: &'a RequestCoordinator,
    in_flight: Arc<InFlightJsonRequest>,
    read_key: String,
    result: Option<Result<Value>>,
}

impl Drop for DedupeLeader<'_> {
    fn drop(&mut self) {
        let result = self.result.take().unwrap_or_else(|| {
            Err(GitHubError::Transport(
                "deduplicated github request did not complete".into(),
            ))
        });
        self.in_flight.complete(result);
        self.coordinator
            .remove_in_flight_json_read(&self.read_key, &self.in_flight);
    }
}

impl RequestCoordinator {
    pub(super) fn run_deduped_json(
        &self,
        kind: GitHubRequestKind,
        read_key: Option<String>,
        run: impl FnOnce() -> Result<Value>,
    ) -> Result<Value> {
        match self.json_dedupe_role(kind, read_key) {
            JsonDedupeRole::Follower(in_flight) => match in_flight.wait() {
                // The leader's caller went away before it got a slot, but this one still wants
                // the result.
                Err(error) if is_cancelled_error(&error) => run(),
                result => result,
            },
            JsonDedupeRole::Leader(in_flight, read_key) => {
                let mut leader = DedupeLeader {
                    coordinator: self,
                    in_flight,
                    read_key,
                    result: None,
                };
                let result = run();
                leader.result = Some(result.clone());
                result
            }
            JsonDedupeRole::Disabled => run(),
        }
    }

    fn json_dedupe_role(
        &self,
        kind: GitHubRequestKind,
        read_key: Option<String>,
    ) -> JsonDedupeRole {
        if kind != GitHubRequestKind::Read {
            return JsonDedupeRole::Disabled;
        }

        let Some(read_key) = read_key else {
            return JsonDedupeRole::Disabled;
        };

        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(in_flight) = state.in_flight_json_reads.get(&read_key) {
            return JsonDedupeRole::Follower(in_flight.clone());
        }

        let in_flight = Arc::new(InFlightJsonRequest::default());
        state
            .in_flight_json_reads
            .insert(read_key.clone(), in_flight.clone());

        JsonDedupeRole::Leader(in_flight, read_key)
    }

    fn remove_in_flight_json_read(&self, read_key: &str, in_flight: &Arc<InFlightJsonRequest>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if state
            .in_flight_json_reads
            .get(read_key)
            .is_some_and(|current| Arc::ptr_eq(current, in_flight))
        {
            state.in_flight_json_reads.remove(read_key);
        }
    }
}

impl InFlightJsonRequest {
    fn wait(&self) -> Result<Value> {
        let mut result = self
            .result
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        while result.is_none() {
            result = self
                .completed
                .wait(result)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }

        result.as_ref().cloned().unwrap_or_else(|| {
            Err(GitHubError::Transport(
                "in-flight request lost its result".into(),
            ))
        })
    }

    fn complete(&self, result: Result<Value>) {
        *self
            .result
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(result);
        self.completed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{atomic::AtomicBool, mpsc},
        thread,
        time::Duration,
    };

    use serde_json::json;

    use super::super::cancelled_error;
    use super::*;

    const READ_KEY: &str = "repos/octo/harbor/pulls";

    fn spawn_blocked_leader(
        coordinator: &Arc<RequestCoordinator>,
        run: impl FnOnce() -> Result<Value> + Send + 'static,
    ) -> (mpsc::Sender<()>, thread::JoinHandle<Result<Value>>) {
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel::<()>();
        let leader = thread::spawn({
            let coordinator = coordinator.clone();
            move || {
                coordinator.run_deduped_json(
                    GitHubRequestKind::Read,
                    Some(READ_KEY.to_string()),
                    move || {
                        started_sender.send(()).unwrap();
                        release_receiver.recv().unwrap();
                        run()
                    },
                )
            }
        });
        started_receiver.recv().unwrap();
        (release_sender, leader)
    }

    fn spawn_follower(coordinator: &RequestCoordinator) -> mpsc::Receiver<Result<Value>> {
        let JsonDedupeRole::Follower(in_flight) =
            coordinator.json_dedupe_role(GitHubRequestKind::Read, Some(READ_KEY.to_string()))
        else {
            panic!("expected a follower while the leader is in flight");
        };
        let (result_sender, result_receiver) = mpsc::channel();
        thread::spawn(move || result_sender.send(in_flight.wait()).unwrap());
        result_receiver
    }

    fn has_in_flight_reads(coordinator: &RequestCoordinator) -> bool {
        !coordinator
            .state
            .lock()
            .unwrap()
            .in_flight_json_reads
            .is_empty()
    }

    #[test]
    fn follower_shares_leader_result() {
        let coordinator = Arc::new(RequestCoordinator::default());
        let (release, leader) = spawn_blocked_leader(&coordinator, || Ok(json!({ "id": 1 })));
        let follower = spawn_follower(&coordinator);

        release.send(()).unwrap();

        assert_eq!(leader.join().unwrap().unwrap(), json!({ "id": 1 }));
        let follower_result = follower.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(follower_result.unwrap(), json!({ "id": 1 }));
        assert!(!has_in_flight_reads(&coordinator));
    }

    #[test]
    fn leader_panic_completes_followers_and_releases_key() {
        let coordinator = Arc::new(RequestCoordinator::default());
        let (release, leader) = spawn_blocked_leader(&coordinator, || panic!("request panicked"));
        let follower = spawn_follower(&coordinator);

        release.send(()).unwrap();

        assert!(leader.join().is_err());
        let follower_result = follower.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(follower_result, Err(GitHubError::Transport(_))));
        assert!(!has_in_flight_reads(&coordinator));
    }

    #[test]
    fn followers_of_a_cancelled_leader_run_their_own_request() {
        let coordinator = Arc::new(RequestCoordinator::default());
        let (release, leader) = spawn_blocked_leader(&coordinator, || Err(cancelled_error()));
        let follower = thread::spawn({
            let coordinator = coordinator.clone();
            move || {
                coordinator.run_deduped_json(
                    GitHubRequestKind::Read,
                    Some(READ_KEY.to_string()),
                    || Ok(json!({ "id": 2 })),
                )
            }
        });
        // Lets the follower find the leader in flight before the leader gives up.
        thread::sleep(Duration::from_millis(50));

        release.send(()).unwrap();

        assert!(is_cancelled_error(&leader.join().unwrap().unwrap_err()));
        assert_eq!(follower.join().unwrap().unwrap(), json!({ "id": 2 }));
        assert!(!has_in_flight_reads(&coordinator));
    }

    #[test]
    fn a_read_after_a_mutation_does_not_join_one_from_before_it() {
        let coordinator = Arc::new(RequestCoordinator::default());
        let (release, leader) = spawn_blocked_leader(&coordinator, || Ok(json!({ "id": 1 })));

        drop(
            coordinator
                .acquire(GitHubRequestKind::Mutation, &AtomicBool::new(false))
                .unwrap(),
        );
        let role =
            coordinator.json_dedupe_role(GitHubRequestKind::Read, Some(READ_KEY.to_string()));
        release.send(()).unwrap();

        assert!(matches!(role, JsonDedupeRole::Leader(..)));
        assert_eq!(leader.join().unwrap().unwrap(), json!({ "id": 1 }));
        assert!(
            has_in_flight_reads(&coordinator),
            "the older read must not release the newer one"
        );
    }

    #[test]
    fn mutations_and_unkeyed_reads_are_not_deduped() {
        let coordinator = RequestCoordinator::default();

        assert!(matches!(
            coordinator.json_dedupe_role(GitHubRequestKind::Mutation, Some(READ_KEY.to_string())),
            JsonDedupeRole::Disabled
        ));
        assert!(matches!(
            coordinator.json_dedupe_role(GitHubRequestKind::Read, None),
            JsonDedupeRole::Disabled
        ));
        assert!(!has_in_flight_reads(&coordinator));
    }
}
