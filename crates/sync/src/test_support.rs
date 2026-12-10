use std::path::PathBuf;

use chrono::{DateTime, TimeZone, Utc};
use harbor_domain::{ChecksSummary, PullRequest, test_fixtures::pull_request_numbered};
use harbor_storage::{AccountCache, SqliteStore, StorageConfig};

pub(crate) struct TemporaryStore {
    pub(crate) store: AccountCache,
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
    PullRequest {
        checks_summary: ChecksSummary::default(),
        ..pull_request_numbered(number)
    }
}

/// A pull request whose only check is still running, created and updated at `time(1)`.
pub(crate) fn pending_pull_request(number: u64) -> PullRequest {
    PullRequest {
        checks_summary: ChecksSummary {
            total: 1,
            pending: 1,
            ..ChecksSummary::default()
        },
        created_at: Some(time(1)),
        updated_at: Some(time(1)),
        ..pull_request_numbered(number)
    }
}

pub(crate) fn time(minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 5, 1, 10, minute, 0)
        .single()
        .expect("valid test time")
}
