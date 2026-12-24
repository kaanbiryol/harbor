use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use async_trait::async_trait;
use harbor_domain::{
    CheckRun, DiffFile, FileViewedState, MergeMethod, PullRequest, PullRequestComment,
    PullRequestCommit, PullRequestEnrichment, PullRequestMetadataOptions, PullRequestRef,
    PullRequestReview, ReactionContent, RepoId, ReviewCommentId, ReviewCommentRange, ReviewThread,
    ReviewThreadId, SubmitPullRequestReviewEvent, Workflow, WorkflowJob, WorkflowRun,
    notifications::{NotificationThread, NotificationThreadAction},
    preferences::InboxSections,
};
use harbor_github::{
    ConditionalFetch, GitHubAuthApi, GitHubDeviceSignIn, GitHubError, GitHubNotificationApi,
    GitHubPullRequestApi, GitHubPullRequestMutationApi, GitHubRateLimitStatus, GitHubRepositoryApi,
    GitHubReviewApi, GitHubReviewMutationApi, GitHubWorkflowApi, GitHubWorkflowMutationApi,
    HttpCacheValidator, OpenPullRequestSections, PullRequestCiSource, PullRequestContentSource,
    PullRequestInboxSource, PullRequestListFilter, PullRequestPage, PullRequestPageCursor,
    RepositoryList, Result, ViewerPullRequest, ViewerPullRequests, WorkflowRunPage,
};

use super::queues::{FakeQueue, pop_result, push_pending_result, push_result};

mod inbox;
mod pull_request;
mod reviews;
mod workflows;

type FakeStackMergeRequest = (RepoId, u64, String, harbor_domain::StackMergeAction);
type FakeStackMergeRequests = Arc<Mutex<Vec<FakeStackMergeRequest>>>;

type FakeLightPullRequestRequest = (Option<PullRequestPageCursor>, usize, bool);
type FakeLightPullRequestRequests = Arc<Mutex<Vec<FakeLightPullRequestRequest>>>;
type FakePullRequestSearchRequest = (
    PullRequestListFilter,
    String,
    Option<PullRequestPageCursor>,
    usize,
);
type FakePullRequestSearchRequests = Arc<Mutex<Vec<FakePullRequestSearchRequest>>>;
type FakePullRequestPageRequests =
    Arc<Mutex<Vec<(PullRequestListFilter, Option<PullRequestPageCursor>)>>>;

#[derive(Clone, Default)]
pub(crate) struct FakeGitHubApi {
    signed_out: Arc<AtomicBool>,
    calls: Arc<Mutex<Vec<String>>>,
    mutations: Arc<Mutex<Vec<String>>>,
    light_pull_request_requests: FakeLightPullRequestRequests,
    pull_request_search_requests: FakePullRequestSearchRequests,
    pull_request_page_requests: FakePullRequestPageRequests,
    gh_cli_preflight_results: FakeQueue<()>,
    device_sign_ins: FakeQueue<GitHubDeviceSignIn>,
    repositories: FakeQueue<RepositoryList>,
    repository_lookups: FakeQueue<RepoId>,
    metadata_options: FakeQueue<PullRequestMetadataOptions>,
    pull_request_pages: FakeQueue<PullRequestPage>,
    pull_request_search_pages: FakeQueue<PullRequestPage>,
    pull_request_counts: FakeQueue<usize>,
    light_pull_request_pages: FakeQueue<ConditionalFetch<PullRequestPage>>,
    open_pull_request_sections: FakeQueue<OpenPullRequestSections>,
    open_inbox_requests: Arc<Mutex<Vec<(InboxSections, String)>>>,
    pull_request_enrichments: FakeQueue<Vec<PullRequestEnrichment>>,
    viewer_pull_requests: FakeQueue<ViewerPullRequests>,
    pull_requests_by_node_id: FakeQueue<Vec<PullRequest>>,
    involved_pull_requests: FakeQueue<Vec<PullRequest>>,
    notification_threads: FakeQueue<ConditionalFetch<Vec<NotificationThread>>>,
    review_request_counts: FakeQueue<usize>,
    pull_request_details: FakeQueue<PullRequest>,
    stacks: FakeQueue<harbor_domain::PullRequestStack>,
    stack_merge_results: FakeQueue<harbor_domain::StackMergeOutcome>,
    stack_merge_requests: FakeStackMergeRequests,
    files: FakeQueue<Vec<DiffFile>>,
    file_viewed_states: FakeQueue<HashMap<String, FileViewedState>>,
    commits: FakeQueue<Vec<PullRequestCommit>>,
    mark_file_viewed_results: FakeQueue<()>,
    unmark_file_viewed_results: FakeQueue<()>,
    check_runs: FakeQueue<Vec<CheckRun>>,
    workflows: FakeQueue<Vec<Workflow>>,
    repository_workflow_runs: FakeQueue<WorkflowRunPage>,
    workflow_runs_for_workflow: FakeQueue<WorkflowRunPage>,
    workflow_runs: FakeQueue<Vec<WorkflowRun>>,
    workflow_jobs: FakeQueue<Vec<WorkflowJob>>,
    workflow_logs: FakeQueue<String>,
    current_user: FakeQueue<String>,
    reviews: FakeQueue<Vec<PullRequestReview>>,
    pull_request_comments: FakeQueue<Vec<PullRequestComment>>,
    review_comment_counts: FakeQueue<usize>,
    review_threads: FakeQueue<Vec<ReviewThread>>,
    review_thread_pages: Arc<Mutex<Vec<Vec<ReviewThread>>>>,
    dispatch_workflow_results: FakeQueue<()>,
    rerun_failed_jobs_results: FakeQueue<()>,
    update_pull_request_body_results: FakeQueue<()>,
    request_reviewer_results: FakeQueue<()>,
    add_assignee_results: FakeQueue<()>,
    add_label_results: FakeQueue<()>,
    remove_reviewer_results: FakeQueue<()>,
    remove_assignee_results: FakeQueue<()>,
    remove_label_results: FakeQueue<()>,
    create_pull_request_comment_results: FakeQueue<()>,
    approve_results: FakeQueue<()>,
    request_changes_results: FakeQueue<()>,
    merge_results: FakeQueue<()>,
    merge_when_ready_results: FakeQueue<()>,
    dequeue_results: FakeQueue<()>,
    set_draft_results: FakeQueue<()>,
    submit_review_results: FakeQueue<()>,
    create_comment_results: FakeQueue<()>,
    start_review_results: FakeQueue<String>,
    pending_thread_results: FakeQueue<()>,
    reply_results: FakeQueue<()>,
    resolve_thread_results: FakeQueue<()>,
    unresolve_thread_results: FakeQueue<()>,
    update_comment_results: FakeQueue<()>,
    delete_comment_results: FakeQueue<()>,
    add_reaction_results: FakeQueue<()>,
    remove_reaction_results: FakeQueue<()>,
}

impl FakeGitHubApi {
    pub(crate) fn push_gh_cli_preflight(&self, result: Result<()>) {
        push_result(&self.gh_cli_preflight_results, result);
    }

    /// Scripts a device sign-in that shows `user_code`. The returned sender approves it with a
    /// token or rejects it.
    pub(crate) fn push_device_sign_in(
        &self,
        user_code: &str,
    ) -> futures::channel::oneshot::Sender<Result<String>> {
        let (sender, receiver) = futures::channel::oneshot::channel();
        push_result(
            &self.device_sign_ins,
            Ok(GitHubDeviceSignIn {
                user_code: user_code.to_string(),
                verification_uri: "https://github.com/login/device".to_string(),
                token: Box::pin(async move {
                    receiver
                        .await
                        .map_err(|error| GitHubError::Transport(error.to_string()))?
                }),
            }),
        );
        sender
    }

    pub(crate) fn pending_workflow_logs(
        &self,
    ) -> futures::channel::oneshot::Sender<Result<String>> {
        push_pending_result(&self.workflow_logs)
    }

    pub(crate) fn pending_detail(&self) -> futures::channel::oneshot::Sender<Result<PullRequest>> {
        push_pending_result(&self.pull_request_details)
    }

    pub(crate) fn push_stack(&self, result: Result<harbor_domain::PullRequestStack>) {
        push_result(&self.stacks, result);
    }

    pub(crate) fn push_stack_merge(&self, result: Result<harbor_domain::StackMergeOutcome>) {
        push_result(&self.stack_merge_results, result);
    }

    pub(crate) fn pending_stack(
        &self,
    ) -> futures::channel::oneshot::Sender<Result<harbor_domain::PullRequestStack>> {
        push_pending_result(&self.stacks)
    }

    pub(crate) fn pending_files(&self) -> futures::channel::oneshot::Sender<Result<Vec<DiffFile>>> {
        push_pending_result(&self.files)
    }

    pub(crate) fn pending_add_reaction(&self) -> futures::channel::oneshot::Sender<Result<()>> {
        push_pending_result(&self.add_reaction_results)
    }

    pub(crate) fn push_add_reaction(&self, result: Result<()>) {
        push_result(&self.add_reaction_results, result);
    }

    pub(crate) fn push_remove_reaction(&self, result: Result<()>) {
        push_result(&self.remove_reaction_results, result);
    }

    pub(crate) fn pending_current_user(&self) -> futures::channel::oneshot::Sender<Result<String>> {
        push_pending_result(&self.current_user)
    }

    pub(crate) fn signed_out() -> Self {
        let api = Self::default();
        api.signed_out.store(true, Ordering::Relaxed);
        api
    }

    pub(crate) fn push_repositories(&self, result: Result<RepositoryList>) {
        push_result(&self.repositories, result);
    }

    pub(crate) fn push_repository_lookup(&self, result: Result<RepoId>) {
        push_result(&self.repository_lookups, result);
    }

    pub(crate) fn push_light_pull_requests(
        &self,
        result: Result<ConditionalFetch<Vec<PullRequest>>>,
    ) {
        let result = result.map(|fetch| match fetch {
            ConditionalFetch::Modified { value, validator } => ConditionalFetch::Modified {
                value: page_from_pull_requests(value),
                validator,
            },
            ConditionalFetch::NotModified { validator } => {
                ConditionalFetch::NotModified { validator }
            }
        });
        push_result(&self.light_pull_request_pages, result);
    }

    pub(crate) fn push_light_pull_request_page(
        &self,
        result: Result<ConditionalFetch<PullRequestPage>>,
    ) {
        push_result(&self.light_pull_request_pages, result);
    }

    pub(crate) fn push_pull_request_page(&self, result: Result<PullRequestPage>) {
        push_result(&self.pull_request_pages, result);
    }

    pub(crate) fn push_pending_pull_request_page(
        &self,
    ) -> futures::channel::oneshot::Sender<Result<PullRequestPage>> {
        push_pending_result(&self.pull_request_pages)
    }

    pub(crate) fn pull_request_page_requests(
        &self,
    ) -> Vec<(PullRequestListFilter, Option<PullRequestPageCursor>)> {
        self.pull_request_page_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .clone()
    }

    pub(crate) fn push_open_pull_request_sections(&self, result: Result<OpenPullRequestSections>) {
        push_result(&self.open_pull_request_sections, result);
    }

    pub(crate) fn pending_open_pull_request_sections(
        &self,
    ) -> futures::channel::oneshot::Sender<Result<OpenPullRequestSections>> {
        push_pending_result(&self.open_pull_request_sections)
    }

    pub(crate) fn open_inbox_requests(&self) -> Vec<(InboxSections, String)> {
        self.open_inbox_requests
            .lock()
            .expect("fake inbox requests mutex")
            .clone()
    }

    /// All open rows where none request the viewer's review or are theirs.
    pub(crate) fn push_open_pull_requests(&self, result: Result<Vec<PullRequest>>) {
        self.push_open_pull_request_sections(result.map(|pull_requests| OpenPullRequestSections {
            review_requested: page_from_pull_requests(Vec::new()),
            authored: page_from_pull_requests(Vec::new()),
            others: page_from_pull_requests(pull_requests),
        }));
    }

    pub(crate) fn push_pull_request_count(&self, result: Result<usize>) {
        push_result(&self.pull_request_counts, result);
    }

    pub(crate) fn push_pull_request_search_page(&self, result: Result<PullRequestPage>) {
        push_result(&self.pull_request_search_pages, result);
    }

    pub(crate) fn push_review_request_count(&self, result: Result<usize>) {
        push_result(&self.review_request_counts, result);
    }

    pub(crate) fn push_notification_threads(
        &self,
        result: Result<ConditionalFetch<Vec<NotificationThread>>>,
    ) {
        push_result(&self.notification_threads, result);
    }

    /// The viewer's review requests and own pull requests, across repositories.
    pub(crate) fn push_viewer_pull_requests(
        &self,
        result: Result<(Vec<PullRequest>, Vec<PullRequest>)>,
    ) {
        let list = |pull_requests: Vec<PullRequest>| {
            pull_requests
                .into_iter()
                .map(|pull_request| ViewerPullRequest {
                    waiting_since: pull_request.updated_at,
                    pull_request,
                })
                .collect()
        };
        push_result(
            &self.viewer_pull_requests,
            result.map(|(review_requested, authored)| ViewerPullRequests {
                review_requested: list(review_requested),
                authored: list(authored),
            }),
        );
    }

    pub(crate) fn push_involved_pull_requests(&self, result: Result<Vec<PullRequest>>) {
        push_result(&self.involved_pull_requests, result);
    }

    pub(crate) fn push_pull_requests_by_node_ids(&self, result: Result<Vec<PullRequest>>) {
        push_result(&self.pull_requests_by_node_id, result);
    }

    pub(crate) fn push_pull_request_enrichments(&self, result: Result<Vec<PullRequestEnrichment>>) {
        push_result(&self.pull_request_enrichments, result);
    }

    pub(crate) fn push_pull_request_detail(&self, result: Result<PullRequest>) {
        push_result(&self.pull_request_details, result);
    }

    pub(crate) fn push_files(&self, result: Result<Vec<DiffFile>>) {
        push_result(&self.files, result);
    }

    pub(crate) fn pending_file_viewed_states(
        &self,
    ) -> futures::channel::oneshot::Sender<Result<HashMap<String, FileViewedState>>> {
        push_pending_result(&self.file_viewed_states)
    }

    pub(crate) fn push_mark_file_viewed(&self, result: Result<()>) {
        push_result(&self.mark_file_viewed_results, result);
    }

    pub(crate) fn push_unmark_file_viewed(&self, result: Result<()>) {
        push_result(&self.unmark_file_viewed_results, result);
    }

    pub(crate) fn push_check_runs(&self, result: Result<Vec<CheckRun>>) {
        push_result(&self.check_runs, result);
    }

    pub(crate) fn push_workflow_runs(&self, result: Result<Vec<WorkflowRun>>) {
        push_result(&self.workflow_runs, result);
    }

    pub(crate) fn push_workflow_jobs(&self, result: Result<Vec<WorkflowJob>>) {
        push_result(&self.workflow_jobs, result);
    }

    pub(crate) fn push_workflow_logs(&self, result: Result<String>) {
        push_result(&self.workflow_logs, result);
    }

    pub(crate) fn push_workflows(&self, result: Result<Vec<Workflow>>) {
        push_result(&self.workflows, result);
    }

    pub(crate) fn push_repository_workflow_runs(&self, result: Result<Vec<WorkflowRun>>) {
        push_result(
            &self.repository_workflow_runs,
            result.map(workflow_run_page),
        );
    }

    pub(crate) fn push_workflow_runs_for_workflow(&self, result: Result<Vec<WorkflowRun>>) {
        push_result(
            &self.workflow_runs_for_workflow,
            result.map(workflow_run_page),
        );
    }

    pub(crate) fn push_repository_workflow_run_page(&self, result: Result<WorkflowRunPage>) {
        push_result(&self.repository_workflow_runs, result);
    }

    pub(crate) fn push_current_user(&self, result: Result<String>) {
        push_result(&self.current_user, result);
    }

    pub(crate) fn push_reviews(&self, result: Result<Vec<PullRequestReview>>) {
        push_result(&self.reviews, result);
    }

    pub(crate) fn push_pull_request_comments(&self, result: Result<Vec<PullRequestComment>>) {
        push_result(&self.pull_request_comments, result);
    }

    pub(crate) fn push_review_threads(&self, result: Result<Vec<ReviewThread>>) {
        push_result(&self.review_threads, result);
    }

    /// Queues a partial page that `list_review_threads` reports before its result.
    pub(crate) fn push_review_thread_page(&self, threads: Vec<ReviewThread>) {
        self.review_thread_pages
            .lock()
            .expect("review thread pages mutex should not be poisoned")
            .push(threads);
    }

    pub(crate) fn pending_review_threads(
        &self,
    ) -> futures::channel::oneshot::Sender<Result<Vec<ReviewThread>>> {
        push_pending_result(&self.review_threads)
    }

    pub(crate) fn push_dispatch_workflow(&self, result: Result<()>) {
        push_result(&self.dispatch_workflow_results, result);
    }

    pub(crate) fn push_approve_pull_request(&self, result: Result<()>) {
        push_result(&self.approve_results, result);
    }

    pub(crate) fn push_merge_pull_request_when_ready(&self, result: Result<()>) {
        push_result(&self.merge_when_ready_results, result);
    }

    pub(crate) fn push_dequeue_pull_request(&self, result: Result<()>) {
        push_result(&self.dequeue_results, result);
    }

    pub(crate) fn pending_set_pull_request_draft(
        &self,
    ) -> futures::channel::oneshot::Sender<Result<()>> {
        push_pending_result(&self.set_draft_results)
    }

    pub(crate) fn push_request_pull_request_reviewer(&self, result: Result<()>) {
        push_result(&self.request_reviewer_results, result);
    }

    pub(crate) fn push_update_pull_request_body(&self, result: Result<()>) {
        push_result(&self.update_pull_request_body_results, result);
    }

    pub(crate) fn push_pull_request_metadata_options(
        &self,
        result: Result<PullRequestMetadataOptions>,
    ) {
        push_result(&self.metadata_options, result);
    }

    pub(crate) fn push_add_pull_request_assignee(&self, result: Result<()>) {
        push_result(&self.add_assignee_results, result);
    }

    pub(crate) fn push_add_pull_request_label(&self, result: Result<()>) {
        push_result(&self.add_label_results, result);
    }

    pub(crate) fn push_remove_pull_request_reviewer(&self, result: Result<()>) {
        push_result(&self.remove_reviewer_results, result);
    }

    pub(crate) fn push_remove_pull_request_assignee(&self, result: Result<()>) {
        push_result(&self.remove_assignee_results, result);
    }

    pub(crate) fn push_remove_pull_request_label(&self, result: Result<()>) {
        push_result(&self.remove_label_results, result);
    }

    pub(crate) fn push_create_pull_request_comment(&self, result: Result<()>) {
        push_result(&self.create_pull_request_comment_results, result);
    }

    pub(crate) fn stack_merge_requests(&self) -> Vec<FakeStackMergeRequest> {
        self.stack_merge_requests
            .lock()
            .expect("stack merge requests mutex should not be poisoned")
            .clone()
    }

    pub(crate) fn push_resolve_review_thread(&self, result: Result<()>) {
        push_result(&self.resolve_thread_results, result);
    }

    pub(crate) fn push_unresolve_review_thread(&self, result: Result<()>) {
        push_result(&self.unresolve_thread_results, result);
    }

    pub(crate) fn push_add_review_thread_reply(&self, result: Result<()>) {
        push_result(&self.reply_results, result);
    }

    pub(crate) fn push_create_pull_request_review_comment(&self, result: Result<()>) {
        push_result(&self.create_comment_results, result);
    }

    pub(crate) fn push_start_pull_request_review(&self, result: Result<String>) {
        push_result(&self.start_review_results, result);
    }

    pub(crate) fn push_add_pending_review_thread(&self, result: Result<()>) {
        push_result(&self.pending_thread_results, result);
    }

    pub(crate) fn push_submit_pull_request_review(&self, result: Result<()>) {
        push_result(&self.submit_review_results, result);
    }

    pub(crate) fn push_update_review_comment(&self, result: Result<()>) {
        push_result(&self.update_comment_results, result);
    }

    pub(crate) fn pending_update_review_comment(
        &self,
    ) -> futures::channel::oneshot::Sender<Result<()>> {
        push_pending_result(&self.update_comment_results)
    }

    pub(crate) fn push_delete_review_comment(&self, result: Result<()>) {
        push_result(&self.delete_comment_results, result);
    }

    pub(crate) fn push_merge_pull_request(&self, result: Result<()>) {
        push_result(&self.merge_results, result);
    }

    pub(crate) fn push_request_pull_request_changes(&self, result: Result<()>) {
        push_result(&self.request_changes_results, result);
    }

    pub(crate) fn push_rerun_failed_jobs(&self, result: Result<()>) {
        push_result(&self.rerun_failed_jobs_results, result);
    }

    pub(crate) fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .expect("fake GitHub API calls mutex should not be poisoned")
            .clone()
    }

    /// What each mutation was sent, as `name(arguments)`, in the order they were made.
    pub(crate) fn mutations(&self) -> Vec<String> {
        self.mutations
            .lock()
            .expect("fake GitHub API mutations mutex should not be poisoned")
            .clone()
    }

    pub(crate) fn light_pull_request_requests(&self) -> Vec<FakeLightPullRequestRequest> {
        self.light_pull_request_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .clone()
    }

    pub(crate) fn pull_request_search_requests(&self) -> Vec<FakePullRequestSearchRequest> {
        self.pull_request_search_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .clone()
    }

    async fn respond<T>(&self, queue: &FakeQueue<T>, name: &str) -> Result<T> {
        self.record_call(name);
        pop_result(queue, name).await
    }

    fn record_mutation(&self, name: &str, arguments: impl std::fmt::Debug) {
        self.mutations
            .lock()
            .expect("fake GitHub API mutations mutex should not be poisoned")
            .push(format!("{name}{arguments:?}"));
    }

    fn record_call(&self, name: &str) {
        self.calls
            .lock()
            .expect("fake GitHub API calls mutex should not be poisoned")
            .push(name.to_string());
    }
}

fn page_from_pull_requests(pull_requests: Vec<PullRequest>) -> PullRequestPage {
    PullRequestPage {
        total_count: Some(pull_requests.len()),
        next_cursor: None,
        pull_requests,
    }
}

fn workflow_run_page(workflow_runs: Vec<WorkflowRun>) -> WorkflowRunPage {
    WorkflowRunPage {
        total_count: workflow_runs.len(),
        workflow_runs,
        next_page: None,
    }
}
