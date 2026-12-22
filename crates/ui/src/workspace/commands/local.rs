use std::path::PathBuf;

use gpui::{AppContext, Context, PathPromptOptions, Window};
use harbor_domain::RepoId;

use crate::{
    actions::{CheckoutPullRequest, ChooseLocalCheckout},
    async_updates::SessionUpdateExt,
    workspace::AppView,
};

impl AppView {
    pub(in crate::workspace) fn choose_local_checkout(
        &mut self,
        _: &ChooseLocalCheckout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.current_repository().cloned() else {
            self.set_status(
                "Select a repository before choosing a local checkout".to_string(),
                cx,
            );
            return;
        };

        let selected_path = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(format!("Select local checkout for {}", repository.full_name()).into()),
        });
        let view = cx.entity().clone();

        cx.spawn_in(window, async move |_, window| {
            let result = selected_path.await;
            if let Err(error) = window.update(|_, cx| {
                view.update(cx, |view, cx| match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            view.validate_and_store_local_checkout(repository, path, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        view.report_error(format!("Could not choose local checkout: {error}"), cx)
                    }
                    Err(error) => {
                        view.report_error(format!("Folder picker was interrupted: {error}"), cx)
                    }
                })
            }) {
                crate::async_updates::log_entity_update_error(
                    "failed to start local checkout validation",
                    error,
                );
            }
        })
        .detach();
    }

    fn validate_and_store_local_checkout(
        &mut self,
        repository: RepoId,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let store = self.storage();
        let repository_for_task = repository.clone();
        let owner = repository.owner.clone();
        let repo_name = repository.name.clone();
        let path_for_status = path.display().to_string();

        self.set_progress_status(
            format!(
                "Validating local checkout for {} at {path_for_status}",
                repository.full_name()
            ),
            cx,
        );

        let task = cx.background_spawn(async move {
            let local_repository = harbor_git::validate_repository_path(&path, &owner, &repo_name)
                .map_err(|error| error.to_string())?;

            if let Some(store) = store {
                store
                    .set_repository_local_path(&repository_for_task, &local_repository.repo_path)
                    .await
                    .map_err(|error| error.to_string())?;
            }

            Ok::<PathBuf, String>(local_repository.repo_path)
        });

        self.tasks.set_local_task(cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update_or_log(
                cx,
                "failed to update local checkout state",
                move |view, cx| {
                    match result {
                        Ok(repo_path) => {
                            view.set_repository_local_path(
                                repository.clone(),
                                repo_path.clone(),
                                cx,
                            );
                            view.set_status(
                                format!(
                                    "Saved local checkout for {} at {}",
                                    repository.full_name(),
                                    repo_path.display()
                                ),
                                cx,
                            );
                            view.update_detail(cx, |detail, cx| {
                                detail.refresh_owned_file_filters(cx)
                            });
                        }
                        Err(error) => {
                            view.report_error(
                                format!("Failed to save local checkout: {error}"),
                                cx,
                            );
                        }
                    }

                    view.tasks.clear_local_task();
                    cx.notify();
                },
            );
        }));
    }

    pub(in crate::workspace) fn checkout_pr(
        &mut self,
        _: &CheckoutPullRequest,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pr) = self.selected_pull_request(cx).cloned() else {
            self.set_status("Select a pull request before checkout".to_string(), cx);
            return;
        };

        let Some(repo_path) = self.repository_state.local_path(&pr.repo).cloned() else {
            self.set_status(
                format!(
                    "Choose a local checkout for {} before checkout",
                    pr.repo.full_name()
                ),
                cx,
            );
            return;
        };

        self.set_progress_status(format!("Preparing PR #{} worktree", pr.number), cx);

        let number = pr.number;
        let worktree_directory = self.preferences.value.worktree_directory.clone();
        let task = cx.background_spawn(async move {
            harbor_git::create_or_update_pr_worktree_in(
                &repo_path,
                &pr.repo.owner,
                &pr.repo.name,
                pr.number,
                worktree_directory.as_deref(),
            )
            .map_err(|error| error.to_string())
        });

        self.tasks.set_local_task(cx.spawn(async move |this, cx| {
            let result = task.await;

            this.update_or_log(cx, "failed to update checkout state", move |view, cx| {
                match result {
                    Ok(path) => view.copy_to_clipboard(
                        path.display().to_string(),
                        &format!("PR #{number} worktree path"),
                        cx,
                    ),
                    Err(error) => {
                        view.report_error(format!("Failed to prepare PR worktree: {error}"), cx)
                    }
                }
                view.tasks.clear_local_task();
                cx.notify();
            });
        }));
    }
}
