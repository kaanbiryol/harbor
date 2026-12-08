use harbor_domain::PullRequest;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PullRequestInboxRefreshIntent {
    PreferCache,
    SwitchMode,
    LightRefresh,
    ManualRefresh,
}

impl PullRequestInboxRefreshIntent {
    pub fn uses_cache(self) -> bool {
        matches!(self, Self::PreferCache | Self::SwitchMode)
    }

    /// Tab switches show the cached snapshot as-is; only an explicit reload refetches it.
    pub fn refreshes_restored_snapshot(self) -> bool {
        self != Self::SwitchMode
    }

    pub fn resets_detail_state(self) -> bool {
        matches!(self, Self::PreferCache | Self::SwitchMode)
    }

    pub fn force_enrichment(self) -> bool {
        self == Self::ManualRefresh
    }

    pub fn prefetches_counts(self) -> bool {
        matches!(self, Self::PreferCache | Self::ManualRefresh)
    }
}

pub fn append_pull_request_page(
    pull_requests: &mut Vec<PullRequest>,
    page_pull_requests: Vec<PullRequest>,
) -> Vec<usize> {
    page_pull_requests
        .into_iter()
        .map(|pull_request| {
            if let Some(index) = pull_requests.iter().position(|existing| {
                existing.repo == pull_request.repo && existing.number == pull_request.number
            }) {
                pull_requests[index] = pull_request;
                index
            } else {
                let index = pull_requests.len();
                pull_requests.push(pull_request);
                index
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use harbor_domain::{ChecksSummary, MergeState, PullRequestState, RepoId};

    use super::*;

    fn pull_request() -> PullRequest {
        PullRequest {
            repo: RepoId::new("acme", "app"),
            node_id: "pr-node".to_string(),
            number: 7,
            title: "Add feature".to_string(),
            body: None,
            author: "octocat".to_string(),
            author_avatar_url: None,
            url: "https://github.com/acme/app/pull/7".to_string(),
            state: PullRequestState::Open,
            is_draft: false,
            head_ref: "feature".to_string(),
            base_ref: "main".to_string(),
            head_sha: "abc123".to_string(),
            review_decision: None,
            merge_state: Some(MergeState::Clean),
            merge_capabilities: Default::default(),
            stack: None,
            labels: Vec::new(),
            assignees: Vec::new(),
            requested_reviewers: Vec::new(),
            requested_teams: Vec::new(),
            checks_summary: ChecksSummary::default(),
            unresolved_threads: 0,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn append_pull_request_page_replaces_existing_rows_and_returns_the_page_indices() {
        let mut existing_pull_request = pull_request();
        existing_pull_request.title = "Old title".to_string();
        let mut updated_pull_request = existing_pull_request.clone();
        updated_pull_request.title = "Updated title".to_string();
        let mut new_pull_request = pull_request();
        new_pull_request.number = 8;
        new_pull_request.node_id = "pr-node-8".to_string();

        let mut pull_requests = vec![existing_pull_request];
        let indices = append_pull_request_page(
            &mut pull_requests,
            vec![updated_pull_request, new_pull_request],
        );

        assert_eq!(indices, vec![0, 1]);
        assert_eq!(
            pull_requests
                .iter()
                .map(|pull_request| (pull_request.number, pull_request.title.as_str()))
                .collect::<Vec<_>>(),
            vec![(7, "Updated title"), (8, "Add feature")]
        );
    }
}
