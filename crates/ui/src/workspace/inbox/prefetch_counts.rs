use gpui::Context;
use harbor_domain::{RepoId, preferences::InboxSections};
use harbor_github::{GitHubError, PullRequestListFilter};

use crate::workspace::{
    AppView, PullRequestInboxCacheKey, PullRequestInboxMode, state::RepositorySignals,
};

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
            |view, (repo, counts, errors), cx| {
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
                // After the inbox counts, so the two never race for the same requests.
                view.prefetch_repository_signals(vec![repo], cx);
            },
            cx,
        )
        .detach();
    }
}

impl AppView {
    pub(in crate::workspace) fn prefetch_repository_signals(
        &mut self,
        repositories: Vec<RepoId>,
        cx: &mut Context<Self>,
    ) {
        if !self.inbox_ui.prefetch_counts || repositories.is_empty() {
            return;
        }

        let github_api = self.github_api_for_request();
        self.spawn_in_session(
            "failed to update repository signals",
            async move {
                let mut signals = Vec::with_capacity(repositories.len());
                for repository in repositories {
                    let count =
                        |filter| github_api.count_repository_pull_requests(&repository, filter);
                    let counts = async {
                        Ok::<_, GitHubError>(RepositorySignals {
                            review_requests: count(PullRequestListFilter::NeedsReview).await?,
                            failing: count(PullRequestListFilter::AuthoredFailingChecks).await?,
                            ready: count(PullRequestListFilter::AuthoredReadyToMerge).await?,
                        })
                    }
                    .await;
                    match counts {
                        Ok(counts) => signals.push((repository, counts)),
                        Err(error) => tracing::warn!(
                            repository = %repository.full_name(),
                            %error,
                            "failed to load repository signals"
                        ),
                    }
                }
                signals
            },
            |view, signals, _| {
                view.account.repository_signals.extend(signals);
            },
            cx,
        )
        .detach();
    }
}
