use harbor_domain::PullRequest;

use crate::{
    test_fixtures::patched_diff_file,
    test_support::{assert_calls_unordered, github_error},
    workspace::test_support::{
        FakeGitHubApi, init_workspace_service_test, init_workspace_with_inbox,
    },
};

mod auth;
mod cache;
mod file_viewed_state;
mod focus;
mod for_you;
mod in_progress;
mod inbox;
mod location_history;
mod notifications;
mod repository_actions;
mod search;
mod selected_pull_request;
mod stacks;

fn enqueue_successful_detail_load(api: &FakeGitHubApi, pull_request: &PullRequest) {
    api.push_pull_request_detail(Ok(pull_request.clone()));
    api.push_files(Ok(vec![patched_diff_file()]));
    api.push_check_runs(Ok(Vec::new()));
    api.push_workflow_runs(Ok(Vec::new()));
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::new()));
    api.push_review_threads(Ok(Vec::new()));
}
