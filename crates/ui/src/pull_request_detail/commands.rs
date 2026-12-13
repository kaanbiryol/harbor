mod navigation;
mod panel;
mod pull_request_actions;
mod review_action_dialog;
mod workflow_actions;

use gpui::{ClipboardItem, Context};
use harbor_domain::short_commit_sha;

use super::PullRequestDetailView;

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn copy_to_clipboard(
        &mut self,
        text: String,
        description: &str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_status(format!("Copied {description}"), cx);
    }

    pub(in crate::pull_request_detail) fn open_commit_on_github(
        &mut self,
        sha: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(pr) = self.selected_pull_request() else {
            return;
        };
        cx.open_url(&format!("{}/commits/{sha}", pr.url));
        self.set_status(
            format!("Opened commit {} on GitHub", short_commit_sha(sha)),
            cx,
        );
    }

    pub(in crate::pull_request_detail) fn copy_commit_sha(
        &mut self,
        sha: &str,
        cx: &mut Context<Self>,
    ) {
        let description = format!("commit {}", short_commit_sha(sha));
        self.copy_to_clipboard(sha.to_string(), &description, cx);
    }
}
