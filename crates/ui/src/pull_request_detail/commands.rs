mod navigation;
mod panel;
mod pull_request_actions;
mod review_action_dialog;
mod workflow_actions;

use gpui::{ClipboardItem, Context};
use harbor_domain::{MergeMethod, short_commit_sha};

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkflowAction {
    DispatchBuild,
    RerunFailedJobs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PullRequestActionKind {
    Comment,
    Review,
    Merge,
    SetDraft,
}

#[derive(Clone, Debug)]
pub(crate) enum PullRequestAction {
    Comment {
        body: String,
    },
    Approve {
        body: Option<String>,
    },
    RequestChanges {
        body: Option<String>,
    },
    Merge {
        method: MergeMethod,
        bypass_requirements: bool,
    },
    MergeWhenReady,
    SetDraft {
        is_draft: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PullRequestMetadataField {
    Reviewer,
    Assignee,
    Label,
}

impl PullRequestMetadataField {
    pub(crate) fn input_placeholder(self) -> &'static str {
        match self {
            Self::Reviewer => "Search reviewers",
            Self::Assignee => "Search assignees",
            Self::Label => "Search labels",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Reviewer => "reviewer",
            Self::Assignee => "assignee",
            Self::Label => "label",
        }
    }
}

pub(crate) const DEFAULT_REQUEST_CHANGES_BODY: &str = "Changes requested from Harbor.";
