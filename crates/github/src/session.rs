use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use crate::{
    ConditionalFetch, GhCliTransport, GitHubAuthApi, GitHubClient, GitHubDeviceSignIn, GitHubError,
    GitHubNotificationApi, GitHubPullRequestApi, GitHubPullRequestMutationApi,
    GitHubRateLimitStatus, GitHubRepositoryApi, GitHubReviewApi, GitHubReviewMutationApi,
    GitHubTransportSource, GitHubWorkflowApi, GitHubWorkflowMutationApi, HttpCacheValidator,
    OctocrabTransport, OpenPullRequestSections, PullRequestCiSource, PullRequestContentSource,
    PullRequestInboxSource, PullRequestListFilter, PullRequestPage, PullRequestPageCursor,
    RepositoryList, Result, ViewerPullRequests, transport::start_oauth_device_flow,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use harbor_domain::{
    CheckRun, DiffFile, FileViewedState, MergeMethod, PullRequest, PullRequestComment,
    PullRequestCommit, PullRequestEnrichment, PullRequestMetadataOptions, PullRequestRef,
    PullRequestReview, ReactionContent, RepoId, ReviewCommentId, ReviewCommentRange, ReviewThread,
    ReviewThreadId, SubmitPullRequestReviewEvent, Workflow, WorkflowJob, WorkflowRun,
    notifications::{NotificationThread, NotificationThreadAction},
    preferences::InboxSections,
};

// One search page keeps the background check to a single request per interval.
const INVOLVED_PULL_REQUEST_LIMIT: usize = 50;

#[derive(Clone, Debug, Default)]
pub struct GitHubSession {
    state: Arc<Mutex<SessionState>>,
}

#[derive(Clone, Debug, Default)]
struct SessionState {
    client: Option<GitHubClient<GitHubTransportSource>>,
    current_user_login: Option<String>,
    generation: u64,
}

impl GitHubSession {
    // A panic while holding the lock cannot leave SessionState half-updated, so recover the
    // inner value instead of reporting the user as signed out.
    fn state(&self) -> MutexGuard<'_, SessionState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn client(&self) -> Result<GitHubClient<GitHubTransportSource>> {
        self.state()
            .client
            .clone()
            .ok_or(GitHubError::Unauthenticated)
    }

    fn replace_client(&self, client: Option<GitHubClient<GitHubTransportSource>>) -> Result<()> {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        state.client = client;
        state.current_user_login = None;
        Ok(())
    }

    fn cache_current_user_login(&self, generation: u64, login: String) -> Result<()> {
        let mut state = self.state();
        if state.generation != generation {
            return Err(GitHubError::SessionChanged);
        }
        state.current_user_login = Some(login);
        Ok(())
    }
}

/// Implements a trait for `GitHubSession` whose listed methods only hand their arguments
/// to the signed-in client. Methods that do more go in `custom`.
macro_rules! forward_to_client {
    (impl $api:ident {
        $(async fn $name:ident(&self $(, $argument:ident: $argument_type:ty)* $(,)?) -> $output:ty;)*
        $(custom { $($custom:tt)* })?
    }) => {
        #[async_trait]
        impl $api for GitHubSession {
            $(
                async fn $name(&self $(, $argument: $argument_type)*) -> $output {
                    self.client()?.$name($($argument),*).await
                }
            )*
            $($($custom)*)?
        }
    };
}

forward_to_client! {
    impl PullRequestInboxSource {
        async fn list_repository_pull_request_page(
            &self,
            repository: &RepoId,
            filter: PullRequestListFilter,
            cursor: Option<PullRequestPageCursor>,
            page_size: usize,
        ) -> Result<PullRequestPage>;
        async fn search_repository_pull_request_page(
            &self,
            repository: &RepoId,
            filter: PullRequestListFilter,
            query: &str,
            cursor: Option<PullRequestPageCursor>,
            page_size: usize,
        ) -> Result<PullRequestPage>;
        async fn count_repository_pull_requests(
            &self,
            repository: &RepoId,
            filter: PullRequestListFilter,
        ) -> Result<usize>;
        async fn list_open_pull_request_sections(
            &self,
            repository: &RepoId,
            sections: InboxSections,
            filter_query: &str,
            page_size: usize,
        ) -> Result<OpenPullRequestSections>;
        async fn enrich_pull_requests_by_node_ids(
            &self,
            node_ids: &[String],
        ) -> Result<Vec<PullRequestEnrichment>>;
        async fn list_pull_requests_by_node_ids(
            &self,
            node_ids: &[String],
        ) -> Result<Vec<PullRequest>>;
        async fn list_viewer_pull_requests(&self) -> Result<ViewerPullRequests>;
        async fn count_review_requests(&self) -> Result<usize>;
        custom {
            async fn list_repository_pull_requests_light_page(
                &self,
                repository: &RepoId,
                filter: PullRequestListFilter,
                cursor: Option<PullRequestPageCursor>,
                page_size: usize,
                validator: Option<HttpCacheValidator>,
            ) -> Result<ConditionalFetch<PullRequestPage>> {
                self.client()?
                    .list_repository_pull_requests_light_page(
                        repository,
                        filter,
                        cursor,
                        page_size,
                        validator.as_ref(),
                    )
                    .await
            }

            async fn list_involved_pull_requests(&self) -> Result<Vec<PullRequest>> {
                self.client()?
                    .list_involved_pull_requests(INVOLVED_PULL_REQUEST_LIMIT)
                    .await
            }
        }
    }
}

forward_to_client! {
    impl PullRequestCiSource {
        async fn list_check_runs(
            &self,
            repository: &RepoId,
            head_sha: &str,
        ) -> Result<Vec<CheckRun>>;
        async fn list_workflow_runs_for_head(
            &self,
            repository: &RepoId,
            head_sha: &str,
        ) -> Result<Vec<WorkflowRun>>;
    }
}

forward_to_client! {
    impl PullRequestContentSource {
        async fn get_pull_request(&self, pull_request: &PullRequestRef) -> Result<PullRequest>;
        async fn list_pull_request_files(
            &self,
            pull_request: &PullRequestRef,
        ) -> Result<Vec<DiffFile>>;
        async fn list_pull_request_file_viewed_states(
            &self,
            pull_request: &PullRequestRef,
        ) -> Result<HashMap<String, FileViewedState>>;
        async fn list_commit_files(&self, repository: &RepoId, sha: &str) -> Result<Vec<DiffFile>>;
    }
}

#[async_trait]
impl GitHubAuthApi for GitHubSession {
    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        self.state()
            .client
            .as_ref()
            .map(GitHubClient::latest_rate_limits)
            .unwrap_or_default()
    }

    fn snapshot(&self) -> Option<Arc<dyn crate::GitHubApi>> {
        Some(Arc::new(Self {
            state: Arc::new(Mutex::new(self.state().clone())),
        }))
    }

    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        self.state()
            .client
            .as_ref()
            .and_then(GitHubClient::latest_rate_limit)
    }

    async fn gh_cli_preflight(&self) -> Result<()> {
        GhCliTransport::default().preflight().await
    }

    async fn start_device_sign_in(&self, client_id: String) -> Result<GitHubDeviceSignIn> {
        let flow = start_oauth_device_flow(client_id).await?;
        Ok(GitHubDeviceSignIn {
            user_code: flow.user_code().to_string(),
            verification_uri: flow.verification_uri().to_string(),
            token: Box::pin(flow.poll_for_token()),
        })
    }

    fn configure_token(&self, token: String) -> Result<()> {
        let transport = OctocrabTransport::with_token(token)?;
        self.replace_client(Some(GitHubClient::new(GitHubTransportSource::Token(
            transport,
        ))))
    }

    fn configure_gh_cli(&self) -> Result<()> {
        self.replace_client(Some(GitHubClient::new(GitHubTransportSource::GhCli(
            GhCliTransport::default(),
        ))))
    }

    fn clear_auth(&self) -> Result<()> {
        self.replace_client(None)
    }

    fn has_auth(&self) -> bool {
        self.state().client.is_some()
    }
}

forward_to_client! {
    impl GitHubRepositoryApi {
        async fn list_repositories(&self) -> Result<RepositoryList>;
        async fn get_repository(&self, repository: &RepoId) -> Result<RepoId>;
        async fn list_pull_request_metadata_options(
            &self,
            repository: &RepoId,
        ) -> Result<PullRequestMetadataOptions>;
        custom {
            async fn current_user(&self) -> Result<String> {
                let (client, generation) = {
                    let state = self.state();
                    if let Some(login) = &state.current_user_login {
                        return Ok(login.clone());
                    }
                    (
                        state.client.clone().ok_or(GitHubError::Unauthenticated)?,
                        state.generation,
                    )
                };
                let login = client.current_user().await?;
                self.cache_current_user_login(generation, login.clone())?;
                Ok(login)
            }
        }
    }
}

forward_to_client! {
    impl GitHubPullRequestApi {
        async fn get_pull_request_stack(
            &self,
            repository: &RepoId,
            number: u64,
        ) -> Result<harbor_domain::PullRequestStack>;
        async fn list_pull_request_commits(
            &self,
            pull_request: &PullRequestRef,
        ) -> Result<Vec<PullRequestCommit>>;
    }
}

forward_to_client! {
    impl GitHubWorkflowApi {
        async fn list_workflows(&self, repository: &RepoId) -> Result<Vec<Workflow>>;
        async fn list_repository_workflow_run_page(
            &self,
            repository: &RepoId,
            page: usize,
        ) -> Result<crate::WorkflowRunPage>;
        async fn list_workflow_run_page_for_workflow(
            &self,
            repository: &RepoId,
            workflow_id: u64,
            page: usize,
        ) -> Result<crate::WorkflowRunPage>;
        async fn list_workflow_jobs_for_run(
            &self,
            repository: &RepoId,
            run_id: u64,
            attempt: Option<u64>,
        ) -> Result<Vec<WorkflowJob>>;
        async fn workflow_run_log(
            &self,
            repository: &RepoId,
            run_id: u64,
            attempt: Option<u64>,
        ) -> Result<String>;
    }
}

forward_to_client! {
    impl GitHubWorkflowMutationApi {
        async fn dispatch_workflow(
            &self,
            repository: &RepoId,
            workflow_id: u64,
            git_ref: &str,
        ) -> Result<()>;
        async fn rerun_failed_jobs(&self, repository: &RepoId, run_id: u64) -> Result<()>;
    }
}

forward_to_client! {
    impl GitHubReviewApi {
        async fn list_pull_request_reviews(
            &self,
            pull_request: &PullRequestRef,
        ) -> Result<Vec<PullRequestReview>>;
        async fn list_pull_request_comments(
            &self,
            pull_request: &PullRequestRef,
        ) -> Result<Vec<PullRequestComment>>;
        async fn pull_request_review_comment_count(
            &self,
            pull_request: &PullRequestRef,
            review_id: &str,
        ) -> Result<usize>;
        async fn list_review_threads(
            &self,
            pull_request: &PullRequestRef,
            on_page: &(dyn for<'page> Fn(&'page [ReviewThread]) + Sync),
        ) -> Result<Vec<ReviewThread>>;
    }
}

forward_to_client! {
    impl GitHubReviewMutationApi {
        async fn submit_pull_request_review(
            &self,
            pull_request_review_node_id: &str,
            event: SubmitPullRequestReviewEvent,
            body: Option<&str>,
        ) -> Result<()>;
        async fn create_pull_request_review_comment(
            &self,
            pull_request: &PullRequestRef,
            commit_id: &str,
            range: &ReviewCommentRange,
            body: &str,
        ) -> Result<()>;
        async fn start_pull_request_review(
            &self,
            pull_request_node_id: &str,
            commit_id: &str,
            range: &ReviewCommentRange,
            body: &str,
        ) -> Result<String>;
        async fn add_pending_review_thread(
            &self,
            pull_request_review_node_id: &str,
            range: &ReviewCommentRange,
            body: &str,
        ) -> Result<()>;
        async fn add_review_thread_reply(
            &self,
            thread_id: &ReviewThreadId,
            pull_request_review_node_id: Option<&str>,
            body: &str,
        ) -> Result<()>;
        async fn resolve_review_thread(&self, thread_id: &ReviewThreadId) -> Result<()>;
        async fn unresolve_review_thread(&self, thread_id: &ReviewThreadId) -> Result<()>;
        async fn update_review_comment(&self, comment_id: &ReviewCommentId, body: &str) -> Result<()>;
        async fn delete_review_comment(&self, comment_id: &ReviewCommentId) -> Result<()>;
        async fn add_review_comment_reaction(
            &self,
            comment_id: &ReviewCommentId,
            content: ReactionContent,
        ) -> Result<()>;
        async fn remove_review_comment_reaction(
            &self,
            comment_id: &ReviewCommentId,
            content: ReactionContent,
        ) -> Result<()>;
    }
}

forward_to_client! {
    impl GitHubPullRequestMutationApi {
        async fn mark_pull_request_file_viewed(
            &self,
            pull_request_node_id: &str,
            path: &str,
        ) -> Result<()>;
        async fn unmark_pull_request_file_viewed(
            &self,
            pull_request_node_id: &str,
            path: &str,
        ) -> Result<()>;
        async fn merge_pull_request_stack(
            &self,
            pull_request: &PullRequestRef,
            head_sha: &str,
            action: harbor_domain::StackMergeAction,
        ) -> Result<harbor_domain::StackMergeOutcome>;
        async fn update_pull_request_body(
            &self,
            pull_request_node_id: &str,
            body: &str,
        ) -> Result<()>;
        async fn request_pull_request_reviewer(
            &self,
            pull_request: &PullRequestRef,
            reviewer: &str,
        ) -> Result<()>;
        async fn add_pull_request_assignee(
            &self,
            pull_request: &PullRequestRef,
            assignee: &str,
        ) -> Result<()>;
        async fn add_pull_request_label(
            &self,
            pull_request: &PullRequestRef,
            label: &str,
        ) -> Result<()>;
        async fn remove_pull_request_reviewer(
            &self,
            pull_request: &PullRequestRef,
            reviewer: &str,
        ) -> Result<()>;
        async fn remove_pull_request_assignee(
            &self,
            pull_request: &PullRequestRef,
            assignee: &str,
        ) -> Result<()>;
        async fn remove_pull_request_label(
            &self,
            pull_request: &PullRequestRef,
            label: &str,
        ) -> Result<()>;
        async fn create_pull_request_comment(
            &self,
            pull_request: &PullRequestRef,
            body: &str,
        ) -> Result<()>;
        async fn approve_pull_request(
            &self,
            pull_request: &PullRequestRef,
            head_sha: &str,
            body: Option<&str>,
        ) -> Result<()>;
        async fn request_pull_request_changes(
            &self,
            pull_request: &PullRequestRef,
            body: &str,
        ) -> Result<()>;
        async fn merge_pull_request(
            &self,
            pull_request: &PullRequestRef,
            head_sha: &str,
            method: MergeMethod,
        ) -> Result<()>;
        async fn merge_pull_request_when_ready(
            &self,
            pull_request_node_id: &str,
            head_sha: &str,
        ) -> Result<()>;
        async fn dequeue_pull_request(&self, pull_request_node_id: &str) -> Result<()>;
        async fn set_pull_request_draft(&self, pull_request_node_id: &str, is_draft: bool) -> Result<()>;
    }
}

forward_to_client! {
    impl GitHubNotificationApi {
        async fn list_notifications(
            &self,
            validator: Option<HttpCacheValidator>,
        ) -> Result<ConditionalFetch<Vec<NotificationThread>>>;
        async fn update_notification_thread(
            &self,
            thread_id: &str,
            action: NotificationThreadAction,
        ) -> Result<()>;
        async fn mark_all_notifications_read(&self, last_read_at: DateTime<Utc>) -> Result<()>;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_configuration_clears_cached_user_state() {
        let session = GitHubSession::default();
        session
            .cache_current_user_login(0, "octocat".to_string())
            .expect("cache current user");

        session.configure_gh_cli().expect("configure github cli");

        assert!(session.has_auth());
        assert_eq!(
            session
                .state
                .lock()
                .expect("session state")
                .current_user_login,
            None
        );

        session.clear_auth().expect("clear github auth");
        assert!(!session.has_auth());
    }
    #[test]
    fn delayed_current_user_cannot_repopulate_a_replaced_session() {
        let session = GitHubSession::default();
        session.configure_gh_cli().expect("configure old session");
        let old_generation = session.state.lock().expect("session state").generation;
        session.configure_gh_cli().expect("replace session");
        assert!(matches!(
            session.cache_current_user_login(old_generation, "old-account".into()),
            Err(GitHubError::SessionChanged)
        ));
        assert!(
            session
                .state
                .lock()
                .expect("session state")
                .current_user_login
                .is_none()
        );
    }
    #[test]
    fn request_snapshot_keeps_its_credentials_after_sign_out() {
        let session = GitHubSession::default();
        session.configure_gh_cli().unwrap();
        let request = session.snapshot().unwrap();
        session.clear_auth().unwrap();
        assert!(!session.has_auth());
        assert!(request.has_auth());
        assert!(!session.snapshot().unwrap().has_auth());
    }

    #[test]
    fn poisoned_session_keeps_its_credentials() {
        let session = GitHubSession::default();
        session.configure_gh_cli().unwrap();
        let poisoner = session.clone();
        std::thread::spawn(move || {
            let _guard = poisoner.state.lock().unwrap();
            panic!("poison session lock");
        })
        .join()
        .unwrap_err();

        assert!(session.state.is_poisoned());
        assert!(session.has_auth());
        assert!(session.snapshot().unwrap().has_auth());
        assert!(session.client().is_ok());
    }
}
