use std::collections::HashMap;

use harbor_domain::{MergeState, PullRequest, PullRequestEnrichment};

pub(super) fn merge_light_pull_request_rows(previous: &[PullRequest], current: &mut [PullRequest]) {
    let previous_by_number = previous
        .iter()
        .map(|pull_request| (pull_request.number, pull_request))
        .collect::<HashMap<_, _>>();

    for pull_request in current {
        let Some(previous_pull_request) = previous_by_number.get(&pull_request.number) else {
            continue;
        };

        if previous_pull_request.head_sha != pull_request.head_sha {
            continue;
        }

        if pull_request.node_id.is_empty() {
            pull_request.node_id = previous_pull_request.node_id.clone();
        }
        pull_request.review_decision = previous_pull_request.review_decision;
        pull_request.checks_summary = previous_pull_request.checks_summary;
        pull_request.merge_capabilities = previous_pull_request.merge_capabilities;
        pull_request.unresolved_threads = previous_pull_request.unresolved_threads;
        if pull_request.created_at.is_none() {
            pull_request.created_at = previous_pull_request.created_at;
        }
        pull_request.merge_state =
            MergeState::latest_known(pull_request.merge_state, previous_pull_request.merge_state);
    }
}

pub(super) fn pull_request_enrichment_node_ids(current: &[PullRequest]) -> Vec<String> {
    current
        .iter()
        .filter(|pull_request| !pull_request.node_id.is_empty())
        .map(|pull_request| pull_request.node_id.clone())
        .collect()
}

pub(super) fn apply_pull_request_enrichments(
    pull_requests: &mut [PullRequest],
    enrichments: Vec<PullRequestEnrichment>,
) {
    let mut enrichments_by_node_id = enrichments
        .into_iter()
        .map(|enrichment| (enrichment.node_id.clone(), enrichment))
        .collect::<HashMap<_, _>>();

    for pull_request in pull_requests {
        if let Some(enrichment) = enrichments_by_node_id.remove(&pull_request.node_id) {
            pull_request.apply_enrichment(enrichment);
        }
    }
}

#[cfg(test)]
mod tests {
    use harbor_domain::PullRequestEnrichment;
    use harbor_domain::{
        ChecksSummary, MergeQueueState, MergeState, PullRequestMergeCapabilities, ReviewDecision,
    };

    use super::{apply_pull_request_enrichments, merge_light_pull_request_rows};
    use crate::test_support::{pending_pull_request as pull_request, time};

    #[test]
    fn light_pull_request_merge_preserves_order_and_matching_row_fields() {
        let mut previous = pull_request(7);
        previous.node_id = "node-7".to_string();
        previous.review_decision = Some(ReviewDecision::Approved);
        previous.merge_capabilities = PullRequestMergeCapabilities {
            queue_state: MergeQueueState::Enabled,
            viewer_can_queue: true,
            ..Default::default()
        };
        previous.unresolved_threads = 3;
        previous.checks_summary = ChecksSummary {
            total: 2,
            passed: 1,
            failed: 1,
            pending: 0,
            skipped: 0,
        };
        let mut other_previous = pull_request(8);
        other_previous.node_id = "node-8".to_string();
        let mut current = vec![pull_request(8), pull_request(7)];
        current[0].node_id.clear();
        current[1].node_id.clear();
        current[1].created_at = None;

        merge_light_pull_request_rows(&[previous, other_previous], &mut current);

        assert_eq!(current[0].number, 8);
        assert_eq!(current[0].node_id, "node-8");
        assert_eq!(current[1].number, 7);
        assert_eq!(current[1].node_id, "node-7");
        assert_eq!(current[1].review_decision, Some(ReviewDecision::Approved));
        assert_eq!(current[1].unresolved_threads, 3);
        assert_eq!(current[1].checks_summary.failed, 1);
        assert_eq!(
            current[1].merge_capabilities.queue_state,
            MergeQueueState::Enabled
        );
        assert_eq!(current[1].created_at, Some(time(1)));
    }

    #[test]
    fn enrichment_application_preserves_order_and_updates_matching_rows() {
        let mut pull_requests = vec![pull_request(7), pull_request(8)];
        pull_requests[0].node_id = "node-7".to_string();
        pull_requests[1].node_id = "node-8".to_string();
        let enrichments = vec![PullRequestEnrichment {
            node_id: "node-8".to_string(),
            review_decision: Some(ReviewDecision::ChangesRequested),
            merge_state: Some(MergeState::Blocked),
            checks_summary: ChecksSummary {
                total: 1,
                passed: 0,
                failed: 1,
                pending: 0,
                skipped: 0,
            },
            merge_capabilities: PullRequestMergeCapabilities {
                queue_state: MergeQueueState::Queued,
                ..Default::default()
            },
        }];

        apply_pull_request_enrichments(&mut pull_requests, enrichments);

        assert_eq!(pull_requests[0].number, 7);
        assert_eq!(pull_requests[0].review_decision, None);
        assert_eq!(pull_requests[1].number, 8);
        assert_eq!(
            pull_requests[1].review_decision,
            Some(ReviewDecision::ChangesRequested)
        );
        assert_eq!(pull_requests[1].merge_state, Some(MergeState::Blocked));
        assert_eq!(pull_requests[1].checks_summary.failed, 1);
        assert_eq!(
            pull_requests[1].merge_capabilities.queue_state,
            MergeQueueState::Queued
        );
    }

    #[test]
    fn enrichment_still_computing_the_merge_state_keeps_the_known_one() {
        for computing in [None, Some(MergeState::Unknown)] {
            let mut pull_requests = vec![pull_request(7)];
            pull_requests[0].node_id = "node-7".to_string();
            pull_requests[0].merge_state = Some(MergeState::Clean);

            apply_pull_request_enrichments(
                &mut pull_requests,
                vec![PullRequestEnrichment {
                    node_id: "node-7".to_string(),
                    review_decision: None,
                    merge_state: computing,
                    checks_summary: ChecksSummary::default(),
                    merge_capabilities: PullRequestMergeCapabilities::default(),
                }],
            );

            assert_eq!(pull_requests[0].merge_state, Some(MergeState::Clean));
        }
    }
}
