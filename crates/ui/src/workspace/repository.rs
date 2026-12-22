use std::sync::Arc;

use gpui::Context;
use harbor_domain::RepoId;
use harbor_storage::RecentRepository;

use crate::workspace::AppView;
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

                    let current_repository = view.current_repository().cloned();
                    let repositories = view
                        .repository_state
                        .sidebar_repositories()
                        .filter(|repository| Some(*repository) != current_repository.as_ref())
                        .cloned()
                        .collect();
                    view.prefetch_repository_signals(repositories, cx);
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

    pub(in crate::workspace) fn toggle_repository_pin(
        &mut self,
        repository: RepoId,
        cx: &mut Context<Self>,
    ) {
        let pinned = !self.repository_state.is_pinned(&repository);
        self.repository_state.set_pinned(repository.clone(), pinned);
        if pinned {
            self.prefetch_repository_signals(vec![repository.clone()], cx);
        }
        let Some(store) = self.storage() else {
            cx.notify();
            return;
        };

        self.spawn_in_session(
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
        )
        .detach();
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

        self.spawn_in_session(
            "failed to save the repository order",
            async move { store.set_pinned_repository_order(&order).await },
            |view, result, cx| {
                if let Err(error) = result {
                    view.report_error(format!("Failed to save the repository order: {error}"), cx);
                }
            },
            cx,
        )
        .detach();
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

        self.spawn_in_session(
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
        )
        .detach();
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

        self.spawn_in_session(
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
        )
        .detach();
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
                        view.load_pull_requests(repository, cx);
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
        self.tasks.set_repository_task(task);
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
