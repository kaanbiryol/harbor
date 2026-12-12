use std::collections::HashMap;

use futures::{FutureExt, future::try_join};
use harbor_domain::{
    DiffFile, FileViewedState, MergeMethod, PullRequest, PullRequestCommit, PullRequestEnrichment,
    PullRequestRef, RepoId, preferences::InboxSections,
};
use serde_json::json;

use crate::{
    ConditionalFetch, GitHubError, GitHubTransport, HttpCacheValidator, PullRequestPage,
    PullRequestPageCursor, Result, dto,
};

use super::{
    GitHubClient, OpenPullRequestSections, PullRequestListFilter,
    queries::{
        CONVERT_PULL_REQUEST_TO_DRAFT_MUTATION, DEQUEUE_PULL_REQUEST_MUTATION,
        MARK_FILE_AS_VIEWED_MUTATION, MARK_PULL_REQUEST_READY_FOR_REVIEW_MUTATION,
        MERGE_PULL_REQUEST_WHEN_READY_MUTATION, OPEN_PULL_REQUEST_SECTIONS_QUERY,
        PULL_REQUEST_ENRICHMENT_QUERY, PULL_REQUEST_FILE_VIEWED_STATES_QUERY,
        REPOSITORY_PULL_REQUEST_COUNT_QUERY, REPOSITORY_PULL_REQUESTS_QUERY,
        UNMARK_FILE_AS_VIEWED_MUTATION, UPDATE_PULL_REQUEST_MUTATION,
    },
};

const PULL_REQUEST_ENRICHMENT_CHUNK_SIZE: usize = 25;
/// GitHub's largest search page; the viewer's own sections load in one go.
const PINNED_PULL_REQUEST_SECTION_SIZE: usize = 100;
pub(super) const PULL_REQUEST_FILE_PAGE_LIMIT: usize = 30;
const PULL_REQUEST_FILE_PAGE_SIZE: usize = 100;
const PULL_REQUEST_COMMIT_PAGE_LIMIT: usize = 3;

/// Includes closed and merged pull requests so their final state changes can be noticed.
const INVOLVED_PULL_REQUESTS_SEARCH_QUERY: &str =
    "is:pr involves:@me archived:false sort:updated-desc";

const REVIEW_REQUESTS_SEARCH_QUERY: &str = "is:pr is:open archived:false review-requested:@me";

impl<T> GitHubClient<T>
where
    T: GitHubTransport,
{
    pub async fn list_repository_pull_request_page(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
    ) -> Result<PullRequestPage> {
        self.request_repository_pull_request_page(
            repository_pull_requests_query(repository, filter),
            cursor,
            page_size,
            false,
        )
        .await
    }

    pub async fn search_repository_pull_request_page(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
        query: &str,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
    ) -> Result<PullRequestPage> {
        self.request_repository_pull_request_page(
            repository_pull_request_search_query(repository, filter, query),
            cursor,
            page_size,
            true,
        )
        .await
    }

    pub async fn list_open_pull_request_sections(
        &self,
        repository: &RepoId,
        visibility: InboxSections,
        filter_query: &str,
        page_size: usize,
    ) -> Result<OpenPullRequestSections> {
        let response = self
            .transport
            .graphql(
                OPEN_PULL_REQUEST_SECTIONS_QUERY,
                json!({
                    "reviewRequestedQuery": repository_pull_request_search_query(
                        repository,
                        PullRequestListFilter::NeedsReview,
                        filter_query,
                    ),
                    "authoredQuery": repository_pull_request_search_query(
                        repository,
                        PullRequestListFilter::Authored,
                        filter_query,
                    ),
                    "othersQuery": repository_pull_request_search_query(
                        repository,
                        PullRequestListFilter::OpenOthers,
                        filter_query,
                    ),
                    "pinnedFirst": PINNED_PULL_REQUEST_SECTION_SIZE,
                    "othersFirst": page_size.clamp(1, 100),
                    "includeReviewRequested": visibility.review_requests,
                    "includeAuthored": visibility.authored,
                    "includeOthers": visibility.others,
                    "includeLabels": !filter_query.is_empty(),
                }),
            )
            .await?;
        let sections = dto::open_pull_request_sections_from_graphql_value(response, visibility)?;

        Ok(OpenPullRequestSections {
            review_requested: pull_request_page(sections.review_requested)?,
            authored: pull_request_page(sections.authored)?,
            others: pull_request_page(sections.others)?,
        })
    }

    /// The most recently updated pull requests the viewer is involved in, across repositories.
    pub async fn list_involved_pull_requests(&self, limit: usize) -> Result<Vec<PullRequest>> {
        self.request_repository_pull_request_page(
            INVOLVED_PULL_REQUESTS_SEARCH_QUERY.to_string(),
            None,
            limit,
            false,
        )
        .await
        .map(|page| page.pull_requests)
    }

    async fn request_repository_pull_request_page(
        &self,
        search_query: String,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
        include_labels: bool,
    ) -> Result<PullRequestPage> {
        let after = match cursor {
            Some(PullRequestPageCursor::GraphQl(cursor)) => Some(cursor),
            Some(PullRequestPageCursor::RestPage(_)) => {
                return Err(GitHubError::Mapping(
                    "REST pull request page cursor cannot be used for GraphQL search".to_string(),
                ));
            }
            None => None,
        };
        let response = self
            .transport
            .graphql(
                REPOSITORY_PULL_REQUESTS_QUERY,
                json!({
                    "searchQuery": search_query,
                    "first": page_size.clamp(1, 100),
                    "after": after,
                    "includeLabels": include_labels,
                }),
            )
            .await?;
        pull_request_page(dto::pull_request_search_page_from_graphql_value(response)?)
    }

    /// Open pull requests in any repository that request the viewer's review.
    pub async fn count_review_requests(&self) -> Result<usize> {
        let response = self
            .transport
            .graphql(
                REPOSITORY_PULL_REQUEST_COUNT_QUERY,
                json!({
                    "searchQuery": REVIEW_REQUESTS_SEARCH_QUERY,
                }),
            )
            .await?;

        dto::pull_request_search_count_from_graphql_value(response)
    }

    pub async fn count_repository_pull_requests(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
    ) -> Result<usize> {
        let search_query = repository_pull_requests_query(repository, filter);
        let response = self
            .transport
            .graphql(
                REPOSITORY_PULL_REQUEST_COUNT_QUERY,
                json!({
                    "searchQuery": search_query,
                }),
            )
            .await?;

        dto::pull_request_search_count_from_graphql_value(response)
    }

    pub async fn list_repository_pull_requests_light_page(
        &self,
        repository: &RepoId,
        filter: PullRequestListFilter,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
        validator: Option<&HttpCacheValidator>,
    ) -> Result<ConditionalFetch<PullRequestPage>> {
        if filter.requires_search() {
            return self
                .list_repository_pull_request_page(repository, filter, cursor, page_size)
                .await
                .map(|page| ConditionalFetch::Modified {
                    value: page,
                    validator: None,
                });
        }

        let page = match cursor {
            Some(PullRequestPageCursor::RestPage(page)) => page,
            Some(PullRequestPageCursor::GraphQl(_)) => {
                return Err(GitHubError::Mapping(
                    "GraphQL pull request page cursor cannot be used for REST list".to_string(),
                ));
            }
            None => 1,
        };
        let page_size = page_size.clamp(1, 100);
        let page_size_string = page_size.to_string();
        let page_string = page.to_string();
        let path = format!("/repos/{}/{}/pulls", repository.owner, repository.name);
        let state = pull_request_rest_state(filter);
        let mut query = vec![
            ("state", state),
            ("per_page", page_size_string.as_str()),
            ("sort", "created"),
            ("direction", "desc"),
        ];
        if page > 1 {
            query.push(("page", page_string.as_str()));
        }

        let fetch = if page == 1 {
            self.transport
                .rest_get_conditional(&path, &query, validator)
                .await?
        } else {
            ConditionalFetch::Modified {
                value: self.transport.rest_get(&path, &query).await?,
                validator: None,
            }
        };

        fetch.try_map(|value| {
            let pull_requests = dto::pull_requests_from_value(repository.clone(), value)?;
            let next_cursor = if pull_requests.len() == page_size {
                Some(PullRequestPageCursor::RestPage(page + 1))
            } else {
                None
            };
            Ok(PullRequestPage {
                pull_requests,
                total_count: None,
                next_cursor,
            })
        })
    }

    pub async fn enrich_pull_requests_by_node_ids(
        &self,
        node_ids: &[String],
    ) -> Result<Vec<PullRequestEnrichment>> {
        let mut enrichments = Vec::new();

        for chunk in node_ids.chunks(PULL_REQUEST_ENRICHMENT_CHUNK_SIZE) {
            let response = self
                .transport
                .graphql(PULL_REQUEST_ENRICHMENT_QUERY, json!({ "ids": chunk }))
                .await?;
            enrichments.extend(dto::pull_request_enrichments_from_graphql_value(response)?);
        }

        Ok(enrichments)
    }

    pub async fn get_pull_request(&self, pull_request: &PullRequestRef) -> Result<PullRequest> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}",
            repository.owner, repository.name
        );
        let response = self.transport.rest_get(&path, &[]).await?;

        dto::pull_request_from_value(repository.clone(), response)
    }

    pub async fn list_pull_request_files(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<DiffFile>> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/files",
            repository.owner, repository.name
        );
        // A failed file list ends the load at once; viewed states never fail it.
        let (mut files, viewed_states) = try_join(
            self.rest_get_pages(
                &path,
                &[],
                PULL_REQUEST_FILE_PAGE_LIMIT,
                dto::diff_files_from_value,
            ),
            self.list_pull_request_file_viewed_states(pull_request)
                .map(Ok),
        )
        .await?;
        // Viewed states come from GraphQL, which has its own rate limit and failures, and
        // the diff is still worth showing without them.
        match viewed_states {
            Ok(viewed_states) => {
                for file in &mut files {
                    if let Some(viewed_state) = viewed_states.get(&file.path) {
                        file.viewed_state = *viewed_state;
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%error, "showing pull request files without their viewed states");
            }
        }

        Ok(files)
    }

    pub async fn list_commit_files(&self, repository: &RepoId, sha: &str) -> Result<Vec<DiffFile>> {
        let path = format!(
            "/repos/{}/{}/commits/{sha}",
            repository.owner, repository.name
        );
        let response = self.transport.rest_get(&path, &[]).await?;
        let files = response
            .get("files")
            .cloned()
            .ok_or_else(|| GitHubError::Mapping("missing files in commit response".to_string()))?;

        dto::diff_files_from_value(files)
    }

    pub async fn list_pull_request_commits(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestCommit>> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/commits",
            repository.owner, repository.name
        );
        self.rest_get_pages(
            &path,
            &[],
            PULL_REQUEST_COMMIT_PAGE_LIMIT,
            dto::pull_request_commits_from_value,
        )
        .await
    }

    async fn list_pull_request_file_viewed_states(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<HashMap<String, FileViewedState>> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let mut viewed_states = HashMap::new();
        let mut after = None;
        let mut pages_loaded = 0;

        loop {
            if pages_loaded >= PULL_REQUEST_FILE_PAGE_LIMIT {
                tracing::warn!(
                    pages_loaded,
                    "stopped loading pull request file viewed states; later files show as unviewed"
                );
                break;
            }
            pages_loaded += 1;

            let response = self
                .transport
                .graphql(
                    PULL_REQUEST_FILE_VIEWED_STATES_QUERY,
                    json!({
                        "owner": repository.owner,
                        "repo": repository.name,
                        "number": number,
                        "first": PULL_REQUEST_FILE_PAGE_SIZE,
                        "after": after,
                    }),
                )
                .await?;
            let page = dto::pull_request_file_viewed_states_page_from_graphql_value(response)?;
            for file_state in page.file_states {
                viewed_states.insert(file_state.path, file_state.viewed_state);
            }

            if !page.has_next_page {
                break;
            }

            after = Some(page.end_cursor.ok_or_else(|| {
                GitHubError::Mapping(
                    "pull request file viewed states page was missing an end cursor".to_string(),
                )
            })?);
        }

        Ok(viewed_states)
    }

    pub async fn mark_pull_request_file_viewed(
        &self,
        pull_request_node_id: &str,
        path: &str,
    ) -> Result<()> {
        self.transport
            .graphql(
                MARK_FILE_AS_VIEWED_MUTATION,
                json!({
                    "input": {
                        "pullRequestId": pull_request_node_id,
                        "path": path,
                    },
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn unmark_pull_request_file_viewed(
        &self,
        pull_request_node_id: &str,
        path: &str,
    ) -> Result<()> {
        self.transport
            .graphql(
                UNMARK_FILE_AS_VIEWED_MUTATION,
                json!({
                    "input": {
                        "pullRequestId": pull_request_node_id,
                        "path": path,
                    },
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn update_pull_request_body(
        &self,
        pull_request_node_id: &str,
        body: &str,
    ) -> Result<()> {
        self.transport
            .graphql(
                UPDATE_PULL_REQUEST_MUTATION,
                json!({
                    "input": {
                        "pullRequestId": pull_request_node_id,
                        "body": body,
                    },
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn request_pull_request_reviewer(
        &self,
        pull_request: &PullRequestRef,
        reviewer: &str,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/requested_reviewers",
            repository.owner, repository.name
        );
        self.transport
            .rest_post(&path, json!({ "reviewers": [reviewer] }))
            .await?;

        Ok(())
    }

    pub async fn add_pull_request_assignee(
        &self,
        pull_request: &PullRequestRef,
        assignee: &str,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/issues/{number}/assignees",
            repository.owner, repository.name
        );
        self.transport
            .rest_post(&path, json!({ "assignees": [assignee] }))
            .await?;

        Ok(())
    }

    pub async fn add_pull_request_label(
        &self,
        pull_request: &PullRequestRef,
        label: &str,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/issues/{number}/labels",
            repository.owner, repository.name
        );
        self.transport
            .rest_post(&path, json!({ "labels": [label] }))
            .await?;

        Ok(())
    }

    pub async fn merge_pull_request(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        method: MergeMethod,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/merge",
            repository.owner, repository.name
        );
        self.transport
            .rest_put(
                &path,
                json!({
                    "sha": head_sha,
                    "merge_method": merge_method_name(method),
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn merge_pull_request_when_ready(
        &self,
        pull_request_node_id: &str,
        head_sha: &str,
    ) -> Result<()> {
        self.transport
            .graphql(
                MERGE_PULL_REQUEST_WHEN_READY_MUTATION,
                json!({
                    "input": {
                        "pullRequestId": pull_request_node_id,
                        "expectedHeadOid": head_sha,
                    },
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn dequeue_pull_request(&self, pull_request_node_id: &str) -> Result<()> {
        self.transport
            .graphql(
                DEQUEUE_PULL_REQUEST_MUTATION,
                json!({"input": {"id": pull_request_node_id}}),
            )
            .await?;
        Ok(())
    }

    pub async fn set_pull_request_draft(
        &self,
        pull_request_node_id: &str,
        is_draft: bool,
    ) -> Result<()> {
        let (mutation, draft_path) = if is_draft {
            (
                CONVERT_PULL_REQUEST_TO_DRAFT_MUTATION,
                "/data/convertPullRequestToDraft/pullRequest/isDraft",
            )
        } else {
            (
                MARK_PULL_REQUEST_READY_FOR_REVIEW_MUTATION,
                "/data/markPullRequestReadyForReview/pullRequest/isDraft",
            )
        };
        let response = self
            .transport
            .graphql(
                mutation,
                json!({"input": {"pullRequestId": pull_request_node_id}}),
            )
            .await?;
        if response
            .pointer(draft_path)
            .and_then(serde_json::Value::as_bool)
            != Some(is_draft)
        {
            return Err(GitHubError::Mapping(
                "GitHub did not confirm the pull request's draft status changed".into(),
            ));
        }
        Ok(())
    }
}

pub(super) fn merge_method_name(method: MergeMethod) -> &'static str {
    match method {
        MergeMethod::Merge => "merge",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
    }
}

fn pull_request_page(page: dto::PullRequestSearchPage) -> Result<PullRequestPage> {
    let next_cursor = if page.has_next_page {
        Some(PullRequestPageCursor::GraphQl(page.end_cursor.ok_or_else(
            || {
                GitHubError::Mapping(
                    "repository pull request page was missing an end cursor".to_string(),
                )
            },
        )?))
    } else {
        None
    };

    Ok(PullRequestPage {
        pull_requests: page.pull_requests,
        total_count: page.total_count,
        next_cursor,
    })
}

fn pull_request_rest_state(filter: PullRequestListFilter) -> &'static str {
    match filter {
        PullRequestListFilter::Closed => "closed",
        PullRequestListFilter::Open
        | PullRequestListFilter::OpenOthers
        | PullRequestListFilter::NeedsReview
        | PullRequestListFilter::Authored
        | PullRequestListFilter::FailingChecks
        | PullRequestListFilter::ReadyToMerge
        | PullRequestListFilter::Drafts => "open",
    }
}

fn repository_pull_requests_query(repository: &RepoId, filter: PullRequestListFilter) -> String {
    repository_pull_request_search_query(repository, filter, "")
}

fn repository_pull_request_search_query(
    repository: &RepoId,
    filter: PullRequestListFilter,
    query: &str,
) -> String {
    let mode = match filter {
        PullRequestListFilter::Open => "is:open archived:false",
        PullRequestListFilter::OpenOthers => {
            "is:open archived:false -author:@me -review-requested:@me"
        }
        PullRequestListFilter::Closed => "is:closed archived:false",
        PullRequestListFilter::NeedsReview => "is:open archived:false review-requested:@me",
        PullRequestListFilter::Authored => "is:open archived:false author:@me",
        PullRequestListFilter::FailingChecks => "is:open archived:false status:failure",
        PullRequestListFilter::ReadyToMerge => {
            "is:open archived:false draft:false review:approved status:success"
        }
        PullRequestListFilter::Drafts => "is:open archived:false draft:true",
    };

    let query = query.trim();
    let search = if query.is_empty() {
        String::new()
    } else {
        format!(" ({query})")
    };

    format!(
        "repo:{} is:pr {mode}{search} sort:created-desc",
        repository.full_name(),
    )
}
