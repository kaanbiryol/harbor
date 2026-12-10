use gpui::Context;
use harbor_domain::short_commit_sha;

use crate::{
    actions::PanelTab,
    labels::count_label,
    pull_request_detail::{
        PullRequestDetailCacheKey, PullRequestDetailView, SelectedPullRequestTaskKind,
        loading::SelectedPullRequestLoad,
    },
};

impl PullRequestDetailView {
    pub(crate) fn show_full_pull_request_diff(&mut self, cx: &mut Context<Self>) {
        self.selected.active_commit_sha = None;
        self.active_tab = PanelTab::Diff;
        // Only the files were replaced by the commit's, so only they come back. Everything
        // else loaded for the pull request is still current.
        let status = if self.restore_cached_pull_request_files() {
            "Showing full pull request diff"
        } else {
            self.selected.detail.clear_diff_files();
            self.selected.detail.files_load.reset();
            self.load_active_panel_data_if_needed(cx);
            "Loading full pull request diff"
        };
        self.selected.reset_diff_selection();
        self.reset_changed_file_filters();
        self.sync_reviewed_file_paths_from_files();
        self.sync_diff_list_items(cx);
        self.reset_diff_list_scroll();
        self.set_status(status.to_string(), cx);
        cx.notify();
    }

    pub(crate) fn select_commit(&mut self, sha: String, cx: &mut Context<Self>) {
        let Some(pull_request) = self.selected_pull_request().cloned() else {
            return;
        };
        let github_api = self.github_api_for_request();
        let detail_key = PullRequestDetailCacheKey::for_pull_request(&pull_request);
        let repository = pull_request.repo;
        let short_sha = short_commit_sha(&sha).to_string();

        // Leaving the commit restores the pull request's files from this snapshot.
        self.cache_current_pull_request_detail_snapshot();
        self.review_state.clear_composer();
        self.active_tab = PanelTab::Diff;
        self.selected.active_commit_sha = Some(sha.clone());
        self.selected.detail.files_load.start();
        self.set_status(format!("Loading commit {short_sha}"), cx);
        self.spawn_diff_files_load(
            detail_key,
            Some(sha.clone()),
            "failed to show commit diff",
            {
                let sha = sha.clone();
                async move { (github_api.list_commit_files(&repository, &sha).await, None) }
            },
            move |view, result, cx| {
                if view.selected.active_commit_sha.as_deref() != Some(sha.as_str()) {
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
            cx,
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
