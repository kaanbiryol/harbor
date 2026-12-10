use std::path::PathBuf;

use harbor_domain::RepoId;
use sqlx::{Row, sqlite::SqliteRow};

use super::RecentRepository;

pub(super) fn recent_repositories_from_rows(rows: Vec<SqliteRow>) -> Vec<RecentRepository> {
    rows.into_iter()
        .map(|row| RecentRepository {
            id: RepoId::new(row.get::<String, _>("owner"), row.get::<String, _>("name")),
            pinned: row.get::<i64, _>("pinned") != 0,
            local_path: row
                .get::<Option<String>, _>("local_path")
                .map(PathBuf::from),
        })
        .collect()
}
