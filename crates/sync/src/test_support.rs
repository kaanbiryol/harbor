use std::path::PathBuf;

use chrono::{TimeZone, Utc};
use harbor_domain::{ChecksSummary, MergeState, PullRequest, PullRequestState, RepoId};
use harbor_storage::{SqliteStore, StorageConfig};

pub(crate) struct TemporaryStore {
    pub(crate) store: SqliteStore,
    directory: PathBuf,
}

impl TemporaryStore {
    pub(crate) async fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "harbor-sync-{name}-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let store = SqliteStore::connect(StorageConfig {
            database_path: directory.join("cache.sqlite"),
        })
        .await
        .expect("connect sqlite store")
        .for_account("octocat");
        Self { store, directory }
    }
}

impl Drop for TemporaryStore {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.directory) {
            eprintln!("failed to remove {}: {error}", self.directory.display());
        }
    }
}

pub(crate) fn pull_request(number: u64) -> PullRequest {
    let time = Utc.with_ymd_and_hms(2026, 5, 1, 10, 0, 0).single();
    PullRequest {
        repo: RepoId::new("acme", "app"),
        node_id: format!("pr-{number}"),
        number,
        title: "Add feature".to_string(),
        body: None,
        author: "octocat".to_string(),
        author_avatar_url: None,
        url: format!("https://github.com/acme/app/pull/{number}"),
        state: PullRequestState::Open,
        is_draft: false,
        head_ref: "feature".to_string(),
        base_ref: "main".to_string(),
        head_sha: "abc123".to_string(),
        review_decision: None,
        merge_state: Some(MergeState::Clean),
        merge_capabilities: Default::default(),
        stack: None,
        labels: Vec::new(),
        assignees: Vec::new(),
        requested_reviewers: Vec::new(),
        requested_teams: Vec::new(),
        checks_summary: ChecksSummary::default(),
        unresolved_threads: 0,
        created_at: time,
        updated_at: time,
    }
}
