use std::time::Duration;

use harbor_domain::{
    PullRequestRef, PullRequestStack, RepoId, StackMergeAction, StackMergeOutcome,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{GitHubError, GitHubTransport, Result, dto};

use super::{
    GitHubClient, pull_requests::merge_method_name, queries::PULL_REQUEST_SUMMARY_FRAGMENT,
};

const MAX_ASYNC_MERGE_POLLS: usize = 120;
const ASYNC_MERGE_POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Deserialize)]
#[serde(tag = "status", content = "details", rename_all = "snake_case")]
enum AsyncMergeResponse {
    Pending { uuid: String },
    Merged {},
    Enqueued {},
    Failed { message: String },
}

#[derive(Debug, Eq, PartialEq)]
enum AsyncMergeStep {
    Finished(StackMergeOutcome),
    /// Ask again for the request with this identifier once the delay has passed.
    Poll {
        uuid: String,
        delay: Duration,
    },
}

/// Decides what follows a merge response, given how many times the request was polled so far.
fn async_merge_step(response: Value, polls_made: usize) -> Result<AsyncMergeStep> {
    match dto::from_json(response)? {
        AsyncMergeResponse::Merged {} => Ok(AsyncMergeStep::Finished(StackMergeOutcome::Merged)),
        AsyncMergeResponse::Enqueued {} => {
            Ok(AsyncMergeStep::Finished(StackMergeOutcome::Enqueued))
        }
        AsyncMergeResponse::Failed { message } => Err(GitHubError::Transport(message)),
        AsyncMergeResponse::Pending { .. } if polls_made >= MAX_ASYNC_MERGE_POLLS => {
            Err(GitHubError::RequestBudget(
                "GitHub is still processing this stack. Check its status on GitHub before trying again."
                    .into(),
            ))
        }
        AsyncMergeResponse::Pending { uuid } => {
            if uuid.is_empty()
                || !uuid
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
            {
                return Err(GitHubError::Mapping(
                    "Invalid asynchronous merge request identifier".into(),
                ));
            }
            // The merge request itself took a round trip, so the first poll follows at once.
            let delay = if polls_made == 0 {
                Duration::ZERO
            } else {
                ASYNC_MERGE_POLL_INTERVAL
            };
            Ok(AsyncMergeStep::Poll { uuid, delay })
        }
    }
}

impl<T: GitHubTransport> GitHubClient<T> {
    pub async fn get_pull_request_stack(
        &self,
        repository: &RepoId,
        number: u64,
    ) -> Result<PullRequestStack> {
        let path = format!(
            "/repos/{}/{}/stacks/{number}",
            repository.owner, repository.name
        );
        let response = self.transport.rest_get(&path, &[]).await?;
        let stack: dto::ApiPullRequestStack = dto::from_json(response)?;
        if stack.number != number
            || stack.pull_requests.is_empty()
            || stack.pull_requests.len() > 100
        {
            return Err(GitHubError::Mapping(
                "Invalid pull request stack returned by GitHub".into(),
            ));
        }
        let fields = stack
            .pull_requests
            .iter()
            .map(|member| {
                format!(
                    "pr{0}: pullRequest(number: {0}) {{ ...HarborPullRequestSummary body }}",
                    member.number
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let query = format!(
            "query HarborPullRequestStack($owner: String!, $repo: String!) {{ repository(owner: $owner, name: $repo) {{ {fields} }} rateLimit {{ cost remaining limit used }} }}{PULL_REQUEST_SUMMARY_FRAGMENT}"
        );
        let response = self
            .transport
            .graphql(
                &query,
                json!({"owner": repository.owner, "repo": repository.name}),
            )
            .await?;
        dto::stack_from_graphql_value(stack, response)
    }

    pub async fn merge_pull_request_stack(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        action: StackMergeAction,
    ) -> Result<StackMergeOutcome> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        if head_sha.is_empty() {
            return Err(GitHubError::Mapping(
                "The stack is missing its head SHA".into(),
            ));
        }
        let path = format!(
            "/repos/{}/{}/pulls/{number}/merge-async",
            repository.owner, repository.name
        );
        let body = match action {
            StackMergeAction::Enqueue => json!({"sha": head_sha, "merge_action": "merge_queue"}),
            StackMergeAction::Merge(method) => {
                json!({"sha": head_sha, "merge_action": "direct_merge", "merge_method": merge_method_name(method)})
            }
        };
        let mut response = self.transport.rest_put(&path, body).await?;
        let mut polls_made = 0;
        loop {
            match async_merge_step(response, polls_made)? {
                AsyncMergeStep::Finished(outcome) => return Ok(outcome),
                AsyncMergeStep::Poll { uuid, delay } => {
                    if !delay.is_zero() {
                        smol::Timer::after(delay).await;
                    }
                    response = self
                        .transport
                        .rest_get(&format!("{path}/{uuid}"), &[])
                        .await?;
                    polls_made += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(uuid: &str) -> Value {
        json!({"status": "pending", "details": {"uuid": uuid}})
    }

    #[test]
    fn finishes_when_github_reports_an_outcome() {
        for polls_made in [0, MAX_ASYNC_MERGE_POLLS] {
            assert_eq!(
                async_merge_step(json!({"status": "merged", "details": {}}), polls_made).unwrap(),
                AsyncMergeStep::Finished(StackMergeOutcome::Merged)
            );
            assert_eq!(
                async_merge_step(json!({"status": "enqueued", "details": {}}), polls_made).unwrap(),
                AsyncMergeStep::Finished(StackMergeOutcome::Enqueued)
            );
        }
    }

    #[test]
    fn polls_at_once_first_and_then_at_the_interval() {
        assert_eq!(
            async_merge_step(pending("abc-123"), 0).unwrap(),
            AsyncMergeStep::Poll {
                uuid: "abc-123".into(),
                delay: Duration::ZERO
            }
        );
        for polls_made in [1, MAX_ASYNC_MERGE_POLLS - 1] {
            assert_eq!(
                async_merge_step(pending("abc-123"), polls_made).unwrap(),
                AsyncMergeStep::Poll {
                    uuid: "abc-123".into(),
                    delay: ASYNC_MERGE_POLL_INTERVAL
                }
            );
        }
    }

    #[test]
    fn stops_polling_once_the_budget_is_spent() {
        assert!(matches!(
            async_merge_step(pending("abc-123"), MAX_ASYNC_MERGE_POLLS),
            Err(GitHubError::RequestBudget(_))
        ));
    }

    #[test]
    fn fails_on_rejected_merges_and_unusable_responses() {
        let failed = json!({"status": "failed", "details": {"message": "PR #7 requires approval"}});
        match async_merge_step(failed, 3) {
            Err(GitHubError::Transport(message)) => assert_eq!(message, "PR #7 requires approval"),
            other => panic!("expected the merge failure, got {other:?}"),
        }

        for uuid in ["", "../merge", "abc 123"] {
            assert!(matches!(
                async_merge_step(pending(uuid), 0),
                Err(GitHubError::Mapping(_))
            ));
        }
        assert!(matches!(
            async_merge_step(json!({"status": "unknown"}), 0),
            Err(GitHubError::Mapping(_))
        ));
    }
}
