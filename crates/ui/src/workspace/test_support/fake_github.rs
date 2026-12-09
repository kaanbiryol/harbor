use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use async_trait::async_trait;
use harbor_domain::{
    CheckRun, DiffFile, MergeMethod, PullRequest, PullRequestComment, PullRequestCommit,
    PullRequestEnrichment, PullRequestMetadataOptions, PullRequestReview, ReactionContent, RepoId,
    ReviewCommentRange, ReviewThread, SubmitPullRequestReviewEvent, Workflow, WorkflowJob,
    WorkflowRun,
    notifications::{NotificationThread, NotificationThreadAction},
    preferences::InboxSections,
};
use harbor_github::{
    ConditionalFetch, GitHubAuthApi, GitHubPullRequestApi, GitHubPullRequestMutationApi,
    GitHubRateLimitStatus, GitHubRepositoryApi, GitHubReviewApi, GitHubReviewMutationApi,
    GitHubWorkflowApi, GitHubWorkflowMutationApi, HttpCacheValidator, OpenPullRequestSections,
    PullRequestCiSource, PullRequestContentSource, PullRequestInboxSource, PullRequestListFilter,
    PullRequestPage, PullRequestPageCursor, RepositoryList, Result, WorkflowRunPage,
};

use super::queues::{FakeQueue, pop_result, push_pending_result, push_result};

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
    light_pull_request_requests: FakeLightPullRequestRequests,
    pull_request_search_requests: FakePullRequestSearchRequests,
    pull_request_page_requests: FakePullRequestPageRequests,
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
    involved_pull_requests: FakeQueue<Vec<PullRequest>>,
    notification_threads: FakeQueue<ConditionalFetch<Vec<NotificationThread>>>,
    review_request_counts: FakeQueue<usize>,
    pull_request_details: FakeQueue<PullRequest>,
    stacks: FakeQueue<harbor_domain::PullRequestStack>,
    stack_merge_results: FakeQueue<harbor_domain::StackMergeOutcome>,
    stack_merge_requests: FakeStackMergeRequests,
    files: FakeQueue<Vec<DiffFile>>,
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
    create_pull_request_comment_results: FakeQueue<()>,
    approve_results: FakeQueue<()>,
    request_changes_results: FakeQueue<()>,
    merge_results: FakeQueue<()>,
    merge_when_ready_results: FakeQueue<()>,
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

    pub(crate) fn pending_current_user(&self) -> futures::channel::oneshot::Sender<Result<String>> {
        push_pending_result(&self.current_user)
    }

    pub(crate) fn signed_out() -> Self {
        let api = Self::default();
        api.signed_out.store(true, Ordering::Relaxed);
        api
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

    pub(crate) fn push_involved_pull_requests(&self, result: Result<Vec<PullRequest>>) {
        push_result(&self.involved_pull_requests, result);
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

    pub(crate) fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .expect("fake GitHub API calls mutex should not be poisoned")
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

#[async_trait]
impl PullRequestInboxSource for FakeGitHubApi {
    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        Vec::new()
    }

    async fn list_repository_pull_request_page(
        &self,
        _repository: &RepoId,
        filter: PullRequestListFilter,
        cursor: Option<PullRequestPageCursor>,
        _page_size: usize,
    ) -> Result<PullRequestPage> {
        self.record_call("list_repository_pull_requests");
        self.pull_request_page_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .push((filter, cursor));
        pop_result(&self.pull_request_pages, "list_repository_pull_requests").await
    }

    async fn search_repository_pull_request_page(
        &self,
        _repository: &RepoId,
        filter: PullRequestListFilter,
        query: &str,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
    ) -> Result<PullRequestPage> {
        self.record_call("search_repository_pull_requests");
        self.pull_request_search_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .push((filter, query.to_string(), cursor, page_size));
        pop_result(
            &self.pull_request_search_pages,
            "search_repository_pull_requests",
        )
        .await
    }

    async fn count_repository_pull_requests(
        &self,
        _repository: &RepoId,
        _filter: PullRequestListFilter,
    ) -> Result<usize> {
        self.record_call("count_repository_pull_requests");
        pop_result(&self.pull_request_counts, "count_repository_pull_requests").await
    }

    async fn list_open_pull_request_sections(
        &self,
        _repository: &RepoId,
        visibility: InboxSections,
        filter_query: &str,
        _page_size: usize,
    ) -> Result<OpenPullRequestSections> {
        self.record_call("list_open_pull_request_sections");
        self.open_inbox_requests
            .lock()
            .expect("fake inbox requests mutex")
            .push((visibility, filter_query.to_string()));
        let mut sections = pop_result(
            &self.open_pull_request_sections,
            "list_open_pull_request_sections",
        )
        .await?;
        if !visibility.review_requests {
            sections.review_requested = page_from_pull_requests(Vec::new());
        }
        if !visibility.authored {
            sections.authored = page_from_pull_requests(Vec::new());
        }
        if !visibility.others {
            sections.others = page_from_pull_requests(Vec::new());
        }
        Ok(sections)
    }

    async fn list_repository_pull_requests_light_page(
        &self,
        _repository: &RepoId,
        _filter: PullRequestListFilter,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
        validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<PullRequestPage>> {
        self.record_call("list_repository_pull_requests_light");
        self.light_pull_request_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .push((cursor, page_size, validator.is_some()));
        pop_result(
            &self.light_pull_request_pages,
            "list_repository_pull_requests_light",
        )
        .await
    }

    async fn enrich_pull_requests_by_node_ids(
        &self,
        _node_ids: &[String],
    ) -> Result<Vec<PullRequestEnrichment>> {
        self.record_call("enrich_pull_requests_by_node_ids");
        pop_result(
            &self.pull_request_enrichments,
            "enrich_pull_requests_by_node_ids",
        )
        .await
    }

    async fn list_involved_pull_requests(&self) -> Result<Vec<PullRequest>> {
        self.record_call("list_involved_pull_requests");
        pop_result(&self.involved_pull_requests, "list_involved_pull_requests").await
    }

    async fn count_review_requests(&self) -> Result<usize> {
        self.record_call("count_review_requests");
        pop_result(&self.review_request_counts, "count_review_requests").await
    }

    // Unqueued checks answer "not modified" so tests that don't care about mentions need no
    // setup and keep their recorded call lists.
    async fn list_notifications(
        &self,
        _validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<Vec<NotificationThread>>> {
        let queued = !self
            .notification_threads
            .lock()
            .expect("fake notification queue")
            .is_empty();
        if !queued {
            return Ok(ConditionalFetch::NotModified { validator: None });
        }
        self.record_call("list_notifications");
        pop_result(&self.notification_threads, "list_notifications").await
    }
}

#[async_trait]
impl PullRequestCiSource for FakeGitHubApi {
    async fn list_check_runs(
        &self,
        _repository: &RepoId,
        _head_sha: &str,
    ) -> Result<Vec<CheckRun>> {
        self.record_call("list_check_runs");
        pop_result(&self.check_runs, "list_check_runs").await
    }

    async fn list_workflow_runs_for_head(
        &self,
        _repository: &RepoId,
        _head_sha: &str,
    ) -> Result<Vec<WorkflowRun>> {
        self.record_call("list_workflow_runs_for_head");
        pop_result(&self.workflow_runs, "list_workflow_runs_for_head").await
    }
}

#[async_trait]
impl PullRequestContentSource for FakeGitHubApi {
    async fn get_pull_request(&self, _repository: &RepoId, _number: u64) -> Result<PullRequest> {
        self.record_call("get_pull_request");
        pop_result(&self.pull_request_details, "get_pull_request").await
    }

    async fn list_pull_request_files(
        &self,
        _repository: &RepoId,
        _number: u64,
    ) -> Result<Vec<DiffFile>> {
        self.record_call("list_pull_request_files");
        pop_result(&self.files, "list_pull_request_files").await
    }

    async fn list_commit_files(&self, _repository: &RepoId, _sha: &str) -> Result<Vec<DiffFile>> {
        self.record_call("list_commit_files");
        pop_result(&self.files, "list_commit_files").await
    }
}

#[async_trait]
impl GitHubAuthApi for FakeGitHubApi {
    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        None
    }

    fn configure_token(&self, _token: String) -> Result<()> {
        self.record_call("configure_token");
        self.signed_out.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn configure_gh_cli(&self) -> Result<()> {
        self.record_call("configure_gh_cli");
        self.signed_out.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn clear_auth(&self) -> Result<()> {
        self.record_call("clear_auth");
        self.signed_out.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn has_auth(&self) -> bool {
        !self.signed_out.load(Ordering::Relaxed)
    }
}

#[async_trait]
impl GitHubRepositoryApi for FakeGitHubApi {
    async fn list_repositories(&self) -> Result<RepositoryList> {
        self.record_call("list_repositories");
        pop_result(&self.repositories, "list_repositories").await
    }

    async fn get_repository(&self, _repository: &RepoId) -> Result<RepoId> {
        self.record_call("get_repository");
        pop_result(&self.repository_lookups, "get_repository").await
    }

    async fn list_pull_request_metadata_options(
        &self,
        _repository: &RepoId,
    ) -> Result<PullRequestMetadataOptions> {
        self.record_call("list_pull_request_metadata_options");
        pop_result(&self.metadata_options, "list_pull_request_metadata_options").await
    }

    async fn current_user(&self) -> Result<String> {
        self.record_call("current_user");
        pop_result(&self.current_user, "current_user").await
    }
}

#[async_trait]
impl GitHubPullRequestApi for FakeGitHubApi {
    async fn get_pull_request_stack(
        &self,
        _repository: &RepoId,
        _number: u64,
    ) -> Result<harbor_domain::PullRequestStack> {
        self.record_call("get_pull_request_stack");
        pop_result(&self.stacks, "get_pull_request_stack").await
    }
    async fn list_pull_request_commits(
        &self,
        _repository: &RepoId,
        _number: u64,
    ) -> Result<Vec<PullRequestCommit>> {
        self.record_call("list_pull_request_commits");
        pop_result(&self.commits, "list_pull_request_commits").await
    }

    async fn mark_pull_request_file_viewed(
        &self,
        _pull_request_node_id: &str,
        _path: &str,
    ) -> Result<()> {
        self.record_call("mark_pull_request_file_viewed");
        pop_result(
            &self.mark_file_viewed_results,
            "mark_pull_request_file_viewed",
        )
        .await
    }

    async fn unmark_pull_request_file_viewed(
        &self,
        _pull_request_node_id: &str,
        _path: &str,
    ) -> Result<()> {
        self.record_call("unmark_pull_request_file_viewed");
        pop_result(
            &self.unmark_file_viewed_results,
            "unmark_pull_request_file_viewed",
        )
        .await
    }
}

#[async_trait]
impl GitHubWorkflowApi for FakeGitHubApi {
    async fn list_workflows(&self, _repository: &RepoId) -> Result<Vec<Workflow>> {
        self.record_call("list_workflows");
        pop_result(&self.workflows, "list_workflows").await
    }

    async fn list_repository_workflow_run_page(
        &self,
        _repository: &RepoId,
        _page: usize,
    ) -> Result<WorkflowRunPage> {
        self.record_call("list_repository_workflow_runs");
        pop_result(
            &self.repository_workflow_runs,
            "list_repository_workflow_runs",
        )
        .await
    }

    async fn list_workflow_run_page_for_workflow(
        &self,
        _repository: &RepoId,
        _workflow_id: u64,
        _page: usize,
    ) -> Result<WorkflowRunPage> {
        self.record_call("list_workflow_runs_for_workflow");
        pop_result(
            &self.workflow_runs_for_workflow,
            "list_workflow_runs_for_workflow",
        )
        .await
    }

    async fn list_workflow_jobs_for_run(
        &self,
        _repository: &RepoId,
        _run_id: u64,
        _attempt: Option<u64>,
    ) -> Result<Vec<WorkflowJob>> {
        self.record_call("list_workflow_jobs_for_run");
        pop_result(&self.workflow_jobs, "list_workflow_jobs_for_run").await
    }

    async fn workflow_run_log(
        &self,
        _repository: &RepoId,
        _run_id: u64,
        _attempt: Option<u64>,
    ) -> Result<String> {
        self.record_call("workflow_run_log");
        pop_result(&self.workflow_logs, "workflow_run_log").await
    }
}

fn workflow_run_page(workflow_runs: Vec<WorkflowRun>) -> WorkflowRunPage {
    WorkflowRunPage {
        total_count: workflow_runs.len(),
        workflow_runs,
        next_page: None,
    }
}

#[async_trait]
impl GitHubReviewApi for FakeGitHubApi {
    async fn list_pull_request_reviews(
        &self,
        _repository: &RepoId,
        _number: u64,
    ) -> Result<Vec<PullRequestReview>> {
        self.record_call("list_pull_request_reviews");
        pop_result(&self.reviews, "list_pull_request_reviews").await
    }

    async fn list_pull_request_comments(
        &self,
        _repository: &RepoId,
        _number: u64,
    ) -> Result<Vec<PullRequestComment>> {
        self.record_call("list_pull_request_comments");
        pop_result(&self.pull_request_comments, "list_pull_request_comments").await
    }

    async fn pull_request_review_comment_count(
        &self,
        _repository: &RepoId,
        _number: u64,
        _review_id: &str,
    ) -> Result<usize> {
        self.record_call("pull_request_review_comment_count");
        pop_result(
            &self.review_comment_counts,
            "pull_request_review_comment_count",
        )
        .await
    }

    async fn list_review_threads(
        &self,
        _repository: &RepoId,
        _number: u64,
        on_page: &(dyn for<'page> Fn(&'page [ReviewThread]) + Sync),
    ) -> Result<Vec<ReviewThread>> {
        self.record_call("list_review_threads");
        let pages = std::mem::take(
            &mut *self
                .review_thread_pages
                .lock()
                .expect("review thread pages mutex should not be poisoned"),
        );
        for page in pages {
            on_page(&page);
        }
        pop_result(&self.review_threads, "list_review_threads").await
    }
}

#[async_trait]
impl GitHubWorkflowMutationApi for FakeGitHubApi {
    async fn dispatch_workflow(
        &self,
        _repository: &RepoId,
        _workflow_id: u64,
        _git_ref: &str,
    ) -> Result<()> {
        self.record_call("dispatch_workflow");
        pop_result(&self.dispatch_workflow_results, "dispatch_workflow").await
    }

    async fn rerun_failed_jobs(&self, _repository: &RepoId, _run_id: u64) -> Result<()> {
        self.record_call("rerun_failed_jobs");
        pop_result(&self.rerun_failed_jobs_results, "rerun_failed_jobs").await
    }
}

#[async_trait]
impl GitHubPullRequestMutationApi for FakeGitHubApi {
    async fn update_notification_thread(
        &self,
        thread_id: &str,
        action: NotificationThreadAction,
    ) -> Result<()> {
        self.record_call(&format!(
            "update_notification_thread:{thread_id}:{action:?}"
        ));
        Ok(())
    }

    async fn mark_all_notifications_read(&self) -> Result<()> {
        self.record_call("mark_all_notifications_read");
        Ok(())
    }

    async fn merge_pull_request_stack(
        &self,
        repository: &RepoId,
        number: u64,
        head_sha: &str,
        action: harbor_domain::StackMergeAction,
    ) -> Result<harbor_domain::StackMergeOutcome> {
        self.record_call("merge_pull_request_stack");
        self.stack_merge_requests
            .lock()
            .expect("stack merge requests mutex should not be poisoned")
            .push((repository.clone(), number, head_sha.to_string(), action));
        pop_result(&self.stack_merge_results, "merge_pull_request_stack").await
    }
    async fn update_pull_request_body(
        &self,
        _pull_request_node_id: &str,
        _body: &str,
    ) -> Result<()> {
        self.record_call("update_pull_request_body");
        pop_result(
            &self.update_pull_request_body_results,
            "update_pull_request_body",
        )
        .await
    }

    async fn request_pull_request_reviewer(
        &self,
        _repository: &RepoId,
        _number: u64,
        _reviewer: &str,
    ) -> Result<()> {
        self.record_call("request_pull_request_reviewer");
        pop_result(
            &self.request_reviewer_results,
            "request_pull_request_reviewer",
        )
        .await
    }

    async fn add_pull_request_assignee(
        &self,
        _repository: &RepoId,
        _number: u64,
        _assignee: &str,
    ) -> Result<()> {
        self.record_call("add_pull_request_assignee");
        pop_result(&self.add_assignee_results, "add_pull_request_assignee").await
    }

    async fn add_pull_request_label(
        &self,
        _repository: &RepoId,
        _number: u64,
        _label: &str,
    ) -> Result<()> {
        self.record_call("add_pull_request_label");
        pop_result(&self.add_label_results, "add_pull_request_label").await
    }

    async fn create_pull_request_comment(
        &self,
        _repository: &RepoId,
        _number: u64,
        _body: &str,
    ) -> Result<()> {
        self.record_call("create_pull_request_comment");
        pop_result(
            &self.create_pull_request_comment_results,
            "create_pull_request_comment",
        )
        .await
    }

    async fn approve_pull_request(
        &self,
        _repository: &RepoId,
        _number: u64,
        _body: Option<&str>,
    ) -> Result<()> {
        self.record_call("approve_pull_request");
        pop_result(&self.approve_results, "approve_pull_request").await
    }

    async fn request_pull_request_changes(
        &self,
        _repository: &RepoId,
        _number: u64,
        _body: &str,
    ) -> Result<()> {
        self.record_call("request_pull_request_changes");
        pop_result(
            &self.request_changes_results,
            "request_pull_request_changes",
        )
        .await
    }

    async fn merge_pull_request(
        &self,
        _repository: &RepoId,
        _number: u64,
        _head_sha: &str,
        _method: MergeMethod,
    ) -> Result<()> {
        self.record_call("merge_pull_request");
        pop_result(&self.merge_results, "merge_pull_request").await
    }

    async fn merge_pull_request_when_ready(
        &self,
        _pull_request_node_id: &str,
        _head_sha: &str,
    ) -> Result<()> {
        self.record_call("merge_pull_request_when_ready");
        pop_result(
            &self.merge_when_ready_results,
            "merge_pull_request_when_ready",
        )
        .await
    }
}

#[async_trait]
impl GitHubReviewMutationApi for FakeGitHubApi {
    async fn submit_pull_request_review(
        &self,
        _pull_request_review_node_id: &str,
        _event: SubmitPullRequestReviewEvent,
        _body: Option<&str>,
    ) -> Result<()> {
        self.record_call("submit_pull_request_review");
        pop_result(&self.submit_review_results, "submit_pull_request_review").await
    }

    async fn create_pull_request_review_comment(
        &self,
        _repository: &RepoId,
        _number: u64,
        _commit_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<()> {
        self.record_call("create_pull_request_review_comment");
        pop_result(
            &self.create_comment_results,
            "create_pull_request_review_comment",
        )
        .await
    }

    async fn start_pull_request_review(
        &self,
        _pull_request_node_id: &str,
        _commit_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<String> {
        self.record_call("start_pull_request_review");
        pop_result(&self.start_review_results, "start_pull_request_review").await
    }

    async fn add_pending_review_thread(
        &self,
        _pull_request_review_node_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<()> {
        self.record_call("add_pending_review_thread");
        pop_result(&self.pending_thread_results, "add_pending_review_thread").await
    }

    async fn add_review_thread_reply(
        &self,
        _thread_id: &str,
        _pull_request_review_node_id: Option<&str>,
        _body: &str,
    ) -> Result<()> {
        self.record_call("add_review_thread_reply");
        pop_result(&self.reply_results, "add_review_thread_reply").await
    }

    async fn resolve_review_thread(&self, _thread_id: &str) -> Result<()> {
        self.record_call("resolve_review_thread");
        pop_result(&self.resolve_thread_results, "resolve_review_thread").await
    }

    async fn unresolve_review_thread(&self, _thread_id: &str) -> Result<()> {
        self.record_call("unresolve_review_thread");
        pop_result(&self.unresolve_thread_results, "unresolve_review_thread").await
    }

    async fn update_review_comment(&self, _comment_id: &str, _body: &str) -> Result<()> {
        self.record_call("update_review_comment");
        pop_result(&self.update_comment_results, "update_review_comment").await
    }

    async fn delete_review_comment(&self, _comment_id: &str) -> Result<()> {
        self.record_call("delete_review_comment");
        pop_result(&self.delete_comment_results, "delete_review_comment").await
    }

    async fn add_review_comment_reaction(
        &self,
        _comment_id: &str,
        _content: ReactionContent,
    ) -> Result<()> {
        self.record_call("add_review_comment_reaction");
        pop_result(&self.add_reaction_results, "add_review_comment_reaction").await
    }

    async fn remove_review_comment_reaction(
        &self,
        _comment_id: &str,
        _content: ReactionContent,
    ) -> Result<()> {
        self.record_call("remove_review_comment_reaction");
        pop_result(
            &self.remove_reaction_results,
            "remove_review_comment_reaction",
        )
        .await
    }
}
