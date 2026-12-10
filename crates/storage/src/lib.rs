use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use thiserror::Error;

/// How long cached pull request detail is kept without being refreshed. Opening a pull
/// request refreshes it, so this only drops what nobody looked at in that time.
const PULL_REQUEST_DETAIL_RETENTION: std::time::Duration =
    std::time::Duration::from_secs(30 * 24 * 60 * 60);

mod http_cache;
mod pull_request_cache;
mod repositories;
mod rows;
mod schema;
mod settings;
mod types;

pub use repositories::StoredRepositories;
pub use types::{
    PullRequestDetailSection, RecentRepository, StorageConfig, StoredHttpCacheValidator,
};

pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database schema version {found} is newer than the supported version {supported}")]
    UnsupportedSchemaVersion { found: i64, supported: i64 },
    #[error("storage operation failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("storage operation failed: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("storage operation failed: {0}")]
    Operation(String),
}

/// The app's database: local preferences and repositories. GitHub caches are reached through
/// `for_account`, so cached data always belongs to a known account.
#[derive(Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
}

/// One GitHub account's cached pull request data and HTTP validators.
#[derive(Clone)]
pub struct AccountCache {
    pool: SqlitePool,
    account: String,
}

impl SqliteStore {
    /// Scopes GitHub caches to a verified account.
    pub fn for_account(&self, login: &str) -> AccountCache {
        AccountCache {
            pool: self.pool.clone(),
            account: login.to_ascii_lowercase(),
        }
    }

    pub async fn connect(config: StorageConfig) -> Result<Self> {
        if let Some(parent) = config.database_path.parent() {
            smol::fs::create_dir_all(parent).await.map_err(|error| {
                StorageError::Operation(format!("failed to create storage directory: {error}"))
            })?;
        }

        let options = SqliteConnectOptions::new()
            .filename(&config.database_path)
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await?;
        let store = Self { pool };
        store.initialize_schema().await?;
        if let Err(error) = store.prune_unused_pull_request_detail().await {
            tracing::warn!(%error, "failed to prune cached pull request detail");
        }
        Ok(store)
    }

    /// Keeps the cache from growing with every pull request ever viewed.
    async fn prune_unused_pull_request_detail(&self) -> Result<()> {
        sqlx::query("DELETE FROM pull_request_detail_cache WHERE fetched_at < unixepoch() - ?1")
            .bind(PULL_REQUEST_DETAIL_RETENTION.as_secs() as i64)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
