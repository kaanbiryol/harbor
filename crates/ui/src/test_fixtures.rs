pub(crate) use harbor_domain::test_fixtures::{
    pull_request, pull_request_numbered, review_thread, test_time,
};
use harbor_domain::{
    CheckConclusion, CheckRun, CheckStatus, DiffFile, FileStatus, FileViewedState, ReactionContent,
    ReviewComment, ReviewReaction, WorkflowRun,
};

pub(crate) fn diff_file(path: &str, status: FileStatus) -> DiffFile {
    DiffFile {
        path: path.to_string(),
        previous_path: None,
        status,
        additions: 1,
        deletions: 0,
        changes: 1,
        patch: Some("@@ -1 +1 @@".to_string()),
        viewed_state: FileViewedState::Unviewed,
    }
}

pub(crate) fn patched_diff_file() -> DiffFile {
    let mut file = diff_file("src/lib.rs", FileStatus::Modified);
    file.patch = Some("@@ -1 +1 @@\n-old\n+new\n".to_string());
    file
}

/// A changed file whose diff is `line_count` unchanged lines.
pub(crate) fn numbered_diff_file(path: &str, line_count: usize) -> DiffFile {
    let mut file = diff_file(path, FileStatus::Modified);
    file.patch = Some(format!(
        "@@ -1,{line_count} +1,{line_count} @@\n{}",
        " line\n".repeat(line_count)
    ));
    file
}

pub(crate) fn check_run(status: CheckStatus, conclusion: Option<CheckConclusion>) -> CheckRun {
    CheckRun {
        id: None,
        name: "check".to_string(),
        status,
        conclusion,
        details_url: None,
        html_url: None,
        started_at: None,
        completed_at: None,
    }
}

pub(crate) fn workflow_run() -> WorkflowRun {
    WorkflowRun {
        id: 42,
        workflow_id: Some(9),
        name: "build".to_string(),
        workflow_name: Some("CI".to_string()),
        status: CheckStatus::Completed,
        conclusion: Some(CheckConclusion::Failure),
        head_branch: "feature".to_string(),
        head_sha: "abc123".to_string(),
        event: "pull_request".to_string(),
        url: "https://api.github.com/repos/acme/app/actions/runs/42".to_string(),
        html_url: "https://github.com/acme/app/actions/runs/42".to_string(),
        created_at: test_time(),
        updated_at: test_time(),
        run_number: Some(7),
        run_attempt: Some(1),
        actor_login: Some("octocat".to_string()),
        run_started_at: Some(test_time()),
    }
}

pub(crate) fn review_comment() -> ReviewComment {
    ReviewComment {
        id: "comment".to_string(),
        url: Some("https://github.com/octo/harbor/pull/7#discussion_r1".to_string()),
        pull_request_review_id: None,
        pull_request_review_node_id: None,
        author: "octocat".to_string(),
        author_avatar_url: None,
        body: "Looks good".to_string(),
        created_at: test_time(),
        updated_at: None,
        position: None,
        viewer_did_author: false,
        viewer_can_update: false,
        viewer_can_delete: false,
        viewer_can_react: true,
        reactions: Vec::new(),
    }
}

pub(crate) fn review_reaction(
    content: ReactionContent,
    viewer_has_reacted: bool,
) -> ReviewReaction {
    ReviewReaction {
        content,
        count: 1,
        viewer_has_reacted,
    }
}

/// `frames` one-pixel patches, each of which still decodes to a whole canvas.
pub(crate) fn gif(side: u16, frames: usize) -> Vec<u8> {
    let mut gif = b"GIF89a".to_vec();
    gif.extend(side.to_le_bytes());
    gif.extend(side.to_le_bytes());
    gif.extend([0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
    for _ in 0..frames {
        gif.extend([0x21, 0xF9, 4, 0, 2, 0, 0, 0]);
        gif.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0]);
    }
    gif.push(0x3B);
    gif
}
