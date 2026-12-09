use std::collections::HashMap;

use gpui::{AppContext, Context};
use harbor_domain::PullRequestEnrichment;

use crate::{
    async_updates::SessionUpdateExt,
    workspace::{AppView, PullRequestInboxCacheKey, PullRequestRowEnrichmentKey},
};

impl AppView {
    pub(in crate::workspace) fn prefetch_visible_pull_request_row_enrichments(
        &mut self,
        indices: impl IntoIterator<Item = usize>,
        cx: &mut Context<Self>,
    ) {
        let mut indices = indices.into_iter().peekable();
        if indices.peek().is_none() {
            return;
        }
        let auth_generation = self.auth_generation;
        let Some(inbox_key) = self.current_pull_request_inbox_key() else {
            return;
        };
        let row_enrichment_requests =
            self.visible_pull_request_row_enrichment_requests(inbox_key.clone(), indices);
        if row_enrichment_requests.is_empty() {
            return;
        }

        let node_ids = row_enrichment_requests
            .iter()
            .map(|key| key.node_id().to_string())
            .collect::<Vec<_>>();
        let github_api = self.github_api_for_request();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn({
                    async move { github_api.enrich_pull_requests_by_node_ids(&node_ids).await }
                })
                .await;

            this.update_in_session_or_log(
                cx,
                auth_generation,
                "failed to update visible pull request row enrichment",
                move |view, cx| {
                    if view.current_pull_request_inbox_key().as_ref() != Some(&inbox_key) {
                        return;
                    }

                    match result {
                        Ok(enrichments) => {
                            if view.apply_visible_pull_request_row_enrichments(
                                &inbox_key,
                                &row_enrichment_requests,
                                enrichments,
                            ) {
                                view.cache_current_pull_request_inbox_snapshot(cx);
                                cx.notify();
                            }
                        }
                        Err(error) => {
                            tracing::warn!(
                                repository = %inbox_key.repository().full_name(),
                                mode = inbox_key.mode().key(),
                                %error,
                                "failed to prefetch visible pull request row enrichment"
                            );
                        }
                    }
                },
            );
        })
        .detach();
    }

    fn visible_pull_request_row_enrichment_requests(
        &mut self,
        inbox_key: PullRequestInboxCacheKey,
        indices: impl IntoIterator<Item = usize>,
    ) -> Vec<PullRequestRowEnrichmentKey> {
        let mut keys = Vec::new();

        for index in indices {
            let Some(pull_request) = self.pull_request_inbox.pull_requests.get(index) else {
                continue;
            };
            let Some(key) = PullRequestRowEnrichmentKey::new(inbox_key.clone(), pull_request)
            else {
                continue;
            };
            if !self
                .account
                .inbox_cache
                .mark_row_enrichment_attempted(key.clone())
            {
                continue;
            }

            keys.push(key);
        }

        keys
    }

    fn apply_visible_pull_request_row_enrichments(
        &mut self,
        inbox_key: &PullRequestInboxCacheKey,
        requested_keys: &[PullRequestRowEnrichmentKey],
        enrichments: Vec<PullRequestEnrichment>,
    ) -> bool {
        let mut enrichments_by_node_id = enrichments
            .into_iter()
            .map(|enrichment| (enrichment.node_id.clone(), enrichment))
            .collect::<HashMap<_, _>>();
        let mut changed = false;

        for pull_request in &mut self.pull_request_inbox.pull_requests {
            let Some(row_key) = PullRequestRowEnrichmentKey::new(inbox_key.clone(), pull_request)
            else {
                continue;
            };
            if !requested_keys.contains(&row_key) {
                continue;
            }
            let Some(enrichment) = enrichments_by_node_id.remove(&pull_request.node_id) else {
                continue;
            };

            if pull_request.review_decision != enrichment.review_decision {
                pull_request.review_decision = enrichment.review_decision;
                changed = true;
            }
            if let Some(merge_state) = enrichment.merge_state
                && pull_request.merge_state != Some(merge_state)
            {
                pull_request.merge_state = Some(merge_state);
                changed = true;
            }
            if pull_request.checks_summary != enrichment.checks_summary {
                pull_request.checks_summary = enrichment.checks_summary;
                changed = true;
            }
            if pull_request.merge_capabilities != enrichment.merge_capabilities {
                pull_request.merge_capabilities = enrichment.merge_capabilities;
                changed = true;
            }
        }

        changed
    }
}
