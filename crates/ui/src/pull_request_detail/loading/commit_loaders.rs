use crate::gpui_component::ActiveTheme;
use gpui::{AppContext, Context};
use harbor_domain::short_commit_sha;

use crate::{actions::PanelTab, diff::parse_files, labels::count_label};

use crate::{
    async_updates::SessionUpdateExt,
    pull_request_detail::{
        PullRequestDetailCacheKey, PullRequestDetailView, SelectedPullRequestTaskKind,
        loading::SelectedPullRequestLoad,
    },
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn show_full_pull_request_diff(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.selected.active_commit_sha = None;
        if self.restore_selected_pull_request_detail_snapshot(cx) {
            self.active_tab = PanelTab::Diff;
            self.set_status("Showing full pull request diff".to_string(), cx);
            return;
        }

        self.selected.detail.reset_for_selection();
        self.active_tab = PanelTab::Diff;
        self.load_active_panel_data_if_needed(cx);
        self.set_status("Loading full pull request diff".to_string(), cx);
    }

    pub(crate) fn select_commit(&mut self, sha: String, cx: &mut Context<Self>) {
        let auth_generation = self.context.auth_generation;
        let Some(pull_request) = self.selected_pull_request().cloned() else {
            return;
        };
        let github_api = self.github_api_for_request();
        let detail_key = PullRequestDetailCacheKey::for_pull_request(&pull_request);
        let repository = pull_request.repo;
        let short_sha = short_commit_sha(&sha).to_string();
        let highlight_theme = cx.theme().highlight_theme.clone();

        self.active_tab = PanelTab::Diff;
        self.selected.active_commit_sha = Some(sha.clone());
        self.selected.detail.files_load.start();
        self.set_status(format!("Loading commit {short_sha}"), cx);
        self.tasks.set_selected_pull_request_task(
            SelectedPullRequestTaskKind::Files,
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn({
                        let sha = sha.clone();
                        async move { github_api.list_commit_files(&repository, &sha).await }
                    })
                    .await;
                let result = match result {
                    Ok(files) => Ok(cx
                        .background_spawn(async move {
                            let diffs = parse_files(&files);
                            (files, diffs)
                        })
                        .await),
                    Err(error) => Err(error),
                };
                let files_for_syntax = result.as_ref().ok().map(|(files, _)| files.clone());
                let update_detail_key = detail_key.clone();
                let update_sha = sha.clone();
                let applied = this.update_in_session_or_log(
                    cx,
                    auth_generation,
                    "failed to show commit diff",
                    move |view, cx| {
                        if !view.selected_pull_request_matches(&update_detail_key)
                            || view.selected.active_commit_sha.as_deref()
                                != Some(update_sha.as_str())
                        {
                            return false;
                        }
                        match result {
                            Ok((files, diffs)) => {
                                view.selected.detail.replace_diff_files(files, diffs);
                                view.selected.detail.files_load.succeed();
                                view.selected.reset_diff_selection();
                                view.reset_changed_file_filters();
                                view.sync_reviewed_file_paths_from_files();
                                view.sync_diff_list_items(cx);
                                view.reset_diff_list_scroll();
                                view.set_status(format!("Showing commit {short_sha}"), cx);
                                true
                            }
                            Err(error) => {
                                view.selected.detail.files_load.fail(error.to_string());
                                view.set_status(format!("Failed to load commit {short_sha}"), cx);
                                false
                            }
                        }
                    },
                );
                if applied != Some(true) {
                    return;
                }
                if let Some(files) = files_for_syntax {
                    Self::highlight_diff_files_progressively(
                        &this,
                        cx,
                        detail_key,
                        Some(sha),
                        files,
                        highlight_theme,
                    )
                    .await;
                }
            }),
        );
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn spawn_pull_request_commits_loader(
        &mut self,
        load: SelectedPullRequestLoad,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.commits_load.should_load() {
            return;
        }

        self.selected.detail.commits_load.start();
        let github_api = self.github_api_for_request();
        let detail_key = load.detail_key();
        let pull_request = load.pull_request;
        let number = pull_request.number;
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Commits,
            detail_key,
            "failed to update pull request commits",
            async move { github_api.list_pull_request_commits(&pull_request).await },
            move |view, result, cx| match result {
                Ok(commits) => {
                    let count = commits.len();
                    view.selected.detail.replace_commits(commits);
                    view.selected.detail.commits_load.succeed();
                    view.set_status(
                        format!(
                            "Loaded {} for PR #{number}",
                            count_label(count, "commit", "commits")
                        ),
                        cx,
                    );
                }
                Err(error) => {
                    view.selected.detail.clear_commits();
                    view.selected.detail.commits_load.fail(error.to_string());
                    view.set_status(format!("Failed to load commits for PR #{number}"), cx);
                }
            },
            cx,
        );
    }
}
