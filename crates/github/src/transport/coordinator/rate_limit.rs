use std::time::Duration;

use crate::{GitHubApiFamily, GitHubRateLimitStatus, GitHubRequestAttribution};

use super::RequestCoordinator;

impl RequestCoordinator {
    pub(in crate::transport) fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .latest_rate_limit
            .clone()
    }

    pub(in crate::transport) fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .latest_rate_limits
            .values()
            .cloned()
            .collect()
    }

    pub(in crate::transport) fn record_rate_limit_and_attribution(
        &self,
        family: GitHubApiFamily,
        operation_name: String,
        rate_limit: &GitHubRateLimitStatus,
        duration: Duration,
        graphql_cost: Option<u64>,
    ) {
        let has_rate_limit = rate_limit.retry_after_seconds.is_some()
            || rate_limit.reset_epoch_seconds.is_some()
            || rate_limit.resource.is_some()
            || rate_limit.remaining.is_some()
            || rate_limit.limit.is_some();
        if !has_rate_limit {
            return;
        }
        let rate_limit_status = rate_limit.clone();

        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let resource = rate_limit_status
            .resource
            .clone()
            .unwrap_or_else(|| family.label().to_string());
        let previous = state.latest_rate_limits.get(&resource);
        let spent = rate_limit_spent(previous, &rate_limit_status);

        let attribution = GitHubRequestAttribution {
            operation_name,
            family,
            resource: Some(resource.clone()),
            graphql_cost,
            remaining: rate_limit_status.remaining,
            limit: rate_limit_status.limit,
            used: rate_limit_status.used,
            spent,
            duration_ms: duration.as_millis().min(u128::from(u64::MAX)) as u64,
        };

        state.latest_rate_limit = Some(rate_limit_status.clone());
        state.latest_rate_limits.insert(resource, rate_limit_status);

        let graphql_expense = attribution.graphql_cost.or(attribution.spent);
        if attribution.family == GitHubApiFamily::GraphQl && graphql_expense.unwrap_or(0) >= 20 {
            tracing::warn!(
                operation = attribution.operation_name,
                graphql_cost = attribution.graphql_cost,
                spent = attribution.spent,
                remaining = attribution.remaining,
                limit = attribution.limit,
                duration_ms = attribution.duration_ms,
                "expensive github graphql request completed"
            );
        }

        if attribution.family == GitHubApiFamily::GraphQl {
            tracing::info!(
                operation = attribution.operation_name,
                graphql_cost = attribution.graphql_cost,
                spent = attribution.spent,
                remaining = attribution.remaining,
                limit = attribution.limit,
                duration_ms = attribution.duration_ms,
                "github graphql request completed"
            );
        }

        tracing::debug!(
            operation = attribution.operation_name,
            family = attribution.family.label(),
            resource = attribution.resource.as_deref(),
            graphql_cost = attribution.graphql_cost,
            spent = attribution.spent,
            remaining = attribution.remaining,
            limit = attribution.limit,
            duration_ms = attribution.duration_ms,
            "github request completed"
        );
    }
}

fn rate_limit_spent(
    previous: Option<&GitHubRateLimitStatus>,
    current: &GitHubRateLimitStatus,
) -> Option<u64> {
    if let (Some(previous), Some(current_used)) = (previous, current.used)
        && let Some(previous_used) = previous.used
    {
        return current_used.checked_sub(previous_used);
    }

    if let (Some(previous), Some(current_remaining)) = (previous, current.remaining)
        && let Some(previous_remaining) = previous.remaining
    {
        return previous_remaining.checked_sub(current_remaining);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(
        resource: Option<&str>,
        remaining: Option<u64>,
        used: Option<u64>,
    ) -> GitHubRateLimitStatus {
        GitHubRateLimitStatus {
            resource: resource.map(str::to_string),
            remaining,
            used,
            limit: Some(5000),
            ..Default::default()
        }
    }

    fn record(
        coordinator: &RequestCoordinator,
        family: GitHubApiFamily,
        rate_limit: &GitHubRateLimitStatus,
    ) {
        coordinator.record_rate_limit_and_attribution(
            family,
            "Operation".to_string(),
            rate_limit,
            Duration::from_millis(1),
            None,
        );
    }

    #[test]
    fn spent_prefers_used_delta() {
        let previous = status(None, Some(100), Some(10));
        let current = status(None, Some(50), Some(13));

        assert_eq!(rate_limit_spent(Some(&previous), &current), Some(3));
    }

    #[test]
    fn spent_falls_back_to_remaining_delta() {
        let previous = status(None, Some(100), None);
        let current = status(None, Some(96), None);

        assert_eq!(rate_limit_spent(Some(&previous), &current), Some(4));
    }

    #[test]
    fn spent_is_unknown_without_previous_or_after_reset() {
        let current = status(None, Some(96), Some(4));
        let before_reset = status(None, Some(10), Some(4990));

        assert_eq!(rate_limit_spent(None, &current), None);
        assert_eq!(rate_limit_spent(Some(&before_reset), &current), None);
    }

    #[test]
    fn ignores_responses_without_rate_limit_headers() {
        let coordinator = RequestCoordinator::default();

        record(
            &coordinator,
            GitHubApiFamily::Rest,
            &GitHubRateLimitStatus::default(),
        );

        assert_eq!(coordinator.latest_rate_limit(), None);
        assert!(coordinator.latest_rate_limits().is_empty());
    }

    #[test]
    fn tracks_latest_status_per_resource_with_family_fallback() {
        let coordinator = RequestCoordinator::default();
        let core = status(Some("core"), Some(4999), Some(1));
        let unlabeled_graphql = status(None, Some(4000), Some(1000));
        let newer_core = status(Some("core"), Some(4998), Some(2));

        record(&coordinator, GitHubApiFamily::Rest, &core);
        record(&coordinator, GitHubApiFamily::GraphQl, &unlabeled_graphql);
        record(&coordinator, GitHubApiFamily::Rest, &newer_core);

        assert_eq!(coordinator.latest_rate_limit(), Some(newer_core.clone()));
        let mut latest = coordinator.latest_rate_limits();
        latest.sort_by_key(|status| status.remaining);
        assert_eq!(latest, vec![unlabeled_graphql, newer_core]);
    }
}
