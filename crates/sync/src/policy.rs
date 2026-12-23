use std::time::Duration;

use chrono::{DateTime, Utc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityState {
    Focused,
    Background,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SyncTarget {
    ActiveInbox,
    ActiveInboxLight,
    SelectedPullRequestMetadata,
    SelectedPullRequestReviews,
    SelectedPullRequestChecks,
    SelectedPullRequestWorkflows,
    RepositoryActions,
    ForYou,
    InProgress,
    InvolvedPullRequests,
}

impl SyncTarget {
    /// Whether the target belongs to the selected pull request, so its sync history ends when
    /// the selection changes.
    pub fn is_selection_scoped(self) -> bool {
        match self {
            Self::SelectedPullRequestMetadata
            | Self::SelectedPullRequestReviews
            | Self::SelectedPullRequestChecks
            | Self::SelectedPullRequestWorkflows => true,
            Self::ActiveInbox
            | Self::ActiveInboxLight
            | Self::RepositoryActions
            | Self::ForYou
            | Self::InProgress
            | Self::InvolvedPullRequests => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncReason {
    Scheduled,
    FocusGained,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncDecision {
    RunNow,
    Wait(Duration),
    SkipInFlight,
    Backoff(Duration),
}

impl SyncDecision {
    pub fn loop_delay(self) -> Duration {
        match self {
            Self::RunNow => Duration::from_secs(1),
            Self::Wait(delay) | Self::Backoff(delay) => delay,
            Self::SkipInFlight => Duration::from_secs(5),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SyncState {
    pub last_successful_fetch_at: Option<DateTime<Utc>>,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub failure_count: u32,
    pub stale: bool,
    pub in_flight: bool,
}

impl SyncState {
    pub fn mark_attempt(&mut self, now: DateTime<Utc>) {
        self.last_attempt_at = Some(now);
        self.in_flight = true;
    }

    pub fn mark_success(&mut self, now: DateTime<Utc>) {
        self.last_successful_fetch_at = Some(now);
        self.last_attempt_at = Some(now);
        self.failure_count = 0;
        self.stale = false;
        self.in_flight = false;
    }

    pub fn mark_failure(&mut self, now: DateTime<Utc>) {
        self.last_attempt_at = Some(now);
        self.failure_count = self.failure_count.saturating_add(1);
        self.in_flight = false;
    }

    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// Forgets an attempt that was dropped before it finished. Nothing else would clear the
    /// in-flight mark, and it would stop every later sync of the target.
    pub fn mark_cancelled(&mut self) {
        self.in_flight = false;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SyncPolicy {
    pub focused_interval: Duration,
    pub background_interval: Duration,
    pub notification_interval: Duration,
}

impl Default for SyncPolicy {
    fn default() -> Self {
        Self {
            focused_interval: Duration::from_secs(300),
            background_interval: Duration::from_secs(300),
            notification_interval: Duration::from_secs(60),
        }
    }
}

impl SyncPolicy {
    /// The notification check keeps one interval whether Harbor is focused or not.
    pub fn for_target(self, target: SyncTarget) -> Self {
        match target {
            SyncTarget::InvolvedPullRequests => Self {
                focused_interval: self.notification_interval,
                background_interval: self.notification_interval,
                ..self
            },
            _ => self,
        }
    }

    pub fn decision(
        &self,
        reason: SyncReason,
        activity: ActivityState,
        state: &SyncState,
        now: DateTime<Utc>,
    ) -> SyncDecision {
        if state.in_flight {
            return SyncDecision::SkipInFlight;
        }

        if let Some(backoff) = SyncBackoff::for_failure_count(state.failure_count)
            .and_then(|backoff| backoff.remaining_since(state.last_attempt_at, now))
        {
            return SyncDecision::Backoff(backoff);
        }

        if state.stale {
            return SyncDecision::RunNow;
        }

        if reason == SyncReason::FocusGained && self.is_due(state, self.focused_interval, now) {
            return SyncDecision::RunNow;
        }

        let interval = self.interval(activity);

        match state.last_successful_fetch_at {
            None => SyncDecision::RunNow,
            Some(last_successful_fetch_at) => {
                let elapsed = now
                    .signed_duration_since(last_successful_fetch_at)
                    .to_std()
                    .unwrap_or_default();
                if elapsed >= interval {
                    SyncDecision::RunNow
                } else {
                    SyncDecision::Wait(interval - elapsed)
                }
            }
        }
    }

    pub fn interval(&self, activity: ActivityState) -> Duration {
        match activity {
            ActivityState::Focused => self.focused_interval,
            ActivityState::Background => self.background_interval,
        }
    }

    fn is_due(&self, state: &SyncState, interval: Duration, now: DateTime<Utc>) -> bool {
        state.last_successful_fetch_at.is_none_or(|last| {
            now.signed_duration_since(last).to_std().unwrap_or_default() >= interval
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SyncBackoff {
    delay: Duration,
}

impl SyncBackoff {
    pub fn for_failure_count(failure_count: u32) -> Option<Self> {
        if failure_count == 0 {
            return None;
        }

        let exponent = failure_count.saturating_sub(1).min(5);
        Some(Self {
            delay: Duration::from_secs(30 * 2_u64.pow(exponent)),
        })
    }

    pub fn remaining_since(
        self,
        last_attempt_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Option<Duration> {
        let last_attempt_at = last_attempt_at?;
        let elapsed = now
            .signed_duration_since(last_attempt_at)
            .to_std()
            .unwrap_or_default();
        self.delay
            .checked_sub(elapsed)
            .filter(|remaining| !remaining.is_zero())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, TimeZone, Utc};

    use super::*;

    #[test]
    fn notification_check_uses_its_own_interval_in_the_background() {
        let policy = SyncPolicy {
            background_interval: Duration::from_secs(1800),
            ..SyncPolicy::default()
        };
        let state = SyncState {
            last_successful_fetch_at: Some(time(8)),
            ..SyncState::default()
        };
        let decide = |target| {
            policy.for_target(target).decision(
                SyncReason::Scheduled,
                ActivityState::Background,
                &state,
                time(10),
            )
        };

        assert_eq!(
            decide(SyncTarget::InvolvedPullRequests),
            SyncDecision::RunNow
        );
        assert!(matches!(
            decide(SyncTarget::ActiveInbox),
            SyncDecision::Wait(_)
        ));
    }

    #[test]
    fn focused_sync_refreshes_every_five_minutes() {
        let policy = SyncPolicy::default();
        let now = time(10);
        let state = SyncState {
            last_successful_fetch_at: Some(time(6)),
            ..SyncState::default()
        };

        assert_eq!(
            policy.decision(SyncReason::Scheduled, ActivityState::Focused, &state, now,),
            SyncDecision::Wait(Duration::from_secs(60))
        );
        assert_eq!(
            policy.decision(
                SyncReason::Scheduled,
                ActivityState::Focused,
                &SyncState {
                    last_successful_fetch_at: Some(time(5)),
                    ..SyncState::default()
                },
                now,
            ),
            SyncDecision::RunNow
        );
    }

    #[test]
    fn focus_catch_up_uses_focused_cadence() {
        let policy = SyncPolicy::default();
        let now = time(10);

        assert_eq!(
            policy.decision(
                SyncReason::FocusGained,
                ActivityState::Focused,
                &SyncState {
                    last_successful_fetch_at: Some(now - chrono::Duration::seconds(31)),
                    ..SyncState::default()
                },
                now,
            ),
            SyncDecision::Wait(Duration::from_secs(269))
        );
        assert_eq!(
            policy.decision(
                SyncReason::FocusGained,
                ActivityState::Focused,
                &SyncState {
                    last_successful_fetch_at: Some(now - chrono::Duration::seconds(300)),
                    ..SyncState::default()
                },
                now,
            ),
            SyncDecision::RunNow
        );
    }

    #[test]
    fn background_sync_refreshes_every_five_minutes() {
        let policy = SyncPolicy::default();
        let now = time(10);

        assert_eq!(
            policy.decision(
                SyncReason::Scheduled,
                ActivityState::Background,
                &SyncState {
                    last_successful_fetch_at: Some(now - chrono::Duration::seconds(240)),
                    ..SyncState::default()
                },
                now,
            ),
            SyncDecision::Wait(Duration::from_secs(60))
        );
        assert_eq!(
            policy.decision(
                SyncReason::Scheduled,
                ActivityState::Background,
                &SyncState {
                    last_successful_fetch_at: Some(now - chrono::Duration::seconds(300)),
                    ..SyncState::default()
                },
                now,
            ),
            SyncDecision::RunNow
        );
    }

    #[test]
    fn stale_sync_runs_immediately() {
        let policy = SyncPolicy::default();
        let now = time(10);
        let fresh = SyncState {
            last_successful_fetch_at: Some(now),
            ..SyncState::default()
        };

        assert_eq!(
            policy.decision(
                SyncReason::Scheduled,
                ActivityState::Focused,
                &SyncState {
                    stale: true,
                    ..fresh
                },
                now,
            ),
            SyncDecision::RunNow
        );
    }

    #[test]
    fn failures_back_off_from_completion_even_when_stale_or_refocused() {
        let policy = SyncPolicy::default();
        let now = time(10);
        let mut state = SyncState {
            last_successful_fetch_at: Some(time(1)),
            ..SyncState::default()
        };
        state.mark_stale();
        state.mark_attempt(now - chrono::Duration::seconds(45));
        state.mark_failure(now);

        for reason in [SyncReason::Scheduled, SyncReason::FocusGained] {
            assert_eq!(
                policy.decision(reason, ActivityState::Focused, &state, now),
                SyncDecision::Backoff(Duration::from_secs(30))
            );
            assert_eq!(
                policy.decision(
                    reason,
                    ActivityState::Focused,
                    &state,
                    now + chrono::Duration::seconds(30),
                ),
                SyncDecision::RunNow
            );
        }
    }

    fn time(minute: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 5, 1, 10, minute as u32, 0)
            .single()
            .expect("valid test time")
    }
}
