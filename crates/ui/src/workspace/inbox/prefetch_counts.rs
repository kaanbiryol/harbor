use gpui::Context;
use harbor_domain::{RepoId, preferences::InboxSections};

use crate::workspace::{AppView, PullRequestInboxCacheKey, PullRequestInboxMode};

impl AppView {
    pub(super) fn prefetch_pull_request_inbox_counts(
        &mut self,
        repo: RepoId,
        cx: &mut Context<Self>,
    ) {
        if !self.inbox_ui.prefetch_counts {
            return;
        }

        let github_api = self.github_api_for_request();
        let sections = self.preferences.value.inbox_layout(&repo).sections;
        self.spawn_in_session(
            "failed to update pull request inbox counts",
            async move {
                let mut counts = Vec::with_capacity(PullRequestInboxMode::ALL.len());
                let mut errors = Vec::new();

                for mode in PullRequestInboxMode::ALL {
                    let fetch = match mode {
                        PullRequestInboxMode::Open => sections == InboxSections::default(),
                        PullRequestInboxMode::NeedsReview => sections.review_requests,
                        PullRequestInboxMode::Authored => sections.authored,
                        _ => true,
                    };
                    if !fetch {
                        continue;
                    }
                    match github_api
                        .count_repository_pull_requests(&repo, mode.list_filter())
                        .await
                    {
                        Ok(count) => counts.push((mode, count)),
                        Err(error) => errors.push((mode, error.to_string())),
                    }
                }

                (repo, counts, errors)
            },
            |view, (repo, counts, errors), _| {
                for (mode, error) in errors {
                    tracing::warn!(
                        repository = %repo.full_name(),
                        mode = mode.key(),
                        %error,
                        "failed to load pull request inbox count"
                    );
                }

                for (mode, count) in counts {
                    view.account
                        .inbox_cache
                        .insert_count(PullRequestInboxCacheKey::new(repo.clone(), mode), count);
                }
            },
            cx,
        )
        .detach();
    }
}
