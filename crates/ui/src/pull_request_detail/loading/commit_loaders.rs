use gpui::Context;
use harbor_domain::short_commit_sha;

use crate::{
    actions::PanelTab,
    pull_request_detail::{
        PullRequestDetailCacheKey, PullRequestDetailView, SelectedPullRequestTaskKind,
    },
};

impl PullRequestDetailView {
    pub(crate) fn show_full_pull_request_diff(&mut self, cx: &mut Context<Self>) {
        self.selected.active_commit_sha = None;
        self.active_tab = PanelTab::Diff;
        // Only the files were replaced by the commit's, so only they come back. Everything
        // else loaded for the pull request is still current.
        if !self.restore_cached_pull_request_files() {
            self.selected.detail.clear_diff_files();
            self.selected.detail.files_load.reset();
            self.load_active_panel_data_if_needed(cx);
        }
        self.load_file_viewed_states_if_needed(cx);
        self.reset_changed_file_filters();
        self.sync_reviewed_file_paths_from_files();
        self.select_first_visible_file(cx);
        self.reattach_line_comment(cx);
        self.sync_diff_list_items(cx);
        self.reset_diff_list_scroll();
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
        self.review_state.clear_line_anchored_composer();
        self.active_tab = PanelTab::Diff;
        self.selected.active_commit_sha = Some(sha.clone());
        if self.selected.detail.files_load.is_loading() {
            // The commit's load replaces the files load that would have applied them.
            self.selected.detail.viewed_states_load.reset();
        }
        self.selected.detail.files_load.start();
        cx.notify();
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
                        view.reset_changed_file_filters();
                        view.sync_reviewed_file_paths_from_files();
                        view.select_first_visible_file(cx);
                        view.sync_diff_list_items(cx);
                        view.reset_diff_list_scroll();
                        cx.notify();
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
        detail_key: PullRequestDetailCacheKey,
        cx: &mut Context<Self>,
    ) {
        if !self.selected.detail.commits_load.should_load() {
            return;
        }

        self.selected.detail.commits_load.start();
        let github_api = self.github_api_for_request();
        let pull_request = detail_key.pull_request().clone();
        let number = pull_request.number;
        self.spawn_selected_pull_request_load(
            SelectedPullRequestTaskKind::Commits,
            detail_key,
            "failed to update pull request commits",
            async move { github_api.list_pull_request_commits(&pull_request).await },
            move |view, result, cx| match result {
                Ok(commits) => {
                    view.selected.detail.replace_commits(commits);
                    view.selected.detail.commits_load.succeed();
                    cx.notify();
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
