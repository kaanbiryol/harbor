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
use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc};

use crate::{
    ConditionalFetch, GitHubRateLimitStatus, HttpCacheValidator, OpenPullRequestSections,
    PullRequestListFilter, PullRequestPage, PullRequestPageCursor, RepositoryList, Result,
    ViewerPullRequests, WorkflowRunPage,
};

#[async_trait]
pub trait PullRequestInboxSource: Send + Sync {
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

    async fn list_repository_pull_requests_light_page(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
        validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<PullRequestPage>>;

    async fn enrich_pull_requests_by_node_ids(
        &self,
        node_ids: &[String],
    ) -> Result<Vec<PullRequestEnrichment>>;

    /// The current state of the pull requests with these node ids, in any repository.
    async fn list_pull_requests_by_node_ids(&self, node_ids: &[String])
    -> Result<Vec<PullRequest>>;

    /// The viewer's review requests and own open pull requests, across repositories.
    async fn list_viewer_pull_requests(&self) -> Result<ViewerPullRequests>;

    /// The most recently updated pull requests the viewer is involved in, across repositories.
    async fn list_involved_pull_requests(&self) -> Result<Vec<PullRequest>>;

    /// Open pull requests in any repository that request the viewer's review.
    async fn count_review_requests(&self) -> Result<usize>;
}

#[async_trait]
pub trait PullRequestCiSource: Send + Sync {
    async fn list_check_runs(&self, repository: &RepoId, head_sha: &str) -> Result<Vec<CheckRun>>;

    async fn list_workflow_runs_for_head(
        &self,
        repository: &RepoId,
        head_sha: &str,
    ) -> Result<Vec<WorkflowRun>>;
}

#[async_trait]
pub trait PullRequestContentSource: Send + Sync {
    async fn get_pull_request(&self, pull_request: &PullRequestRef) -> Result<PullRequest>;

    async fn list_pull_request_files(&self, pull_request: &PullRequestRef)
    -> Result<Vec<DiffFile>>;

    /// The viewer's viewed state of each changed file, by path.
    async fn list_pull_request_file_viewed_states(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<HashMap<String, FileViewedState>>;

    async fn list_commit_files(&self, repository: &RepoId, sha: &str) -> Result<Vec<DiffFile>>;
}

/// An OAuth device sign-in that GitHub has issued a code for.
pub struct GitHubDeviceSignIn {
    /// The code the user enters at `verification_uri`.
    pub user_code: String,
    pub verification_uri: String,
    /// Resolves with the access token once the user approves the code, or with the reason
    /// GitHub gave up on it.
    pub token: Pin<Box<dyn Future<Output = Result<String>> + Send>>,
}

#[async_trait]
pub trait GitHubAuthApi: Send + Sync {
    /// Pins requests to the current credentials, including across multi-request refreshes.
    /// Implementations with immutable credentials may use the default.
    fn snapshot(&self) -> Option<Arc<dyn GitHubApi>> {
        None
    }
    /// Checks that the GitHub CLI is installed and signed in.
    async fn gh_cli_preflight(&self) -> Result<()>;
    /// Asks GitHub for a device code to sign in with.
    async fn start_device_sign_in(&self, client_id: String) -> Result<GitHubDeviceSignIn>;
    /// Builds the token client, which takes long enough to keep off the UI thread.
    fn configure_token(&self, token: String) -> Result<()>;
    fn configure_gh_cli(&self) -> Result<()>;
    fn clear_auth(&self) -> Result<()>;
    fn has_auth(&self) -> bool;
    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus>;
    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus>;
}

pub trait GitHubApi:
    GitHubAuthApi
    + GitHubNotificationApi
    + GitHubPullRequestApi
    + GitHubPullRequestMutationApi
    + GitHubRepositoryApi
    + GitHubReviewApi
    + GitHubReviewMutationApi
    + GitHubWorkflowApi
    + GitHubWorkflowMutationApi
    + PullRequestCiSource
    + PullRequestContentSource
    + PullRequestInboxSource
{
}

impl<T> GitHubApi for T where
    T: GitHubAuthApi
        + GitHubNotificationApi
        + GitHubPullRequestApi
        + GitHubPullRequestMutationApi
        + GitHubRepositoryApi
        + GitHubReviewApi
        + GitHubReviewMutationApi
        + GitHubWorkflowApi
        + GitHubWorkflowMutationApi
        + PullRequestCiSource
        + PullRequestContentSource
        + PullRequestInboxSource
{
}

#[async_trait]
pub trait GitHubRepositoryApi: Send + Sync {
    async fn list_repositories(&self) -> Result<RepositoryList>;
    async fn get_repository(&self, repository: &RepoId) -> Result<RepoId>;
    async fn list_pull_request_metadata_options(
        &self,
        repository: &RepoId,
    ) -> Result<PullRequestMetadataOptions>;
    async fn current_user(&self) -> Result<String>;
}

#[async_trait]
pub trait GitHubPullRequestApi: Send + Sync {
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

#[async_trait]
pub trait GitHubPullRequestMutationApi: Send + Sync {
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
    async fn update_pull_request_body(&self, pull_request_node_id: &str, body: &str) -> Result<()>;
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
    /// Approves the pull request at `head_sha`, the commit the reviewer saw, so a newer
    /// push is not approved unseen.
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
    async fn set_pull_request_draft(
        &self,
        pull_request_node_id: &str,
        is_draft: bool,
    ) -> Result<()>;
}

#[async_trait]
pub trait GitHubNotificationApi: Send + Sync {
    /// The most recent threads in the viewer's notification inbox, read ones included.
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

#[async_trait]
pub trait GitHubWorkflowApi: Send + Sync {
    async fn list_workflows(&self, repository: &RepoId) -> Result<Vec<Workflow>>;
    async fn list_repository_workflow_run_page(
        &self,
        repository: &RepoId,
        page: usize,
    ) -> Result<WorkflowRunPage>;
    async fn list_workflow_run_page_for_workflow(
        &self,
        repository: &RepoId,
        workflow_id: u64,
        page: usize,
    ) -> Result<WorkflowRunPage>;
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

#[async_trait]
pub trait GitHubWorkflowMutationApi: Send + Sync {
    async fn dispatch_workflow(
        &self,
        repository: &RepoId,
        workflow_id: u64,
        git_ref: &str,
    ) -> Result<()>;
    async fn rerun_failed_jobs(&self, repository: &RepoId, run_id: u64) -> Result<()>;
}

#[async_trait]
pub trait GitHubReviewApi: Send + Sync {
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
    /// `on_page` receives the threads loaded so far after each page except the last.
    // The explicit `for<'page>` stops async_trait from tying the slice to a named lifetime.
    async fn list_review_threads(
        &self,
        pull_request: &PullRequestRef,
        on_page: &(dyn for<'page> Fn(&'page [ReviewThread]) + Sync),
    ) -> Result<Vec<ReviewThread>>;
}

#[async_trait]
pub trait GitHubReviewMutationApi: Send + Sync {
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
