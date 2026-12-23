use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use super::*;
use harbor_domain::{
    RepoId,
    in_progress::{InProgressList, PullRequestResume, SavedPullRequest},
    preferences::GitHubAuthSource,
    test_fixtures::{pull_request_numbered as pull_request, test_time},
};

#[test]
fn initializes_schema_at_current_version() {
    smol::block_on(async {
        let database_path = test_database_path("schema-version");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");

        assert_eq!(schema_version(&store).await, 5);

        cleanup_database(database_path);
    });
}

#[test]
fn upgrades_unversioned_database_without_losing_data() {
    smol::block_on(async {
        let database_path = test_database_path("unversioned-schema");
        let config = StorageConfig {
            database_path: database_path.clone(),
        };
        let store = SqliteStore::connect(config.clone())
            .await
            .expect("connect sqlite store");
        let repository = RepoId::new("acme", "app");
        store
            .set_repository_pinned(&repository, true)
            .await
            .expect("pin repository");
        sqlx::query("PRAGMA user_version = 0")
            .execute(&store.pool)
            .await
            .expect("mark database as unversioned");
        store.pool.close().await;

        let migrated_store = SqliteStore::connect(config)
            .await
            .expect("migrate sqlite store");
        let repositories = migrated_store
            .pinned_repositories()
            .await
            .expect("load repositories after migration");

        assert_eq!(schema_version(&migrated_store).await, 5);
        assert_eq!(repositories.len(), 1);
        assert_eq!(repositories[0].id, repository);

        cleanup_database(database_path);
    });
}

#[test]
fn rejects_database_from_newer_harbor_version() {
    smol::block_on(async {
        let database_path = test_database_path("newer-schema");
        let config = StorageConfig {
            database_path: database_path.clone(),
        };
        let store = SqliteStore::connect(config.clone())
            .await
            .expect("connect sqlite store");
        sqlx::query("PRAGMA user_version = 6")
            .execute(&store.pool)
            .await
            .expect("set newer schema version");
        store.pool.close().await;

        let error = SqliteStore::connect(config)
            .await
            .err()
            .expect("newer schema should be rejected");

        assert!(matches!(
            error,
            StorageError::UnsupportedSchemaVersion {
                found: 6,
                supported: 5
            }
        ));

        cleanup_database(database_path);
    });
}

#[test]
fn persists_only_pinned_repositories_for_the_switcher() {
    smol::block_on(async {
        let database_path = test_database_path("syncs-repositories");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let repository = RepoId::new("acme", "app");
        store
            .set_repository_pinned(&repository, true)
            .await
            .expect("pin repository");

        let repositories = store
            .pinned_repositories()
            .await
            .expect("load pinned repositories");

        assert_eq!(repositories.len(), 1);
        assert_eq!(repositories[0].id, repository);
        assert!(repositories[0].pinned);
        assert_eq!(repositories[0].local_path, None);

        cleanup_database(database_path);
    });
}

#[test]
fn keeps_pinned_repositories_in_their_saved_sidebar_order() {
    smol::block_on(async {
        let database_path = test_database_path("pinned-repository-order");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let [first, second, third] = ["zeta", "alpha", "mid"].map(|name| RepoId::new("acme", name));
        for repository in [&first, &second, &third] {
            store
                .set_repository_pinned(repository, true)
                .await
                .expect("pin repository");
        }
        let pinned_order = || async {
            store
                .pinned_repositories()
                .await
                .expect("load pinned repositories")
                .into_iter()
                .map(|repository| repository.id)
                .collect::<Vec<_>>()
        };

        assert_eq!(
            pinned_order().await,
            [first.clone(), second.clone(), third.clone()]
        );

        store
            .record_repository(&third)
            .await
            .expect("open repository");
        store
            .set_repository_pinned(&second, true)
            .await
            .expect("pin an already pinned repository");
        assert_eq!(
            pinned_order().await,
            [first.clone(), second.clone(), third.clone()]
        );

        store
            .set_pinned_repository_order(&[third.clone(), first.clone(), second.clone()])
            .await
            .expect("save sidebar order");
        assert_eq!(pinned_order().await, [third, first, second]);

        cleanup_database(database_path);
    });
}

#[test]
fn unpins_repository_without_retaining_it_in_the_switcher() {
    smol::block_on(async {
        let database_path = test_database_path("limits-repositories");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");

        let repository = RepoId::new("acme", "one");
        store
            .set_repository_pinned(&repository, true)
            .await
            .expect("pin repository");
        store
            .set_repository_pinned(&repository, false)
            .await
            .expect("unpin repository");

        let repositories = store
            .pinned_repositories()
            .await
            .expect("load pinned repositories");

        assert!(repositories.is_empty());

        cleanup_database(database_path);
    });
}

#[test]
fn records_last_selected_repository_when_repository_is_opened() {
    smol::block_on(async {
        let database_path = test_database_path("last-selected-repository");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let first_repository = RepoId::new("acme", "app");
        let second_repository = RepoId::new("zed", "editor");

        assert_eq!(
            store
                .last_selected_repository()
                .await
                .expect("load empty last selected repository"),
            None
        );

        store
            .record_repository(&first_repository)
            .await
            .expect("record first repository");
        assert_eq!(
            store
                .last_selected_repository()
                .await
                .expect("load first last selected repository"),
            Some(first_repository)
        );

        store
            .record_repository(&second_repository)
            .await
            .expect("record second repository");
        assert_eq!(
            store
                .last_selected_repository()
                .await
                .expect("load second last selected repository"),
            Some(second_repository)
        );

        cleanup_database(database_path);
    });
}

#[test]
fn recent_repositories_keep_their_order() {
    smol::block_on(async {
        let database_path = test_database_path("recent-repositories");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let recent = [RepoId::new("zed", "editor"), RepoId::new("acme", "app")];

        store
            .save_recent_repositories(&recent)
            .await
            .expect("save recent repositories");
        let stored = store
            .load_stored_repositories(None)
            .await
            .expect("load stored repositories");
        assert_eq!(stored.recent_repositories, recent);

        cleanup_database(database_path);
    });
}

#[test]
fn in_progress_pull_requests_belong_to_one_account() {
    smol::block_on(async {
        let database_path = test_database_path("in-progress");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let mut list = InProgressList::default();
        let pull_request = pull_request(1);
        list.work_on(&pull_request, test_time());
        let mut resume = PullRequestResume::default();
        resume.drafts.comment = "Not sent yet".to_string();
        let saved = [SavedPullRequest {
            entry: list.entries()[0].clone(),
            resume,
        }];

        store
            .for_account("Alice")
            .save_in_progress(&saved)
            .await
            .expect("save in-progress pull requests");

        let load = async |login| {
            store
                .for_account(login)
                .load_in_progress()
                .await
                .expect("load in-progress pull requests")
        };
        assert_eq!(load("alice").await, saved);
        assert_eq!(load("bob").await, []);

        cleanup_database(database_path);
    });
}

#[test]
fn saves_repository_local_path() {
    smol::block_on(async {
        let database_path = test_database_path("saves-local-path");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let repository = RepoId::new("acme", "app");
        let local_path = PathBuf::from("/tmp/acme-app");

        store
            .set_repository_local_path(&repository, &local_path)
            .await
            .expect("save local path");

        let repositories = store
            .repositories_with_local_paths()
            .await
            .expect("load repositories with local paths");

        assert_eq!(repositories.len(), 1);
        assert_eq!(repositories[0].id, repository);
        assert_eq!(
            repositories[0].local_path.as_deref(),
            Some(local_path.as_path())
        );

        cleanup_database(database_path);
    });
}

#[test]
fn saves_and_deletes_app_settings() {
    smol::block_on(async {
        let database_path = test_database_path("app-settings");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");

        assert_eq!(
            store
                .load_app_setting("github.auth_source")
                .await
                .expect("load missing setting"),
            None
        );

        store
            .save_app_setting("github.auth_source", "gh_cli")
            .await
            .expect("save setting");
        assert_eq!(
            store
                .load_app_setting("github.auth_source")
                .await
                .expect("load saved setting"),
            Some("gh_cli".to_string())
        );

        store
            .save_app_setting("github.auth_source", "oauth")
            .await
            .expect("update setting");
        assert_eq!(
            store
                .load_app_setting("github.auth_source")
                .await
                .expect("load updated setting"),
            Some("oauth".to_string())
        );

        store
            .delete_app_setting("github.auth_source")
            .await
            .expect("delete setting");
        assert_eq!(
            store
                .load_app_setting("github.auth_source")
                .await
                .expect("load deleted setting"),
            None
        );

        cleanup_database(database_path);
    });
}

#[test]
fn preferences_round_trip_and_accept_missing_fields() {
    use harbor_domain::preferences::{AppPreferences, InboxLayout, InboxSection, RefreshInterval};
    smol::block_on(async {
        let database_path = test_database_path("preferences");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect store");
        assert_eq!(
            store.load_preferences().await.expect("defaults"),
            AppPreferences::default()
        );
        let mut preferences = AppPreferences {
            code_font_size: 18.0,
            wrap_diff_lines: false,
            focused_refresh: RefreshInterval::Manual,
            background_refresh: RefreshInterval::OneHour,
            worktree_directory: Some(std::env::temp_dir().join("custom-worktrees")),
            ..AppPreferences::default()
        };
        preferences.notifications.approvals = false;
        let mut layout = InboxLayout::default();
        layout.order.rotate_right(1);
        layout.sections.set(InboxSection::Authored, false);
        preferences.set_inbox_layout(&RepoId::new("Acme", "app"), layout);
        preferences.for_you.sections.rotate_right(1);
        store
            .save_preferences(&preferences)
            .await
            .expect("save preferences");
        assert_eq!(
            store.load_preferences().await.expect("reload preferences"),
            preferences
        );
        assert_eq!(
            preferences.inbox_layout(&RepoId::new("acme", "APP")),
            layout
        );
        assert_eq!(
            preferences.inbox_layout(&RepoId::new("acme", "other")),
            InboxLayout::default()
        );
        store
            .save_app_setting(
                "preferences",
                r#"{"code_font_size":999,"notifications":{"enabled":false}}"#,
            )
            .await
            .expect("older settings");
        let loaded = store
            .load_preferences()
            .await
            .expect("load partial settings");
        assert_eq!(loaded.code_font_size, 24.0);
        assert!(loaded.wrap_diff_lines);
        assert!(!loaded.notifications.enabled);
        assert!(loaded.notifications.checks_failed);
        assert_eq!(loaded.focused_refresh, RefreshInterval::FiveMinutes);
        store
            .save_app_setting("preferences", "broken json")
            .await
            .expect("invalid settings");
        assert!(store.load_preferences().await.is_err());
        store.pool.close().await;
        cleanup_database(database_path);
    });
}

#[test]
fn saves_and_loads_detail_sections_independently() {
    smol::block_on(async {
        let database_path = test_database_path("pull-request-detail-cache");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let cache = store.for_account("octocat");
        let pull_request = pull_request(7);

        cache
            .save_pull_request_metadata(&pull_request)
            .await
            .expect("save metadata");
        cache
            .save_pull_request_check_runs(&pull_request.reference(), &pull_request.head_sha, &[])
            .await
            .expect("save checks");
        cache
            .save_pull_request_reviews(
                &pull_request.reference(),
                &pull_request.head_sha,
                &[],
                &[],
                &[],
            )
            .await
            .expect("save reviews");

        let cached_metadata = cache
            .load_pull_request_metadata(&pull_request.reference(), &pull_request.head_sha)
            .await
            .expect("load metadata");
        let cached_checks = cache
            .load_pull_request_check_runs(&pull_request.reference(), &pull_request.head_sha)
            .await
            .expect("load checks");
        let cached_reviews = cache
            .load_pull_request_reviews(&pull_request.reference(), &pull_request.head_sha)
            .await
            .expect("load reviews")
            .expect("cached review data");

        assert_eq!(cached_metadata, Some(pull_request));
        assert_eq!(cached_checks, Some(Vec::new()));
        assert!(cached_reviews.0.is_empty());
        assert!(cached_reviews.1.is_empty());
        assert!(cached_reviews.2.is_empty());

        cleanup_database(database_path);
    });
}

#[test]
fn invalid_detail_cache_rows_are_discarded() {
    smol::block_on(async {
        let database_path = test_database_path("invalid-detail-cache");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let cache = store.for_account("octocat");
        let pull_request = pull_request(7);

        cache
            .save_pull_request_metadata(&pull_request)
            .await
            .expect("save metadata");
        sqlx::query(
            "UPDATE pull_request_detail_cache
             SET data_json = 'not-json'
             WHERE owner = 'acme' AND name = 'app' AND number = 7 AND section = 'metadata'",
        )
        .execute(&store.pool)
        .await
        .expect("corrupt detail cache");

        let cached = cache
            .load_pull_request_metadata(&pull_request.reference(), &pull_request.head_sha)
            .await
            .expect("load invalid detail as cache miss");
        assert_eq!(cached, None);

        let remaining = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM pull_request_detail_cache
             WHERE owner = 'acme' AND name = 'app' AND number = 7 AND section = 'metadata'",
        )
        .fetch_one(&store.pool)
        .await
        .expect("count detail cache rows");
        assert_eq!(remaining, 0);

        cleanup_database(database_path);
    });
}

#[test]
fn saves_and_loads_http_cache_validator() {
    smol::block_on(async {
        let database_path = test_database_path("http-cache-validator");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");
        let cache = store.for_account("octocat");
        let validator = StoredHttpCacheValidator {
            etag: Some("\"abc\"".to_string()),
            last_modified: Some("Wed, 01 May 2026 10:00:00 GMT".to_string()),
        };

        cache
            .save_http_cache_validator("rest:acme/app:open", &validator)
            .await
            .expect("save validator");

        let cached = cache
            .load_http_cache_validator("rest:acme/app:open")
            .await
            .expect("load validator");

        assert_eq!(cached, Some(validator));

        cleanup_database(database_path);
    });
}

#[test]
fn account_caches_are_isolated() {
    smol::block_on(async {
        let database_path = test_database_path("account-cache");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .unwrap();
        let alice = store.for_account("Alice");
        let bob = store.for_account("bob");
        let pull_request = pull_request(42);
        let validator = StoredHttpCacheValidator {
            etag: Some("alice-etag".into()),
            last_modified: None,
        };
        alice
            .save_pull_request_metadata(&pull_request)
            .await
            .unwrap();
        alice
            .save_http_cache_validator("request", &validator)
            .await
            .unwrap();
        assert_eq!(
            bob.load_pull_request_metadata(&pull_request.reference(), &pull_request.head_sha)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            bob.load_http_cache_validator("request").await.unwrap(),
            None
        );
        assert_eq!(
            store
                .for_account("alice")
                .load_pull_request_metadata(&pull_request.reference(), &pull_request.head_sha)
                .await
                .unwrap(),
            Some(pull_request)
        );
        store.pool.close().await;
        cleanup_database(database_path);
    });
}

#[test]
fn account_migration_discards_unowned_cache_and_preserves_preferences() {
    smol::block_on(async {
        let database_path = test_database_path("legacy-account-cache");
        let config = StorageConfig {
            database_path: database_path.clone(),
        };
        let store = SqliteStore::connect(config.clone()).await.unwrap();
        let pull_request = pull_request(42);
        store
            .for_account("octocat")
            .save_pull_request_metadata(&pull_request)
            .await
            .unwrap();
        store
            .set_repository_pinned(&pull_request.repo, true)
            .await
            .unwrap();
        // Version 1 databases still had the sync state table that version 3 drops.
        sqlx::query("CREATE TABLE sync_target_state (target_key TEXT PRIMARY KEY)")
            .execute(&store.pool)
            .await
            .unwrap();
        sqlx::query("PRAGMA user_version = 1")
            .execute(&store.pool)
            .await
            .unwrap();
        store.pool.close().await;
        let migrated = SqliteStore::connect(config).await.unwrap();
        assert_eq!(
            migrated
                .for_account("octocat")
                .load_pull_request_metadata(&pull_request.reference(), &pull_request.head_sha)
                .await
                .unwrap(),
            None
        );
        assert_eq!(migrated.pinned_repositories().await.unwrap().len(), 1);
        migrated.pool.close().await;
        cleanup_database(database_path);
    });
}

#[test]
fn version_three_migration_drops_sync_state_and_unowned_cache_rows() {
    smol::block_on(async {
        let database_path = test_database_path("unowned-cache-rows");
        let config = StorageConfig {
            database_path: database_path.clone(),
        };
        let store = SqliteStore::connect(config.clone()).await.unwrap();
        let pull_request = pull_request(42);
        store
            .for_account("octocat")
            .save_pull_request_metadata(&pull_request)
            .await
            .unwrap();
        for statement in [
            "CREATE TABLE sync_target_state (target_key TEXT PRIMARY KEY)",
            "INSERT INTO pull_request_detail_cache
                (account, owner, name, number, head_sha, section, data_json, fetched_at)
             VALUES ('', 'acme', 'app', 42, 'sha', 'metadata', '{}', 0)",
            "INSERT INTO http_cache_validators (account, request_key, etag, updated_at)
             VALUES ('', 'request', 'etag', 0)",
            "PRAGMA user_version = 2",
        ] {
            sqlx::query(statement).execute(&store.pool).await.unwrap();
        }
        store.pool.close().await;

        let migrated = SqliteStore::connect(config).await.unwrap();

        assert_eq!(schema_version(&migrated).await, 5);
        let leftovers = sqlx::query_scalar::<_, i64>(
            "SELECT (SELECT COUNT(*) FROM pull_request_detail_cache WHERE account = '')
                + (SELECT COUNT(*) FROM http_cache_validators WHERE account = '')
                + (SELECT COUNT(*) FROM sqlite_master WHERE name = 'sync_target_state')",
        )
        .fetch_one(&migrated.pool)
        .await
        .unwrap();
        assert_eq!(leftovers, 0);
        assert_eq!(
            migrated
                .for_account("octocat")
                .load_pull_request_metadata(&pull_request.reference(), &pull_request.head_sha)
                .await
                .unwrap(),
            Some(pull_request)
        );
        migrated.pool.close().await;
        cleanup_database(database_path);
    });
}

#[test]
fn saving_a_new_head_drops_the_detail_of_earlier_heads() {
    smol::block_on(async {
        let database_path = test_database_path("earlier-heads");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .unwrap();
        let cache = store.for_account("octocat");
        let earlier = pull_request(42);
        let mut current = earlier.clone();
        current.head_sha = "new-head".to_string();
        let other = pull_request(43);
        for pull_request in [&earlier, &other, &current] {
            cache
                .save_pull_request_metadata(pull_request)
                .await
                .unwrap();
        }

        let reference = earlier.reference();
        assert_eq!(
            cache
                .load_pull_request_metadata(&reference, &earlier.head_sha)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            cache
                .load_pull_request_metadata(&reference, "new-head")
                .await
                .unwrap(),
            Some(current)
        );
        assert_eq!(
            cache
                .load_pull_request_metadata(&other.reference(), &other.head_sha)
                .await
                .unwrap(),
            Some(other)
        );
        store.pool.close().await;
        cleanup_database(database_path);
    });
}

#[test]
fn startup_prune_reads_the_fetched_at_index() {
    smol::block_on(async {
        let store = SqliteStore::connect(StorageConfig {
            database_path: test_database_path("prune-plan"),
        })
        .await
        .expect("connect sqlite store");

        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(
            "EXPLAIN QUERY PLAN DELETE FROM pull_request_detail_cache WHERE fetched_at < 0",
        )
        .fetch_all(&store.pool)
        .await
        .expect("read query plan");

        assert!(
            plan.iter()
                .any(|(_, _, _, step)| step.contains("pull_request_detail_cache_fetched_at")),
            "{plan:?}"
        );
    });
}

#[test]
fn startup_drops_detail_that_was_not_refreshed_for_a_month() {
    smol::block_on(async {
        let database_path = test_database_path("stale-detail");
        let config = StorageConfig {
            database_path: database_path.clone(),
        };
        let store = SqliteStore::connect(config.clone()).await.unwrap();
        let (stale, fresh) = (pull_request(42), pull_request(43));
        let cache = store.for_account("octocat");
        cache.save_pull_request_metadata(&stale).await.unwrap();
        cache.save_pull_request_metadata(&fresh).await.unwrap();
        sqlx::query(
            "UPDATE pull_request_detail_cache SET fetched_at = unixepoch() - 31 * 86400
             WHERE number = 42",
        )
        .execute(&store.pool)
        .await
        .unwrap();
        store.pool.close().await;

        let reopened = SqliteStore::connect(config).await.unwrap();
        let cache = reopened.for_account("octocat");

        assert_eq!(
            cache
                .load_pull_request_metadata(&stale.reference(), &stale.head_sha)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            cache
                .load_pull_request_metadata(&fresh.reference(), &fresh.head_sha)
                .await
                .unwrap(),
            Some(fresh)
        );
        reopened.pool.close().await;
        cleanup_database(database_path);
    });
}

fn test_database_path(name: &str) -> PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_nanos();
    std::env::temp_dir()
        .join(format!("harbor-storage-{name}-{suffix}"))
        .join("harbor.sqlite")
}

fn cleanup_database(database_path: PathBuf) {
    let Some(directory) = database_path.parent() else {
        return;
    };
    if let Err(error) = std::fs::remove_dir_all(directory) {
        eprintln!("failed to clean up test database: {error}");
    }
}

async fn schema_version(store: &SqliteStore) -> i64 {
    sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&store.pool)
        .await
        .expect("load schema version")
}

#[test]
fn github_auth_source_round_trips_and_ignores_unknown_values() {
    smol::block_on(async {
        let database_path = test_database_path("auth-source");
        let store = SqliteStore::connect(StorageConfig {
            database_path: database_path.clone(),
        })
        .await
        .expect("connect sqlite store");

        store
            .save_github_auth_source(GitHubAuthSource::GhCli)
            .await
            .expect("save auth source");
        assert_eq!(
            store.load_github_auth_source().await.expect("load"),
            Some(GitHubAuthSource::GhCli)
        );

        store
            .save_app_setting("github.auth_source", "unknown")
            .await
            .expect("save unknown value");
        assert_eq!(store.load_github_auth_source().await.expect("load"), None);
        cleanup_database(database_path);
    });
}
