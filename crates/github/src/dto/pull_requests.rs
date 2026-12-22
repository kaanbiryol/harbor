use chrono::{DateTime, Utc};
use harbor_domain::{
    ChecksSummary, DiffFile, FileStatus, FileViewedState, Label, MergeState, PullRequest,
    PullRequestCommit, PullRequestMergeCapabilities, PullRequestState, PullRequestTeam, RepoId,
};
use serde::Deserialize;
use serde_json::Value;

use super::{ApiUser, from_json};
use crate::{GitHubError, Result};

mod file_viewed_states;
mod search;
mod stacks;
mod viewer;
pub(crate) use search::*;
pub(crate) use stacks::*;
pub(crate) use viewer::*;

pub(crate) use file_viewed_states::*;

#[derive(Debug, Deserialize)]
struct ApiPullRequest {
    #[serde(default)]
    node_id: String,
    number: u64,
    title: String,
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    state: String,
    #[serde(default)]
    draft: bool,
    user: Option<ApiUser>,
    #[serde(default)]
    stack: Option<ApiStackMembership>,
    head: ApiRef,
    base: ApiRef,
    #[serde(default)]
    labels: Vec<ApiLabel>,
    #[serde(default)]
    assignees: Vec<ApiUser>,
    #[serde(default)]
    requested_reviewers: Vec<ApiUser>,
    #[serde(default)]
    requested_teams: Vec<ApiTeam>,
    #[serde(default)]
    merged: Option<bool>,
    #[serde(default)]
    mergeable_state: Option<String>,
    #[serde(default)]
    created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
struct ApiPullRequestCommit {
    sha: String,
    commit: ApiCommitDetails,
    author: Option<ApiUser>,
}

#[derive(Debug, Deserialize)]
struct ApiCommitDetails {
    message: String,
    author: Option<ApiCommitAuthor>,
}

#[derive(Debug, Deserialize)]
struct ApiCommitAuthor {
    name: String,
    date: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
struct ApiRef {
    #[serde(rename = "ref")]
    name: String,
    #[serde(default)]
    sha: String,
    #[serde(default)]
    repo: Option<ApiRefRepository>,
}

#[derive(Debug, Deserialize, PartialEq)]
struct ApiRefRepository {
    full_name: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct ApiLabel {
    name: String,
    color: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiTeam {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    slug: String,
}

#[derive(Debug, Deserialize)]
struct ApiDiffFile {
    filename: String,
    #[serde(default)]
    previous_filename: Option<String>,
    status: String,
    additions: u32,
    deletions: u32,
    changes: u32,
    #[serde(default)]
    patch: Option<String>,
}

pub fn pull_requests_from_value(repo: RepoId, value: Value) -> Result<Vec<PullRequest>> {
    let pulls: Vec<ApiPullRequest> = from_json(value)?;

    Ok(pulls
        .into_iter()
        .map(|pull| pull.into_domain(repo.clone()))
        .collect())
}

pub fn pull_request_from_value(repo: RepoId, value: Value) -> Result<PullRequest> {
    let pull: ApiPullRequest = from_json(value)?;

    Ok(pull.into_domain(repo))
}

pub fn pull_request_commits_from_value(value: Value) -> Result<Vec<PullRequestCommit>> {
    let commits: Vec<ApiPullRequestCommit> = from_json(value)?;

    Ok(commits
        .into_iter()
        .map(|commit| PullRequestCommit {
            sha: commit.sha,
            message: commit.commit.message,
            author: commit
                .author
                .as_ref()
                .map(|author| author.login.clone())
                .or_else(|| {
                    commit
                        .commit
                        .author
                        .as_ref()
                        .map(|author| author.name.clone())
                })
                .unwrap_or_else(|| "ghost".to_string()),
            author_avatar_url: commit.author.and_then(|author| author.avatar_url),
            authored_at: commit.commit.author.and_then(|author| author.date),
        })
        .collect())
}

pub fn diff_files_from_value(value: Value) -> Result<Vec<DiffFile>> {
    let files: Vec<ApiDiffFile> = from_json(value)?;

    Ok(files.into_iter().map(ApiDiffFile::into_domain).collect())
}

impl ApiPullRequest {
    fn into_domain(self, repo: RepoId) -> PullRequest {
        let (author, author_avatar_url) = self
            .user
            .map(|user| (user.login, user.avatar_url))
            .unwrap_or_else(|| ("ghost".to_string(), None));
        // A deleted fork leaves the head without a repository.
        let is_cross_repository = self.head.repo != self.base.repo;

        PullRequest {
            repo,
            node_id: self.node_id,
            number: self.number,
            title: self.title,
            body: self.body,
            author,
            author_avatar_url,
            url: self.html_url,
            state: map_pull_request_state(&self.state, self.merged),
            is_draft: self.draft,
            head_ref: self.head.name,
            base_ref: self.base.name,
            head_sha: self.head.sha,
            is_cross_repository,
            review_decision: None,
            merge_state: self
                .mergeable_state
                .as_deref()
                .map(map_merge_state)
                .or(Some(MergeState::Unknown)),
            merge_capabilities: PullRequestMergeCapabilities::default(),
            stack: self.stack.map(ApiStackMembership::into_domain),
            labels: self.labels.into_iter().map(ApiLabel::into_domain).collect(),
            assignees: self
                .assignees
                .into_iter()
                .map(ApiUser::into_domain)
                .collect(),
            requested_reviewers: self
                .requested_reviewers
                .into_iter()
                .map(ApiUser::into_domain)
                .collect(),
            requested_teams: self
                .requested_teams
                .into_iter()
                .filter_map(ApiTeam::into_domain)
                .collect(),
            checks_summary: ChecksSummary::default(),
            unresolved_threads: 0,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

impl ApiLabel {
    pub(super) fn into_domain(self) -> Label {
        Label {
            name: self.name,
            color: self.color,
        }
    }
}

impl ApiTeam {
    fn into_domain(self) -> Option<PullRequestTeam> {
        let slug = self.slug.trim().to_string();
        let name = self.name.unwrap_or_else(|| slug.clone()).trim().to_string();
        if name.is_empty() && slug.is_empty() {
            None
        } else {
            Some(PullRequestTeam {
                name: if name.is_empty() { slug.clone() } else { name },
                slug,
            })
        }
    }
}

impl ApiDiffFile {
    fn into_domain(self) -> DiffFile {
        DiffFile {
            path: self.filename,
            previous_path: self.previous_filename,
            status: map_file_status(&self.status),
            additions: self.additions,
            deletions: self.deletions,
            changes: self.changes,
            patch: self.patch,
            viewed_state: FileViewedState::Unviewed,
        }
    }
}

fn map_pull_request_state(state: &str, merged: Option<bool>) -> PullRequestState {
    if merged.unwrap_or(false) || state.eq_ignore_ascii_case("merged") {
        PullRequestState::Merged
    } else if state.eq_ignore_ascii_case("closed") {
        PullRequestState::Closed
    } else {
        PullRequestState::Open
    }
}

fn map_merge_state(state: &str) -> MergeState {
    match state.to_ascii_lowercase().as_str() {
        "clean" | "unstable" | "has_hooks" => MergeState::Clean,
        "dirty" => MergeState::Dirty,
        "blocked" => MergeState::Blocked,
        "behind" => MergeState::Behind,
        _ => MergeState::Unknown,
    }
}

fn map_file_status(status: &str) -> FileStatus {
    match status {
        "added" => FileStatus::Added,
        "modified" => FileStatus::Modified,
        "removed" => FileStatus::Removed,
        "renamed" => FileStatus::Renamed,
        "copied" => FileStatus::Copied,
        "changed" => FileStatus::Changed,
        "unchanged" => FileStatus::Unchanged,
        _ => FileStatus::Modified,
    }
}

#[cfg(test)]
mod tests;
