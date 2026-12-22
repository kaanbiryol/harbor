use std::path::Path;

use harbor_domain::RepoId;
use sqlx::Row;

use super::{Result, SqliteStore, rows::recent_repositories_from_rows, types::RecentRepository};

pub struct StoredRepositories {
    pub pinned_repositories: Vec<RecentRepository>,
    pub recent_repositories: Vec<RepoId>,
    pub repositories_with_local_paths: Vec<RecentRepository>,
    pub last_selected_repository: Option<RepoId>,
}

impl SqliteStore {
    /// Records `configured_repository` when present; otherwise the last selected repository is
    /// restored.
    pub async fn load_stored_repositories(
        &self,
        configured_repository: Option<RepoId>,
    ) -> Result<StoredRepositories> {
        if let Some(repository) = configured_repository.as_ref() {
            self.record_repository(repository).await?;
        }
        let last_selected_repository = match configured_repository {
            Some(repository) => Some(repository),
            None => self.last_selected_repository().await?,
        };
        Ok(StoredRepositories {
            pinned_repositories: self.pinned_repositories().await?,
            recent_repositories: self.load_recent_repositories().await?,
            repositories_with_local_paths: self.repositories_with_local_paths().await?,
            last_selected_repository,
        })
    }

    pub async fn pinned_repositories(&self) -> Result<Vec<RecentRepository>> {
        let rows = sqlx::query(
            "SELECT owner, name, pinned, local_path
             FROM recent_repositories
             WHERE pinned = 1
             ORDER BY
                sidebar_position ASC,
                owner ASC,
                name ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(recent_repositories_from_rows(rows))
    }

    pub async fn repositories_with_local_paths(&self) -> Result<Vec<RecentRepository>> {
        let rows = sqlx::query(
            "SELECT owner, name, pinned, local_path
             FROM recent_repositories
             WHERE local_path IS NOT NULL",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(recent_repositories_from_rows(rows))
    }

    pub async fn last_selected_repository(&self) -> Result<Option<RepoId>> {
        let row = sqlx::query(
            "SELECT owner, name
             FROM last_selected_repository
             WHERE id = 1",
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|row| RepoId::new(row.get::<String, _>("owner"), row.get::<String, _>("name"))))
    }

    pub async fn set_repository_pinned(&self, repository: &RepoId, pinned: bool) -> Result<()> {
        // A newly pinned repository goes to the end of the sidebar; one already pinned stays put.
        sqlx::query(
            "INSERT INTO recent_repositories (owner, name, pinned, last_opened_at, sidebar_position)
             VALUES (
                ?1, ?2, ?3, unixepoch(),
                (SELECT COALESCE(MAX(sidebar_position) + 1, 0)
                 FROM recent_repositories
                 WHERE pinned = 1)
             )
             ON CONFLICT(owner, name) DO UPDATE SET
                sidebar_position = CASE
                    WHEN recent_repositories.pinned = 1 THEN recent_repositories.sidebar_position
                    ELSE excluded.sidebar_position
                END,
                pinned = excluded.pinned,
                last_opened_at = unixepoch()",
        )
        .bind(&repository.owner)
        .bind(&repository.name)
        .bind(i64::from(pinned))
        .execute(&self.pool)
        .await?;

        if !pinned {
            sqlx::query(
                "DELETE FROM recent_repositories
                 WHERE owner = ?1 AND name = ?2 AND pinned = 0 AND local_path IS NULL",
            )
            .bind(&repository.owner)
            .bind(&repository.name)
            .execute(&self.pool)
            .await?;
        }

        Ok(())
    }

    /// Saves the sidebar order of the pinned repositories, first to last.
    pub async fn set_pinned_repository_order(&self, repositories: &[RepoId]) -> Result<()> {
        let mut transaction = self.pool.begin().await?;
        for (position, repository) in (0_i64..).zip(repositories) {
            sqlx::query(
                "UPDATE recent_repositories
                 SET sidebar_position = ?3
                 WHERE owner = ?1 AND name = ?2",
            )
            .bind(&repository.owner)
            .bind(&repository.name)
            .bind(position)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn record_repository(&self, repository: &RepoId) -> Result<()> {
        sqlx::query(
            "INSERT INTO last_selected_repository (id, owner, name, updated_at)
             VALUES (1, ?1, ?2, unixepoch())
             ON CONFLICT(id) DO UPDATE SET
                owner = excluded.owner,
                name = excluded.name,
                updated_at = excluded.updated_at",
        )
        .bind(&repository.owner)
        .bind(&repository.name)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    pub async fn set_repository_local_path(
        &self,
        repository: &RepoId,
        local_path: &Path,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO recent_repositories (owner, name, pinned, last_opened_at, local_path)
             VALUES (?1, ?2, 0, unixepoch(), ?3)
             ON CONFLICT(owner, name) DO UPDATE SET
                local_path = excluded.local_path,
                last_opened_at = unixepoch()",
        )
        .bind(&repository.owner)
        .bind(&repository.name)
        .bind(local_path.to_string_lossy().as_ref())
        .execute(&self.pool)
        .await?;

        Ok(())
    }
}
