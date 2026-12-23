//! `HARBOR_DEMO=1` runs Harbor against made-up GitHub data in a throwaway database, so every
//! pull request state can be shown, for screenshots and demos, without an account.

mod data;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use harbor_domain::{
    CheckRun, DiffFile, FileViewedState, MergeMethod, MergeState, PullRequest, PullRequestComment,
    PullRequestCommit, PullRequestEnrichment, PullRequestMetadataOptions, PullRequestRef,
    PullRequestReview, PullRequestStack, PullRequestState, ReactionContent, RepoId,
    ReviewCommentId, ReviewCommentRange, ReviewDecision, ReviewThread, ReviewThreadId,
    StackMergeAction, StackMergeOutcome, SubmitPullRequestReviewEvent, Workflow, WorkflowJob,
    WorkflowRun,
    notifications::{NotificationThread, NotificationThreadAction},
    preferences::{GitHubAuthSource, InboxSections},
};
use harbor_github::{
    ConditionalFetch, GitHubAuthApi, GitHubDeviceSignIn, GitHubError, GitHubNotificationApi,
    GitHubPullRequestApi, GitHubPullRequestMutationApi, GitHubRateLimitStatus, GitHubRepositoryApi,
    GitHubReviewApi, GitHubReviewMutationApi, GitHubWorkflowApi, GitHubWorkflowMutationApi,
    HttpCacheValidator, OpenPullRequestSections, PullRequestCiSource, PullRequestContentSource,
    PullRequestInboxSource, PullRequestListFilter, PullRequestPage, PullRequestPageCursor,
    RepositoryList, Result, ViewerPullRequest, ViewerPullRequests, WorkflowRunPage,
};
use harbor_storage::{SqliteStore, StorageConfig};
use std::{collections::HashMap, io, path::PathBuf};

use data::{DemoData, DemoPullRequest};

/// The bundled illustration for each demo person: DiceBear's Notionists style, which is CC0.
pub(crate) fn avatar_path(login: &str) -> Option<String> {
    data::PEOPLE
        .contains(&login)
        .then(|| format!("demo/avatars/{login}.png"))
}

pub(crate) fn enabled() -> bool {
    std::env::var_os("HARBOR_DEMO").is_some_and(|value| !value.is_empty() && value != "0")
}

/// Opens a fresh database signed in to the demo account with the demo repository selected,
/// leaving the real cache and settings untouched.
pub(crate) async fn open_storage() -> harbor_storage::Result<SqliteStore> {
    let database_path = std::env::temp_dir().join("harbor-demo.sqlite");
    for suffix in ["", "-wal", "-shm"] {
        let mut path = database_path.clone().into_os_string();
        path.push(suffix);
        remove_if_present(PathBuf::from(path));
    }

    let store = SqliteStore::connect(StorageConfig { database_path }).await?;
    store
        .save_github_auth_source(GitHubAuthSource::GhCli)
        .await?;
    for repository in data::pinned_repositories() {
        store.set_repository_pinned(&repository, true).await?;
    }
    store.record_repository(&data::repository()).await?;
    Ok(store)
}

fn remove_if_present(path: PathBuf) {
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "failed to clear demo database")
        }
    }
}

/// Answers every read from [`DemoData`] and accepts every change without keeping it.
pub(crate) struct DemoGitHubApi {
    data: DemoData,
}

impl DemoGitHubApi {
    pub(crate) fn new() -> Self {
        Self {
            data: DemoData::new(Utc::now()),
        }
    }

    fn find(&self, number: u64) -> Result<&DemoPullRequest> {
        self.data
            .pull_requests
            .iter()
            .find(|demo| demo.pull_request.number == number)
            .ok_or_else(|| GitHubError::Http {
                status: 404,
                message: format!("pull request #{number} is not in the demo data"),
            })
    }

    fn page(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
        query: Option<&str>,
    ) -> PullRequestPage {
        if *repository != data::repository() {
            return PullRequestPage::default();
        }
        let words = query
            .unwrap_or_default()
            .split_whitespace()
            .filter(|word| !word.contains(':'))
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        let pull_requests = self
            .data
            .pull_requests
            .iter()
            .map(|demo| &demo.pull_request)
            .filter(|pull_request| self.matches(pull_request, filter))
            .filter(|pull_request| {
                let title = pull_request.title.to_lowercase();
                words.iter().all(|word| title.contains(word.as_str()))
            })
            .cloned()
            .collect::<Vec<_>>();
        PullRequestPage {
            total_count: Some(pull_requests.len()),
            pull_requests,
            next_cursor: None,
        }
    }

    fn matches(&self, pull_request: &PullRequest, filter: PullRequestListFilter) -> bool {
        let open = pull_request.state == PullRequestState::Open;
        let authored = pull_request.author == data::VIEWER;
        let review_requested = self.requests_viewer(pull_request);
        match filter {
            PullRequestListFilter::Open => open,
            PullRequestListFilter::OpenOthers => open && !authored && !review_requested,
            PullRequestListFilter::Closed => !open,
            PullRequestListFilter::NeedsReview => open && review_requested,
            PullRequestListFilter::Authored => open && authored,
            PullRequestListFilter::Drafts => open && pull_request.is_draft,
            PullRequestListFilter::AuthoredFailingChecks => {
                open && authored && pull_request.checks_summary.failed > 0
            }
            PullRequestListFilter::AuthoredReadyToMerge => {
                open && authored
                    && !pull_request.is_draft
                    && pull_request.review_decision == Some(ReviewDecision::Approved)
                    && pull_request.merge_state == Some(MergeState::Clean)
            }
        }
    }

    fn requests_viewer(&self, pull_request: &PullRequest) -> bool {
        pull_request
            .requested_reviewers
            .iter()
            .any(|person| person.login == data::VIEWER)
    }

    fn by_head(&self, head_sha: &str) -> Option<&DemoPullRequest> {
        self.data
            .pull_requests
            .iter()
            .find(|demo| demo.pull_request.head_sha == head_sha)
    }

    fn run(&self, run_id: u64) -> Option<&WorkflowRun> {
        self.data.workflow_runs.iter().find(|run| run.id == run_id)
    }

    fn run_page(&self, workflow_id: Option<u64>, page: usize) -> WorkflowRunPage {
        let workflow_runs = self
            .data
            .workflow_runs
            .iter()
            .filter(|run| workflow_id.is_none_or(|id| run.workflow_id == Some(id)))
            .cloned()
            .collect::<Vec<_>>();
        WorkflowRunPage {
            total_count: workflow_runs.len(),
            workflow_runs: if page <= 1 { workflow_runs } else { Vec::new() },
            next_page: None,
        }
    }
}

#[async_trait]
impl GitHubAuthApi for DemoGitHubApi {
    async fn gh_cli_preflight(&self) -> Result<()> {
        Ok(())
    }

    async fn start_device_sign_in(&self, _client_id: String) -> Result<GitHubDeviceSignIn> {
        Err(GitHubError::Transport(
            "sign-in is not available in demo mode".to_string(),
        ))
    }

    fn configure_token(&self, _token: String) -> Result<()> {
        Ok(())
    }

    fn configure_gh_cli(&self) -> Result<()> {
        Ok(())
    }

    fn clear_auth(&self) -> Result<()> {
        Ok(())
    }

    fn has_auth(&self) -> bool {
        true
    }

    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        None
    }

    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        Vec::new()
    }
}

#[async_trait]
impl PullRequestInboxSource for DemoGitHubApi {
    async fn list_repository_pull_request_page(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
        _cursor: Option<PullRequestPageCursor>,
        _page_size: usize,
    ) -> Result<PullRequestPage> {
        Ok(self.page(repository, filter, None))
    }

    async fn search_repository_pull_request_page(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
        query: &str,
        _cursor: Option<PullRequestPageCursor>,
        _page_size: usize,
    ) -> Result<PullRequestPage> {
        Ok(self.page(repository, filter, Some(query)))
    }

    async fn count_repository_pull_requests(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
    ) -> Result<usize> {
        Ok(self.page(repository, filter, None).pull_requests.len())
    }

    async fn list_open_pull_request_sections(
        &self,
        repository: &RepoId,
        sections: InboxSections,
        filter_query: &str,
        _page_size: usize,
    ) -> Result<OpenPullRequestSections> {
        let section = |enabled: bool, filter| {
            if enabled {
                self.page(repository, filter, Some(filter_query))
            } else {
                PullRequestPage::default()
            }
        };
        Ok(OpenPullRequestSections {
            review_requested: section(sections.review_requests, PullRequestListFilter::NeedsReview),
            authored: section(sections.authored, PullRequestListFilter::Authored),
            others: section(sections.others, PullRequestListFilter::OpenOthers),
        })
    }

    async fn list_repository_pull_requests_light_page(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
        _cursor: Option<PullRequestPageCursor>,
        _page_size: usize,
        _validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<PullRequestPage>> {
        Ok(ConditionalFetch::Modified {
            value: self.page(repository, filter, None),
            validator: None,
        })
    }

    async fn enrich_pull_requests_by_node_ids(
        &self,
        node_ids: &[String],
    ) -> Result<Vec<PullRequestEnrichment>> {
        Ok(self
            .data
            .pull_requests
            .iter()
            .map(|demo| &demo.pull_request)
            .filter(|pull_request| node_ids.contains(&pull_request.node_id))
            .map(|pull_request| PullRequestEnrichment {
                node_id: pull_request.node_id.clone(),
                review_decision: pull_request.review_decision,
                merge_state: pull_request.merge_state,
                checks_summary: pull_request.checks_summary,
                merge_capabilities: pull_request.merge_capabilities,
            })
            .collect())
    }

    async fn list_pull_requests_by_node_ids(
        &self,
        node_ids: &[String],
    ) -> Result<Vec<PullRequest>> {
        Ok(self
            .data
            .pull_requests
            .iter()
            .map(|demo| &demo.pull_request)
            .filter(|pull_request| node_ids.contains(&pull_request.node_id))
            .cloned()
            .collect())
    }

    async fn list_viewer_pull_requests(&self) -> Result<ViewerPullRequests> {
        let list = |filter| {
            self.page(&data::repository(), filter, None)
                .pull_requests
                .into_iter()
                .map(|pull_request| ViewerPullRequest {
                    waiting_since: pull_request.updated_at,
                    pull_request,
                })
                .collect()
        };
        Ok(ViewerPullRequests {
            review_requested: list(PullRequestListFilter::NeedsReview),
            authored: list(PullRequestListFilter::Authored),
        })
    }

    async fn list_involved_pull_requests(&self) -> Result<Vec<PullRequest>> {
        Ok(self
            .data
            .pull_requests
            .iter()
            .filter(|demo| {
                demo.pull_request.author == data::VIEWER
                    || self.requests_viewer(&demo.pull_request)
                    || demo
                        .reviews
                        .iter()
                        .any(|review| review.author == data::VIEWER)
            })
            .map(|demo| demo.pull_request.clone())
            .collect())
    }

    async fn count_review_requests(&self) -> Result<usize> {
        Ok(self
            .page(
                &data::repository(),
                PullRequestListFilter::NeedsReview,
                None,
            )
            .pull_requests
            .len())
    }
}

#[async_trait]
impl PullRequestCiSource for DemoGitHubApi {
    async fn list_check_runs(&self, _repository: &RepoId, head_sha: &str) -> Result<Vec<CheckRun>> {
        Ok(self
            .by_head(head_sha)
            .map(|demo| demo.check_runs.clone())
            .unwrap_or_default())
    }

    async fn list_workflow_runs_for_head(
        &self,
        _repository: &RepoId,
        head_sha: &str,
    ) -> Result<Vec<WorkflowRun>> {
        Ok(self
            .data
            .workflow_runs
            .iter()
            .filter(|run| run.head_sha == head_sha)
            .cloned()
            .collect())
    }
}

#[async_trait]
impl PullRequestContentSource for DemoGitHubApi {
    async fn get_pull_request(&self, pull_request: &PullRequestRef) -> Result<PullRequest> {
        Ok(self.find(pull_request.number)?.pull_request.clone())
    }

    async fn list_pull_request_files(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<DiffFile>> {
        Ok(self.find(pull_request.number)?.files.clone())
    }

    async fn list_pull_request_file_viewed_states(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<HashMap<String, FileViewedState>> {
        Ok(self
            .find(pull_request.number)?
            .files
            .iter()
            .map(|file| (file.path.clone(), file.viewed_state))
            .collect())
    }

    async fn list_commit_files(&self, _repository: &RepoId, sha: &str) -> Result<Vec<DiffFile>> {
        Ok(self
            .data
            .pull_requests
            .iter()
            .find_map(|demo| demo.commit_files.get(sha))
            .cloned()
            .unwrap_or_default())
    }
}

#[async_trait]
impl GitHubRepositoryApi for DemoGitHubApi {
    async fn list_repositories(&self) -> Result<RepositoryList> {
        Ok(RepositoryList {
            repositories: data::pinned_repositories(),
            possibly_limited: false,
        })
    }

    async fn get_repository(&self, repository: &RepoId) -> Result<RepoId> {
        Ok(repository.clone())
    }

    async fn list_pull_request_metadata_options(
        &self,
        _repository: &RepoId,
    ) -> Result<PullRequestMetadataOptions> {
        Ok(self.data.metadata_options.clone())
    }

    async fn current_user(&self) -> Result<String> {
        Ok(data::VIEWER.to_string())
    }
}

#[async_trait]
impl GitHubPullRequestApi for DemoGitHubApi {
    async fn get_pull_request_stack(
        &self,
        _repository: &RepoId,
        number: u64,
    ) -> Result<PullRequestStack> {
        let stack = self
            .find(number)?
            .pull_request
            .stack
            .clone()
            .ok_or_else(|| GitHubError::Http {
                status: 404,
                message: format!("pull request #{number} is not in a stack"),
            })?;
        let mut pull_requests = self
            .data
            .pull_requests
            .iter()
            .map(|demo| &demo.pull_request)
            .filter(|pull_request| {
                pull_request
                    .stack
                    .as_ref()
                    .is_some_and(|membership| membership.number == stack.number)
            })
            .cloned()
            .collect::<Vec<_>>();
        pull_requests.sort_by_key(|pull_request| {
            pull_request
                .stack
                .as_ref()
                .map(|membership| membership.position)
        });
        Ok(PullRequestStack {
            number: stack.number,
            base_ref: stack.base_ref,
            pull_requests,
        })
    }

    async fn list_pull_request_commits(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestCommit>> {
        Ok(self.find(pull_request.number)?.commits.clone())
    }
}

#[async_trait]
impl GitHubPullRequestMutationApi for DemoGitHubApi {
    async fn mark_pull_request_file_viewed(&self, _node_id: &str, _path: &str) -> Result<()> {
        Ok(())
    }

    async fn unmark_pull_request_file_viewed(&self, _node_id: &str, _path: &str) -> Result<()> {
        Ok(())
    }

    async fn merge_pull_request_stack(
        &self,
        _pull_request: &PullRequestRef,
        _head_sha: &str,
        _action: StackMergeAction,
    ) -> Result<StackMergeOutcome> {
        Ok(StackMergeOutcome::Merged)
    }

    async fn update_pull_request_body(&self, _node_id: &str, _body: &str) -> Result<()> {
        Ok(())
    }

    async fn request_pull_request_reviewer(
        &self,
        _pull_request: &PullRequestRef,
        _reviewer: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn add_pull_request_assignee(
        &self,
        _pull_request: &PullRequestRef,
        _assignee: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn add_pull_request_label(
        &self,
        _pull_request: &PullRequestRef,
        _label: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn remove_pull_request_reviewer(
        &self,
        _pull_request: &PullRequestRef,
        _reviewer: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn remove_pull_request_assignee(
        &self,
        _pull_request: &PullRequestRef,
        _assignee: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn remove_pull_request_label(
        &self,
        _pull_request: &PullRequestRef,
        _label: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn create_pull_request_comment(
        &self,
        _pull_request: &PullRequestRef,
        _body: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn approve_pull_request(
        &self,
        _pull_request: &PullRequestRef,
        _head_sha: &str,
        _body: Option<&str>,
    ) -> Result<()> {
        Ok(())
    }

    async fn request_pull_request_changes(
        &self,
        _pull_request: &PullRequestRef,
        _body: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn merge_pull_request(
        &self,
        _pull_request: &PullRequestRef,
        _head_sha: &str,
        _method: MergeMethod,
    ) -> Result<()> {
        Ok(())
    }

    async fn merge_pull_request_when_ready(&self, _node_id: &str, _head_sha: &str) -> Result<()> {
        Ok(())
    }

    async fn dequeue_pull_request(&self, _node_id: &str) -> Result<()> {
        Ok(())
    }

    async fn set_pull_request_draft(&self, _node_id: &str, _is_draft: bool) -> Result<()> {
        Ok(())
    }
}

#[async_trait]
impl GitHubNotificationApi for DemoGitHubApi {
    async fn list_notifications(
        &self,
        _validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<Vec<NotificationThread>>> {
        Ok(ConditionalFetch::Modified {
            value: self.data.notifications.clone(),
            validator: None,
        })
    }

    async fn update_notification_thread(
        &self,
        _thread_id: &str,
        _action: NotificationThreadAction,
    ) -> Result<()> {
        Ok(())
    }

    async fn mark_all_notifications_read(&self, _last_read_at: DateTime<Utc>) -> Result<()> {
        Ok(())
    }
}

#[async_trait]
impl GitHubWorkflowApi for DemoGitHubApi {
    async fn list_workflows(&self, _repository: &RepoId) -> Result<Vec<Workflow>> {
        Ok(self.data.workflows.clone())
    }

    async fn list_repository_workflow_run_page(
        &self,
        _repository: &RepoId,
        page: usize,
    ) -> Result<WorkflowRunPage> {
        Ok(self.run_page(None, page))
    }

    async fn list_workflow_run_page_for_workflow(
        &self,
        _repository: &RepoId,
        workflow_id: u64,
        page: usize,
    ) -> Result<WorkflowRunPage> {
        Ok(self.run_page(Some(workflow_id), page))
    }

    async fn list_workflow_jobs_for_run(
        &self,
        _repository: &RepoId,
        run_id: u64,
        _attempt: Option<u64>,
    ) -> Result<Vec<WorkflowJob>> {
        Ok(self
            .run(run_id)
            .map(data::workflow_jobs)
            .unwrap_or_default())
    }

    async fn workflow_run_log(
        &self,
        _repository: &RepoId,
        run_id: u64,
        _attempt: Option<u64>,
    ) -> Result<String> {
        Ok(self.run(run_id).map(data::workflow_log).unwrap_or_default())
    }
}

#[async_trait]
impl GitHubWorkflowMutationApi for DemoGitHubApi {
    async fn dispatch_workflow(
        &self,
        _repository: &RepoId,
        _workflow_id: u64,
        _git_ref: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn rerun_failed_jobs(&self, _repository: &RepoId, _run_id: u64) -> Result<()> {
        Ok(())
    }
}

#[async_trait]
impl GitHubReviewApi for DemoGitHubApi {
    async fn list_pull_request_reviews(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestReview>> {
        Ok(self.find(pull_request.number)?.reviews.clone())
    }

    async fn list_pull_request_comments(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestComment>> {
        Ok(self.find(pull_request.number)?.comments.clone())
    }

    async fn pull_request_review_comment_count(
        &self,
        pull_request: &PullRequestRef,
        review_id: &str,
    ) -> Result<usize> {
        Ok(self
            .find(pull_request.number)?
            .threads
            .iter()
            .flat_map(|thread| &thread.comments)
            .filter(|comment| comment.pull_request_review_id.as_deref() == Some(review_id))
            .count())
    }

    async fn list_review_threads(
        &self,
        pull_request: &PullRequestRef,
        _on_page: &(dyn for<'page> Fn(&'page [ReviewThread]) + Sync),
    ) -> Result<Vec<ReviewThread>> {
        Ok(self.find(pull_request.number)?.threads.clone())
    }
}

#[async_trait]
impl GitHubReviewMutationApi for DemoGitHubApi {
    async fn submit_pull_request_review(
        &self,
        _review_node_id: &str,
        _event: SubmitPullRequestReviewEvent,
        _body: Option<&str>,
    ) -> Result<()> {
        Ok(())
    }

    async fn create_pull_request_review_comment(
        &self,
        _pull_request: &PullRequestRef,
        _commit_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn start_pull_request_review(
        &self,
        _pull_request_node_id: &str,
        _commit_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<String> {
        Ok("demo-pending-review".to_string())
    }

    async fn add_pending_review_thread(
        &self,
        _review_node_id: &str,
        _range: &ReviewCommentRange,
        _body: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn add_review_thread_reply(
        &self,
        _thread_id: &ReviewThreadId,
        _review_node_id: Option<&str>,
        _body: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn resolve_review_thread(&self, _thread_id: &ReviewThreadId) -> Result<()> {
        Ok(())
    }

    async fn unresolve_review_thread(&self, _thread_id: &ReviewThreadId) -> Result<()> {
        Ok(())
    }

    async fn update_review_comment(
        &self,
        _comment_id: &ReviewCommentId,
        _body: &str,
    ) -> Result<()> {
        Ok(())
    }

    async fn delete_review_comment(&self, _comment_id: &ReviewCommentId) -> Result<()> {
        Ok(())
    }

    async fn add_review_comment_reaction(
        &self,
        _comment_id: &ReviewCommentId,
        _content: ReactionContent,
    ) -> Result<()> {
        Ok(())
    }

    async fn remove_review_comment_reaction(
        &self,
        _comment_id: &ReviewCommentId,
        _content: ReactionContent,
    ) -> Result<()> {
        Ok(())
    }
}
