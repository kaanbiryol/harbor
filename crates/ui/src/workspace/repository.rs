use std::sync::Arc;

use gpui::Context;
use harbor_domain::RepoId;
use harbor_storage::RecentRepository;

use crate::{load_status::LoadStatus, workspace::AppView};
use harbor_github::GitHubApi;

impl AppView {
    pub(super) fn load_repository_preferences(&mut self, cx: &mut Context<Self>) {
        let configured_repo = self.repository_state.configured_repo_cloned();
        let Some(store) = self.storage() else {
            self.repository_state.finish_loading();
            if self.repository_state.error().is_none() {
                self.fail_storage("storage was not initialized", cx);
            }
            self.set_status("Failed to initialize repository storage".to_string(), cx);
            return;
        };
        self.repository_state.start_loading();

        let task = self.spawn_in_session(
            "failed to update repository store state",
            async move {
                store
                    .load_stored_repositories(configured_repo)
                    .await
                    .map(|load| (store, load))
            },
            |view, result, cx| match result {
                Ok((store, load)) => {
                    let last_selected_repository = load.last_selected_repository.clone();
                    view.set_storage(store, cx);

                    if !view.github_api.has_auth() {
                        view.show_github_sign_in_required(cx);
                        return;
                    }

                    view.apply_stored_repositories(
                        load.pinned_repositories,
                        load.recent_repositories,
                        load.repositories_with_local_paths,
                        cx,
                    );
                    if let Some(repository) = view.repository_state.configured_repo_cloned() {
                        view.record_selected_repository(repository, cx);
                    } else if let Some(repository) = last_selected_repository {
                        view.load_repository_pull_requests_from_cache(
                            repository,
                            view.pull_request_inbox.mode(),
                            cx,
                        );
                    }

                    // The sidebar counts come with it, and nothing else loads it when
                    // refreshing is manual.
                    if matches!(view.account.for_you.load, LoadStatus::Idle) {
                        view.refresh_for_you(cx);
                    }
                    view.refresh_repositories_from_github(cx);
                }
                Err(error) => {
                    view.fail_storage(error.to_string(), cx);
                    view.set_status("Failed to initialize repository storage".to_string(), cx);
                }
            },
            cx,
        );
        self.tasks.set_repository_task(task);
    }

    fn refresh_repositories_from_github(&mut self, cx: &mut Context<Self>) {
        self.repository_state.start_loading();
        let github_api = self.github_api_for_request();

        let task = self.spawn_in_session(
            "failed to update repository refresh state",
            refresh_repositories(github_api),
            |view, load, cx| {
                view.repository_state.finish_loading();

                let repository_error = load.repository_error.clone();
                if let Some(error) = load.repository_error {
                    view.repository_state.set_error(error);
                } else if let Some(notice) = load.repository_notice {
                    view.repository_state.set_notice(notice);
                } else {
                    view.repository_state.clear_error();
                    view.repository_state.clear_notice();
                }
                view.repository_state
                    .replace_fetched_repositories(load.repositories);
                let repository_count = view.repository_state.repositories().len();

                if !view.repository_state.has_configured_repo()
                    && !view.pull_request_inbox.load.is_loading()
                    && view.pull_request_inbox.rows().is_empty()
                {
                    let status = match (repository_count, repository_error) {
                        (0, Some(error)) => Some(error),
                        (0, None) => Some(
                            "No repositories found. Type owner/repo to open a repository"
                                .to_string(),
                        ),
                        (_, Some(_)) => Some(
                            "GitHub refresh failed; showing pinned repositories only".to_string(),
                        ),
                        (_, None) => None,
                    };
                    if let Some(status) = status {
                        view.set_status(status, cx);
                    }
                }
            },
            cx,
        );
        self.tasks.set_repository_task(task);
    }

    fn apply_stored_repositories(
        &mut self,
        pinned_repositories: Vec<RecentRepository>,
        recent_repositories: Vec<RepoId>,
        repositories_with_local_paths: Vec<RecentRepository>,
        cx: &mut Context<Self>,
    ) {
        for repository in repositories_with_local_paths {
            if let Some(local_path) = repository.local_path {
                self.set_repository_local_path(repository.id, local_path, cx);
            }
        }
        self.repository_state.restore_pinned(
            pinned_repositories
                .into_iter()
                .map(|repository| repository.id)
                .collect(),
        );
        self.repository_state.restore_recent(recent_repositories);
    }

    /// Runs `write` after the repository writes before it. Most of them store a whole list, so
    /// an older one landing last would bring back what the user changed since.
    fn write_repositories(
        &mut self,
        context: &'static str,
        write: impl Future<Output = harbor_storage::Result<()>> + Send + 'static,
        apply: impl FnOnce(&mut Self, harbor_storage::Result<()>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let previous = self.repository_state.write_task.take();
        let task = self.spawn_in_session(
            context,
            async move {
                if let Some(previous) = previous {
                    previous.await;
                }
                write.await
            },
            apply,
            cx,
        );
        self.repository_state.write_task = Some(task);
    }

    pub(in crate::workspace) fn toggle_repository_pin(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        let pinned = !self.repository_state.is_pinned(&repository);
        self.repository_state.set_pinned(repository.clone(), pinned);
        let Some(store) = self.storage() else {
            cx.notify();
            return;
        };

        self.write_repositories(
            "failed to update repository pin",
            {
                let repository = repository.clone();
                let recent = self.repository_state.recent_repositories().to_vec();
                async move {
                    store.set_repository_pinned(&repository, pinned).await?;
                    store.save_recent_repositories(&recent).await
                }
            },
            move |view, result, cx| {
                let action = if pinned { "pin" } else { "unpin" };
                match result {
                    Ok(()) => view.set_status(
                        format!(
                            "{} {}",
                            if pinned { "Pinned" } else { "Unpinned" },
                            repository.full_name()
                        ),
                        cx,
                    ),
                    Err(error) => {
                        view.repository_state
                            .set_pinned(repository.clone(), !pinned);
                        view.report_error(
                            format!("Failed to {action} {}: {error}", repository.full_name()),
                            cx,
                        );
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    pub(in crate::workspace) fn move_pinned_repository(
        &mut self,
        repository: &RepoId,
        target: &RepoId,
        cx: &mut Context<Self>,
    ) {
        if !self
            .repository_state
            .move_pinned_repository(repository, target)
        {
            return;
        }
        cx.notify();
        let Some(store) = self.storage() else {
            return;
        };
        let order = self
            .repository_state
            .pinned_repositories()
            .cloned()
            .collect::<Vec<_>>();

        self.write_repositories(
            "failed to save the repository order",
            async move { store.set_pinned_repository_order(&order).await },
            |view, result, cx| {
                if let Err(error) = result {
                    view.report_error(format!("Failed to save the repository order: {error}"), cx);
                }
            },
            cx,
        );
    }

    pub(in crate::workspace) fn remove_recent_repository(
        &mut self,
        repository: &RepoId,
        cx: &mut Context<Self>,
    ) {
        self.repository_state.remove_recent(repository);
        cx.notify();
        let Some(store) = self.storage() else {
            return;
        };
        let recent = self.repository_state.recent_repositories().to_vec();

        self.write_repositories(
            "failed to save the recent repositories",
            async move { store.save_recent_repositories(&recent).await },
            |view, result, cx| {
                if let Err(error) = result {
                    view.report_error(
                        format!("Failed to save the recent repositories: {error}"),
                        cx,
                    );
                }
            },
            cx,
        );
    }

    pub(in crate::workspace) fn record_selected_repository(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        self.remember_repository(repository.clone());
        self.repository_state.add_recent(repository.clone());

        let Some(store) = self.storage() else {
            return;
        };
        let recent = self.repository_state.recent_repositories().to_vec();

        self.write_repositories(
            "failed to update repository write state",
            async move {
                store.record_repository(&repository).await?;
                store.save_recent_repositories(&recent).await
            },
            |view, result, cx| {
                if let Err(error) = result {
                    view.report_error(format!("Failed to remember the repository: {error}"), cx);
                }
            },
            cx,
        );
    }

    pub(in crate::workspace) fn open_typed_repository_from_switcher(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        if !self.github_api.has_auth() {
            self.show_github_sign_in_required(cx);
            cx.notify();
            return;
        }

        let github_api = self.github_api_for_request();
        let requested_repository = repository.clone();
        self.repository_state.start_loading();
        self.set_progress_status(format!("Opening repository {}", repository.full_name()), cx);

        let task = self.spawn_in_session(
            "failed to update repository lookup state",
            async move { github_api.get_repository(&repository).await },
            move |view, result, cx| {
                view.repository_state.finish_loading();
                match result {
                    Ok(repository) => {
                        view.repository_state.clear_error();
                        view.repository_state.clear_notice();
                        view.status.clear();
                        view.select_repository_from_switcher(repository, cx);
                    }
                    Err(error) => {
                        let repository = requested_repository.full_name();
                        let error = format!("failed to open repository {repository}: {error}");
                        view.repository_state.set_error(error.clone());
                        view.report_error(error, cx);
                    }
                }
            },
            cx,
        );
        self.tasks.set_repository_lookup_task(task);
    }
}

struct RepositoryRefresh {
    repositories: Vec<RepoId>,
    repository_error: Option<String>,
    repository_notice: Option<String>,
}

async fn refresh_repositories(github_api: Arc<dyn GitHubApi>) -> RepositoryRefresh {
    let mut repositories = Vec::new();
    let mut repository_notice = None;
    let repository_error = match github_api.list_repositories().await {
        Ok(repository_list) => {
            let refreshed_repository_count = repository_list.repositories.len();
            if repository_list.possibly_limited {
                repository_notice = Some(format!(
                    "Showing {refreshed_repository_count} GitHub repositories. Type owner/repo to open another."
                ));
            }
            repositories = repository_list.repositories;
            None
        }
        Err(error) => Some(format!("failed to load repositories from GitHub: {error}")),
    };

    RepositoryRefresh {
        repositories,
        repository_error,
        repository_notice,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::TestAppContext;
    use harbor_github::RepositoryList;
    use harbor_storage::{SqliteStore, StorageConfig};

    use super::*;
    use crate::workspace::{
        MainView,
        test_support::{FakeGitHubApi, init_workspace_service_test},
    };

    #[gpui::test]
    async fn a_typed_repository_opens_from_for_you_and_keeps_the_list_loading(
        cx: &mut TestAppContext,
    ) {
        let typed = RepoId::new("acme", "typed");
        let listed = RepoId::new("acme", "listed");
        let api = Arc::new(FakeGitHubApi::default());
        api.push_repositories(Ok(RepositoryList {
            repositories: vec![listed.clone()],
            possibly_limited: false,
        }));
        api.push_repository_lookup(Ok(typed.clone()));
        let (view, cx) = init_workspace_service_test(cx, api);

        view.update(cx, |view, cx| {
            view.show_main_view(MainView::ForYou, cx);
            view.refresh_repositories_from_github(cx);
            view.open_typed_repository_from_switcher(typed.clone(), cx);
        });
        cx.run_until_parked();

        view.read_with(cx, |view, _| {
            assert!(view.is_main_view_open(MainView::PullRequests));
            assert_eq!(view.current_repository(), Some(&typed));
            assert!(view.repository_state.repositories().contains(&listed));
        });
    }

    #[gpui::test(iterations = 5)]
    async fn repository_writes_land_in_the_order_they_were_made(cx: &mut TestAppContext) {
        // SQLite wakes futures from threads outside GPUI's test dispatcher.
        cx.executor().allow_parking();
        let directory = std::env::temp_dir().join(format!(
            "harbor-repository-writes-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("test time")
                .as_nanos()
        ));
        let database_path = directory.join("harbor.sqlite3");
        let store = cx
            .background_executor
            .spawn(async move { SqliteStore::connect(StorageConfig { database_path }).await })
            .await
            .expect("connect the test database");
        let (view, cx) = init_workspace_service_test(cx, Arc::new(FakeGitHubApi::default()));

        let repository = |index: usize| RepoId::new("acme", format!("app-{index}"));
        view.update(cx, |view, cx| {
            view.set_storage(store.clone(), cx);
            for index in 0..20 {
                view.record_selected_repository(repository(index), cx);
            }
            view.remove_recent_repository(&repository(18), cx);
        });
        view.update(cx, |view, _| view.repository_state.write_task.take())
            .expect("the last write")
            .await;

        let stored = cx
            .background_executor
            .spawn(async move { store.load_stored_repositories(None).await })
            .await
            .expect("load the repositories");
        assert_eq!(stored.last_selected_repository, Some(repository(19)));
        assert_eq!(stored.recent_repositories, [19, 17, 16, 15].map(repository));
        std::fs::remove_dir_all(directory).expect("remove the test database");
    }
}
