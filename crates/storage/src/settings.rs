use harbor_domain::{RepoId, in_progress::SavedPullRequest, preferences::GitHubAuthSource};
use sqlx::Row;

use crate::{AccountCache, Result, SqliteStore};

const GITHUB_AUTH_SOURCE_SETTING_KEY: &str = "github.auth_source";
const RECENT_REPOSITORIES_SETTING_KEY: &str = "sidebar.recent_repositories";

impl SqliteStore {
    pub async fn load_github_auth_source(&self) -> Result<Option<GitHubAuthSource>> {
        Ok(self
            .load_app_setting(GITHUB_AUTH_SOURCE_SETTING_KEY)
            .await?
            .and_then(|value| auth_source_from_setting(&value)))
    }

    pub async fn save_github_auth_source(&self, source: GitHubAuthSource) -> Result<()> {
        self.save_app_setting(GITHUB_AUTH_SOURCE_SETTING_KEY, auth_source_setting(source))
            .await
    }

    pub async fn delete_github_auth_source(&self) -> Result<()> {
        self.delete_app_setting(GITHUB_AUTH_SOURCE_SETTING_KEY)
            .await
    }

    pub async fn load_preferences(&self) -> Result<harbor_domain::preferences::AppPreferences> {
        let mut preferences: harbor_domain::preferences::AppPreferences = self
            .load_app_setting("preferences")
            .await?
            .map(|value| serde_json::from_str(&value))
            .transpose()?
            .unwrap_or_default();
        preferences.normalize();
        Ok(preferences)
    }

    pub async fn save_preferences(
        &self,
        preferences: &harbor_domain::preferences::AppPreferences,
    ) -> Result<()> {
        self.save_app_setting("preferences", &serde_json::to_string(preferences)?)
            .await
    }

    /// The unpinned repositories the sidebar lists, most recently opened first.
    pub async fn load_recent_repositories(&self) -> Result<Vec<RepoId>> {
        Ok(self
            .load_app_setting(RECENT_REPOSITORIES_SETTING_KEY)
            .await?
            .map(|value| serde_json::from_str(&value))
            .transpose()?
            .unwrap_or_default())
    }

    pub async fn save_recent_repositories(&self, repositories: &[RepoId]) -> Result<()> {
        self.save_app_setting(
            RECENT_REPOSITORIES_SETTING_KEY,
            &serde_json::to_string(repositories)?,
        )
        .await
    }

    pub async fn load_app_setting(&self, key: &str) -> Result<Option<String>> {
        let row = sqlx::query(
            "SELECT value
             FROM app_settings
             WHERE key = ?1",
        )
        .bind(key)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|row| row.get::<String, _>("value")))
    }

    pub async fn save_app_setting(&self, key: &str, value: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO app_settings (key, value, updated_at)
             VALUES (?1, ?2, unixepoch())
             ON CONFLICT(key) DO UPDATE SET
                value = excluded.value,
                updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    pub async fn delete_app_setting(&self, key: &str) -> Result<()> {
        sqlx::query(
            "DELETE FROM app_settings
             WHERE key = ?1",
        )
        .bind(key)
        .execute(&self.pool)
        .await?;

        Ok(())
    }
}

impl AccountCache {
    /// The pull requests the account is in the middle of, most recently opened first.
    pub async fn load_in_progress(&self) -> Result<Vec<SavedPullRequest>> {
        Ok(self
            .settings()
            .load_app_setting(&self.in_progress_key())
            .await?
            .map(|value| serde_json::from_str(&value))
            .transpose()?
            .unwrap_or_default())
    }

    pub async fn save_in_progress(&self, pull_requests: &[SavedPullRequest]) -> Result<()> {
        self.settings()
            .save_app_setting(
                &self.in_progress_key(),
                &serde_json::to_string(pull_requests)?,
            )
            .await
    }

    fn in_progress_key(&self) -> String {
        format!("in_progress.{}", self.account)
    }

    fn settings(&self) -> SqliteStore {
        SqliteStore {
            pool: self.pool.clone(),
        }
    }
}

fn auth_source_setting(source: GitHubAuthSource) -> &'static str {
    match source {
        GitHubAuthSource::OAuth => "oauth",
        GitHubAuthSource::GhCli => "gh_cli",
    }
}

fn auth_source_from_setting(value: &str) -> Option<GitHubAuthSource> {
    match value.trim() {
        "oauth" => Some(GitHubAuthSource::OAuth),
        "gh_cli" => Some(GitHubAuthSource::GhCli),
        _ => None,
    }
}
