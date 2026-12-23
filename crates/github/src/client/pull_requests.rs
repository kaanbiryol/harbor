use std::{collections::HashMap, iter};

use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};

use harbor_domain::{
    DiffFile, FileViewedState, MergeMethod, PullRequest, PullRequestCommit, PullRequestEnrichment,
    PullRequestRef, RepoId, preferences::InboxSections,
};
use serde_json::{Map, Value, json};
use url::form_urlencoded;

use crate::{
    ConditionalFetch, GitHubError, GitHubTransport, HttpCacheValidator, PullRequestPage,
    PullRequestPageCursor, Result, ViewerPullRequests, dto,
};

use super::{
    GitHubClient, OpenPullRequestSections, PullRequestListFilter,
    queries::{
        CONVERT_PULL_REQUEST_TO_DRAFT_MUTATION, DEQUEUE_PULL_REQUEST_MUTATION,
        MARK_FILE_AS_VIEWED_MUTATION, MARK_PULL_REQUEST_READY_FOR_REVIEW_MUTATION,
        MERGE_PULL_REQUEST_WHEN_READY_MUTATION, OPEN_PULL_REQUEST_SECTIONS_QUERY,
        PULL_REQUEST_ENRICHMENT_QUERY, PULL_REQUEST_FILE_VIEWED_STATES_QUERY,
        PULL_REQUESTS_BY_NODE_ID_QUERY, REPOSITORY_PULL_REQUEST_COUNT_QUERY,
        REPOSITORY_PULL_REQUESTS_QUERY, UNMARK_FILE_AS_VIEWED_MUTATION,
        UPDATE_PULL_REQUEST_MUTATION, VIEWER_PULL_REQUESTS_QUERY,
        pull_request_file_viewed_state_pages_query,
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

const AUTHORED_PULL_REQUESTS_SEARCH_QUERY: &str = "is:pr is:open archived:false author:@me";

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

    /// The viewer's review requests and own open pull requests, across repositories.
    pub async fn list_viewer_pull_requests(&self) -> Result<ViewerPullRequests> {
        let response = self
            .transport
            .graphql(
                VIEWER_PULL_REQUESTS_QUERY,
                json!({
                    "reviewRequestedQuery": format!("{REVIEW_REQUESTS_SEARCH_QUERY} sort:updated-desc"),
                    "authoredQuery": format!("{AUTHORED_PULL_REQUESTS_SEARCH_QUERY} sort:updated-desc"),
                    "first": PINNED_PULL_REQUEST_SECTION_SIZE,
                }),
            )
            .await?;
        dto::viewer_pull_requests_from_graphql_value(response)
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

    /// The current state of the pull requests with these node ids, in any repository. Ones the
    /// viewer can no longer read are left out.
    pub async fn list_pull_requests_by_node_ids(
        &self,
        node_ids: &[String],
    ) -> Result<Vec<PullRequest>> {
        let mut pull_requests = Vec::new();

        for chunk in node_ids.chunks(PULL_REQUEST_ENRICHMENT_CHUNK_SIZE) {
            let response = self
                .transport
                .graphql(PULL_REQUESTS_BY_NODE_ID_QUERY, json!({ "ids": chunk }))
                .await?;
            pull_requests.extend(dto::pull_requests_by_node_id_from_graphql_value(response)?);
        }

        Ok(pull_requests)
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
        self.rest_get_pages(
            &path,
            &[],
            PULL_REQUEST_FILE_PAGE_LIMIT,
            dto::diff_files_from_value,
        )
        .await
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

    /// The viewer's viewed state of each changed file, by path. These load apart from the
    /// files themselves, which come from REST.
    pub async fn list_pull_request_file_viewed_states(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<HashMap<String, FileViewedState>> {
        let first_page = self
            .pull_request_file_viewed_states_page(pull_request, None)
            .await?;
        let page_count = first_page
            .total_count
            .div_ceil(PULL_REQUEST_FILE_PAGE_SIZE)
            .min(PULL_REQUEST_FILE_PAGE_LIMIT);
        // GitHub's file cursors are the unpadded base64 of a file offset, so while the first
        // page's cursor still has that form, every later page loads in one query. Following
        // cursors one request at a time takes 15-20s on a 2,000-file pull request.
        let pages = if first_page.has_next_page
            && page_count > 1
            && first_page.end_cursor.as_deref()
                == Some(file_cursor(PULL_REQUEST_FILE_PAGE_SIZE).as_str())
        {
            let later_pages = self
                .later_pull_request_file_viewed_states_pages(pull_request, page_count)
                .await?;
            iter::once(first_page).chain(later_pages).collect()
        } else {
            self.follow_pull_request_file_viewed_states_pages(pull_request, first_page)
                .await?
        };

        Ok(pages
            .into_iter()
            .flat_map(|page| page.file_states)
            .map(|file_state| (file_state.path, file_state.viewed_state))
            .collect())
    }

    async fn pull_request_file_viewed_states_page(
        &self,
        pull_request: &PullRequestRef,
        after: Option<String>,
    ) -> Result<dto::PullRequestFileViewedStatesPage> {
        let response = self
            .transport
            .graphql(
                PULL_REQUEST_FILE_VIEWED_STATES_QUERY,
                json!({
                    "owner": pull_request.repo.owner,
                    "repo": pull_request.repo.name,
                    "number": pull_request.number,
                    "first": PULL_REQUEST_FILE_PAGE_SIZE,
                    "after": after,
                }),
            )
            .await?;
        dto::pull_request_file_viewed_states_page_from_graphql_value(response)
    }

    async fn later_pull_request_file_viewed_states_pages(
        &self,
        pull_request: &PullRequestRef,
        page_count: usize,
    ) -> Result<Vec<dto::PullRequestFileViewedStatesPage>> {
        let mut variables = Map::new();
        variables.insert("owner".to_string(), json!(pull_request.repo.owner));
        variables.insert("repo".to_string(), json!(pull_request.repo.name));
        variables.insert("number".to_string(), json!(pull_request.number));
        variables.insert("first".to_string(), json!(PULL_REQUEST_FILE_PAGE_SIZE));
        for (alias, page) in (1..page_count).enumerate() {
            variables.insert(
                format!("after{alias}"),
                json!(file_cursor(page * PULL_REQUEST_FILE_PAGE_SIZE)),
            );
        }
        let mut response = self
            .transport
            .graphql(
                &pull_request_file_viewed_state_pages_query(page_count - 1),
                Value::Object(variables),
            )
            .await?;

        (0..page_count - 1)
            .map(|alias| {
                // Each alias holds what a query for that page alone returns as `files`.
                let files = response
                    .pointer_mut(&format!("/data/repository/pullRequest/page{alias}"))
                    .map(Value::take)
                    .unwrap_or(Value::Null);
                dto::pull_request_file_viewed_states_page_from_graphql_value(json!({
                    "data": { "repository": { "pullRequest": { "files": files } } }
                }))
            })
            .collect()
    }

    async fn follow_pull_request_file_viewed_states_pages(
        &self,
        pull_request: &PullRequestRef,
        first_page: dto::PullRequestFileViewedStatesPage,
    ) -> Result<Vec<dto::PullRequestFileViewedStatesPage>> {
        let mut pages = vec![first_page];
        while let Some(page) = pages.last().filter(|page| page.has_next_page) {
            if pages.len() >= PULL_REQUEST_FILE_PAGE_LIMIT {
                tracing::warn!(
                    pages_loaded = pages.len(),
                    "stopped loading pull request file viewed states; later files show as unviewed"
                );
                break;
            }
            let after = page.end_cursor.clone().ok_or_else(|| {
                GitHubError::Mapping(
                    "pull request file viewed states page was missing an end cursor".to_string(),
                )
            })?;
            pages.push(
                self.pull_request_file_viewed_states_page(pull_request, Some(after))
                    .await?,
            );
        }
        Ok(pages)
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

    pub async fn remove_pull_request_reviewer(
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
            .rest_delete(&path, json!({ "reviewers": [reviewer] }))
            .await?;

        Ok(())
    }

    pub async fn remove_pull_request_assignee(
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
            .rest_delete(&path, json!({ "assignees": [assignee] }))
            .await?;

        Ok(())
    }

    pub async fn remove_pull_request_label(
        &self,
        pull_request: &PullRequestRef,
        label: &str,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        // Form encoding writes a space as `+`, which a URL path would take literally.
        let label = form_urlencoded::byte_serialize(label.as_bytes())
            .collect::<String>()
            .replace('+', "%20");
        let path = format!(
            "/repos/{}/{}/issues/{number}/labels/{label}",
            repository.owner, repository.name
        );
        self.transport.rest_delete(&path, json!({})).await?;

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
        if response.pointer(draft_path).and_then(Value::as_bool) != Some(is_draft) {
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
        | PullRequestListFilter::Drafts
        | PullRequestListFilter::AuthoredFailingChecks
        | PullRequestListFilter::AuthoredReadyToMerge => "open",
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
        PullRequestListFilter::Drafts => "is:open archived:false draft:true",
        PullRequestListFilter::AuthoredFailingChecks => {
            "is:open archived:false author:@me status:failure"
        }
        PullRequestListFilter::AuthoredReadyToMerge => {
            "is:open archived:false author:@me draft:false review:approved status:success"
        }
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

/// GitHub's cursor for the file at `offset`, which the next page of files starts after.
fn file_cursor(offset: usize) -> String {
    STANDARD_NO_PAD.encode(offset.to_string())
}
