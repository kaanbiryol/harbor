use chrono::{DateTime, Utc};
use harbor_domain::{
    ChecksSummary, Label, MergeQueueState, PullRequest, PullRequestEnrichment,
    PullRequestMergeCapabilities, PullRequestStackMembership, PullRequestState, RepoId,
    ReviewDecision, preferences::InboxSections,
};
use serde::Deserialize;
use serde_json::Value;

use super::{map_merge_state, map_pull_request_state};
use crate::dto::{ApiUser, GraphQlConnection, GraphQlPageInfo, from_json};
use crate::{GitHubError, Result};

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestSearchResponse {
    data: Option<GraphQlPullRequestSearchData>,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestSearchData {
    search: GraphQlPullRequestSearchConnection,
}

#[derive(Debug, Deserialize)]
struct GraphQlOpenPullRequestSectionsResponse {
    data: Option<GraphQlOpenPullRequestSectionsData>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlOpenPullRequestSectionsData {
    review_requested: Option<GraphQlPullRequestSearchConnection>,
    authored: Option<GraphQlPullRequestSearchConnection>,
    others: Option<GraphQlPullRequestSearchConnection>,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestSearchCountResponse {
    data: Option<GraphQlPullRequestSearchCountData>,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestSearchCountData {
    search: GraphQlPullRequestSearchCount,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestEnrichmentResponse {
    data: Option<GraphQlPullRequestEnrichmentData>,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestEnrichmentData {
    #[serde(default)]
    nodes: Vec<Option<GraphQlPullRequestEnrichmentNode>>,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestSearchConnection {
    #[serde(default, rename = "issueCount")]
    issue_count: Option<usize>,
    #[serde(default)]
    nodes: Vec<Option<GraphQlPullRequestSearchNode>>,
    #[serde(default, rename = "pageInfo")]
    page_info: GraphQlPageInfo,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestSearchCount {
    #[serde(rename = "issueCount")]
    issue_count: usize,
}

#[derive(Debug, Deserialize)]
pub(super) struct GraphQlPullRequestSearchNode {
    #[serde(default, rename = "__typename")]
    typename: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    number: Option<u64>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default, rename = "isDraft")]
    is_draft: bool,
    #[serde(default)]
    author: Option<ApiUser>,
    #[serde(default)]
    repository: Option<GraphQlRepository>,
    #[serde(default, rename = "headRefName")]
    head_ref_name: Option<String>,
    #[serde(default, rename = "baseRefName")]
    base_ref_name: Option<String>,
    #[serde(default, rename = "headRefOid")]
    head_ref_oid: Option<String>,
    stack: Option<GraphQlPullRequestStack>,
    #[serde(rename = "stackEntry")]
    stack_entry: Option<GraphQlPullRequestStackEntry>,
    #[serde(default, rename = "createdAt")]
    created_at: Option<DateTime<Utc>>,
    #[serde(default, rename = "updatedAt")]
    updated_at: Option<DateTime<Utc>>,
    #[serde(default, rename = "reviewDecision")]
    review_decision: Option<String>,
    #[serde(default, rename = "mergeStateStatus")]
    merge_state_status: Option<String>,
    #[serde(default, rename = "isMergeQueueEnabled")]
    is_merge_queue_enabled: Option<bool>,
    #[serde(default, rename = "isInMergeQueue")]
    is_in_merge_queue: bool,
    #[serde(default, rename = "viewerCanMergeAsAdmin")]
    viewer_can_merge_as_admin: bool,
    #[serde(default, rename = "autoMergeRequest")]
    auto_merge_request: Option<Value>,
    #[serde(default, rename = "statusCheckRollup")]
    status_check_rollup: Option<GraphQlStatusCheckRollup>,
    #[serde(default)]
    labels: GraphQlConnection<GraphQlLabel>,
    #[serde(default)]
    assignees: GraphQlConnection<ApiUser>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlPullRequestStack {
    number: u64,
    size: usize,
    base_ref_name: String,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestStackEntry {
    position: usize,
}

#[derive(Debug, Deserialize)]
struct GraphQlPullRequestEnrichmentNode {
    #[serde(default, rename = "__typename")]
    typename: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default, rename = "reviewDecision")]
    review_decision: Option<String>,
    #[serde(default, rename = "mergeStateStatus")]
    merge_state_status: Option<String>,
    #[serde(default, rename = "isMergeQueueEnabled")]
    is_merge_queue_enabled: Option<bool>,
    #[serde(default, rename = "isInMergeQueue")]
    is_in_merge_queue: bool,
    #[serde(default, rename = "viewerCanMergeAsAdmin")]
    viewer_can_merge_as_admin: bool,
    #[serde(default)]
    repository: Option<GraphQlRepositoryPermission>,
    #[serde(default, rename = "autoMergeRequest")]
    auto_merge_request: Option<Value>,
    #[serde(default, rename = "statusCheckRollup")]
    status_check_rollup: Option<GraphQlStatusCheckRollup>,
}

#[derive(Debug, Deserialize)]
struct GraphQlRepository {
    name: String,
    #[serde(default, rename = "viewerPermission")]
    viewer_permission: Option<String>,
    owner: GraphQlRepositoryOwner,
}

#[derive(Debug, Deserialize)]
struct GraphQlRepositoryPermission {
    #[serde(default, rename = "viewerPermission")]
    viewer_permission: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphQlRepositoryOwner {
    login: String,
}

#[derive(Debug, Deserialize)]
struct GraphQlStatusCheckRollup {
    contexts: GraphQlStatusCheckContexts,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlStatusCheckContexts {
    total_count: usize,
    check_run_counts_by_state: Option<Vec<GraphQlCheckStateCount>>,
    status_context_counts_by_state: Option<Vec<GraphQlCheckStateCount>>,
}

#[derive(Debug, Deserialize)]
struct GraphQlCheckStateCount {
    state: String,
    count: usize,
}

#[derive(Debug, Deserialize)]
struct GraphQlLabel {
    name: String,
    color: Option<String>,
}

pub(crate) struct PullRequestSearchPage {
    pub(crate) pull_requests: Vec<PullRequest>,
    pub(crate) total_count: Option<usize>,
    pub(crate) has_next_page: bool,
    pub(crate) end_cursor: Option<String>,
}

pub(crate) fn pull_request_search_page_from_graphql_value(
    value: Value,
) -> Result<PullRequestSearchPage> {
    let response: GraphQlPullRequestSearchResponse = from_json(value)?;
    let data = response
        .data
        .ok_or_else(|| GitHubError::Mapping("missing GraphQL response data".to_string()))?;

    search_page_from_connection(data.search)
}

pub(crate) struct OpenPullRequestSearchSections {
    pub(crate) review_requested: PullRequestSearchPage,
    pub(crate) authored: PullRequestSearchPage,
    pub(crate) others: PullRequestSearchPage,
}

pub(crate) fn open_pull_request_sections_from_graphql_value(
    value: Value,
    sections: InboxSections,
) -> Result<OpenPullRequestSearchSections> {
    let response: GraphQlOpenPullRequestSectionsResponse = from_json(value)?;
    let data = response
        .data
        .ok_or_else(|| GitHubError::Mapping("missing GraphQL response data".to_string()))?;

    Ok(OpenPullRequestSearchSections {
        review_requested: search_section(
            data.review_requested,
            sections.review_requests,
            "review requests",
        )?,
        authored: search_section(data.authored, sections.authored, "authored pull requests")?,
        others: search_section(data.others, sections.others, "other pull requests")?,
    })
}

fn search_section(
    connection: Option<GraphQlPullRequestSearchConnection>,
    enabled: bool,
    name: &str,
) -> Result<PullRequestSearchPage> {
    if !enabled {
        return Ok(PullRequestSearchPage {
            pull_requests: Vec::new(),
            total_count: Some(0),
            has_next_page: false,
            end_cursor: None,
        });
    }
    let connection =
        connection.ok_or_else(|| GitHubError::Mapping(format!("missing {name} search result")))?;
    search_page_from_connection(connection)
}

fn search_page_from_connection(
    connection: GraphQlPullRequestSearchConnection,
) -> Result<PullRequestSearchPage> {
    let mut pull_requests = Vec::new();
    for node in connection.nodes.into_iter().flatten() {
        if node.is_pull_request() {
            pull_requests.push(node.into_domain()?);
        }
    }

    Ok(PullRequestSearchPage {
        pull_requests,
        total_count: connection.issue_count,
        has_next_page: connection.page_info.has_next_page,
        end_cursor: connection.page_info.end_cursor,
    })
}

pub(crate) fn pull_request_search_count_from_graphql_value(value: Value) -> Result<usize> {
    let response: GraphQlPullRequestSearchCountResponse = from_json(value)?;
    let data = response
        .data
        .ok_or_else(|| GitHubError::Mapping("missing GraphQL response data".to_string()))?;

    Ok(data.search.issue_count)
}

pub(crate) fn pull_request_enrichments_from_graphql_value(
    value: Value,
) -> Result<Vec<PullRequestEnrichment>> {
    let response: GraphQlPullRequestEnrichmentResponse = from_json(value)?;
    let data = response
        .data
        .ok_or_else(|| GitHubError::Mapping("missing GraphQL response data".to_string()))?;

    data.nodes
        .into_iter()
        .flatten()
        .filter(|node| node.is_pull_request())
        .map(GraphQlPullRequestEnrichmentNode::into_domain)
        .collect()
}

impl GraphQlPullRequestSearchNode {
    fn is_pull_request(&self) -> bool {
        self.typename.as_deref() == Some("PullRequest") || self.number.is_some()
    }

    pub(super) fn into_domain(self) -> Result<PullRequest> {
        let repository = required_graphql_field(self.repository, "repository")?;
        let viewer_can_queue = viewer_can_queue(repository.viewer_permission.as_deref());
        let repo = RepoId::new(repository.owner.login, repository.name);
        let (author, author_avatar_url) = self
            .author
            .map(|author| (author.login, author.avatar_url))
            .unwrap_or_else(|| ("ghost".to_string(), None));

        Ok(PullRequest {
            repo,
            node_id: required_graphql_field(self.id, "id")?,
            number: required_graphql_field(self.number, "number")?,
            title: required_graphql_field(self.title, "title")?,
            body: self.body.filter(|body| !body.is_empty()),
            author,
            author_avatar_url,
            url: required_graphql_field(self.url, "url")?,
            state: self
                .state
                .as_deref()
                .map(|state| map_pull_request_state(state, None))
                .unwrap_or(PullRequestState::Open),
            is_draft: self.is_draft,
            head_ref: required_graphql_field(self.head_ref_name, "headRefName")?,
            base_ref: required_graphql_field(self.base_ref_name, "baseRefName")?,
            head_sha: required_graphql_field(self.head_ref_oid, "headRefOid")?,
            review_decision: self
                .review_decision
                .as_deref()
                .and_then(map_review_decision),
            merge_state: self.merge_state_status.as_deref().map(map_merge_state),
            merge_capabilities: map_merge_capabilities(
                self.is_merge_queue_enabled,
                self.is_in_merge_queue,
                self.auto_merge_request.is_some(),
                viewer_can_queue,
                self.viewer_can_merge_as_admin,
            ),
            stack: self.stack.zip(self.stack_entry).map(|(stack, entry)| {
                PullRequestStackMembership {
                    number: stack.number,
                    position: entry.position,
                    size: stack.size,
                    base_ref: stack.base_ref_name,
                }
            }),
            labels: self
                .labels
                .nodes
                .into_iter()
                .flatten()
                .map(|label| Label {
                    name: label.name,
                    color: label.color,
                })
                .collect(),
            assignees: self
                .assignees
                .nodes
                .into_iter()
                .flatten()
                .map(ApiUser::into_domain)
                .collect(),
            requested_reviewers: Vec::new(),
            requested_teams: Vec::new(),
            checks_summary: self
                .status_check_rollup
                .map(checks_summary_from_graphql_rollup)
                .unwrap_or_default(),
            unresolved_threads: 0,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

impl GraphQlPullRequestEnrichmentNode {
    fn is_pull_request(&self) -> bool {
        self.typename.as_deref() == Some("PullRequest") || self.id.is_some()
    }

    fn into_domain(self) -> Result<PullRequestEnrichment> {
        Ok(PullRequestEnrichment {
            node_id: required_graphql_field(self.id, "id")?,
            review_decision: self
                .review_decision
                .as_deref()
                .and_then(map_review_decision),
            merge_state: self.merge_state_status.as_deref().map(map_merge_state),
            checks_summary: self
                .status_check_rollup
                .map(checks_summary_from_graphql_rollup)
                .unwrap_or_default(),
            merge_capabilities: map_merge_capabilities(
                self.is_merge_queue_enabled,
                self.is_in_merge_queue,
                self.auto_merge_request.is_some(),
                self.repository.as_ref().is_some_and(|repository| {
                    viewer_can_queue(repository.viewer_permission.as_deref())
                }),
                self.viewer_can_merge_as_admin,
            ),
        })
    }
}

fn required_graphql_field<T>(value: Option<T>, label: &str) -> Result<T> {
    value.ok_or_else(|| GitHubError::Mapping(format!("missing GraphQL pull request {label}")))
}

fn map_review_decision(decision: &str) -> Option<ReviewDecision> {
    match decision.to_ascii_lowercase().as_str() {
        "approved" => Some(ReviewDecision::Approved),
        "changes_requested" => Some(ReviewDecision::ChangesRequested),
        "review_required" => Some(ReviewDecision::ReviewRequired),
        _ => None,
    }
}

fn map_merge_capabilities(
    is_merge_queue_enabled: Option<bool>,
    is_in_merge_queue: bool,
    auto_merge_enabled: bool,
    viewer_can_queue: bool,
    viewer_can_merge_as_admin: bool,
) -> PullRequestMergeCapabilities {
    let queue_state = if is_in_merge_queue {
        MergeQueueState::Queued
    } else {
        match is_merge_queue_enabled {
            Some(true) => MergeQueueState::Enabled,
            Some(false) => MergeQueueState::Disabled,
            None => MergeQueueState::Unknown,
        }
    };

    PullRequestMergeCapabilities {
        queue_state,
        auto_merge_enabled,
        viewer_can_queue,
        viewer_can_merge_as_admin,
    }
}

fn viewer_can_queue(viewer_permission: Option<&str>) -> bool {
    matches!(viewer_permission, Some("WRITE" | "MAINTAIN" | "ADMIN"))
}

fn checks_summary_from_graphql_rollup(rollup: GraphQlStatusCheckRollup) -> ChecksSummary {
    let contexts = rollup.contexts;
    let mut summary = ChecksSummary {
        total: contexts.total_count,
        ..ChecksSummary::default()
    };
    for entry in contexts.check_run_counts_by_state.into_iter().flatten() {
        match entry.state.as_str() {
            "SUCCESS" => summary.passed += entry.count,
            "NEUTRAL" | "SKIPPED" => summary.skipped += entry.count,
            "ACTION_REQUIRED" | "CANCELLED" | "COMPLETED" | "FAILURE" | "STALE"
            | "STARTUP_FAILURE" | "TIMED_OUT" => summary.failed += entry.count,
            _ => {}
        }
    }
    for entry in contexts
        .status_context_counts_by_state
        .into_iter()
        .flatten()
    {
        match entry.state.as_str() {
            "SUCCESS" => summary.passed += entry.count,
            "ERROR" | "FAILURE" => summary.failed += entry.count,
            _ => {}
        }
    }
    summary.pending = summary
        .total
        .saturating_sub(summary.passed + summary.failed + summary.skipped);
    summary
}
