use std::sync::Arc;

use crate::gpui_component::{WindowExt, input::InputEvent};
use gpui::TestAppContext;
use harbor_domain::{
    Label, MergeQueueState, PullRequestComment, PullRequestMergeCapabilities, PullRequestPerson,
    PullRequestState,
};

use crate::{
    pull_request_detail::{
        PullRequestAction, PullRequestActionKind, PullRequestDetailCacheKey,
        PullRequestMetadataField, ReviewActionCommentTarget, WorkflowAction,
    },
    test_fixtures::{pull_request, pull_request_numbered, workflow_run},
    test_support::{
        DetailReports, FakeGitHubApi, assert_calls_unordered, github_error, open_detail_view,
    },
};

#[gpui::test]
async fn late_description_save_leaves_another_pull_requests_editor_alone(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_detail(Ok(pull_request()));
    api.push_update_pull_request_body(Ok(()));
    let (view, cx) = open_detail_view(cx, api);

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.start_pull_request_description_edit(window, cx);
        detail
            .pull_request_editor
            .description_input
            .update(cx, |input, cx| input.set_value("Saved for #7", window, cx));
        detail.save_pull_request_description(window, cx);

        // Starting an edit waits for the save in flight, so #8's editor is opened directly.
        detail.set_pull_request(Some(pull_request_numbered(8)));
        detail.open_description_edit_for_test();
        detail
            .pull_request_editor
            .description_input
            .update(cx, |input, cx| input.set_value("Draft for #8", window, cx));
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert!(detail.description_editing());
        assert_eq!(
            detail
                .pull_request_editor
                .description_input
                .read(cx)
                .value()
                .as_ref(),
            "Draft for #8"
        );
    });
}

#[gpui::test]
async fn description_saved_across_a_new_head_is_rendered_again(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_pull_request_detail(Ok(pull_request()));
    api.push_update_pull_request_body(Ok(()));
    let (view, cx) = open_detail_view(cx, api);

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.start_pull_request_description_edit(window, cx);
        detail
            .pull_request_editor
            .description_input
            .update(cx, |input, cx| {
                input.set_value("New description", window, cx)
            });
        detail.save_pull_request_description(window, cx);

        // A new head arrives during the save, and its overview renders the old description.
        let mut pushed = pull_request();
        pushed.head_sha = "new-head".to_string();
        let key = PullRequestDetailCacheKey::for_pull_request(&pushed);
        detail.set_pull_request(Some(pushed));
        detail
            .overview_state
            .prepare_pull_request(key.clone(), false);
        detail.prepare_pull_request_description(key, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail
                .selected_pull_request()
                .and_then(|pull_request| pull_request.body.as_deref()),
            Some("New description")
        );
        assert!(
            !detail.overview_state.description_ready(),
            "the old description should be rendered again from the saved one"
        );
    });
}

#[gpui::test]
async fn pull_request_description_edit_preserves_failed_draft(cx: &mut TestAppContext) {
    let success_api = Arc::new(FakeGitHubApi::default());
    let mut on_github = pull_request();
    on_github.body = Some("Old description".to_string());
    success_api.push_pull_request_detail(Ok(on_github));
    success_api.push_update_pull_request_body(Ok(()));
    let (success_view, cx) = open_detail_view(cx, success_api.clone());

    success_view.update_in(cx, |detail, window, cx| {
        let mut pull_request = pull_request();
        pull_request.body = Some("Old description".to_string());
        detail.set_pull_request(Some(pull_request));
        detail.start_pull_request_description_edit(window, cx);

        detail
            .pull_request_editor
            .description_input
            .update(cx, |input, cx| {
                input.set_value("Updated description", window, cx);
            });

        detail.save_pull_request_description(window, cx);
    });
    cx.run_until_parked();

    success_view.read_with(cx, |detail, _| {
        assert_eq!(
            detail
                .selected_pull_request()
                .and_then(|pull_request| pull_request.body.as_deref()),
            Some("Updated description")
        );
        assert!(!detail.description_editing());
    });
    assert_eq!(
        success_api.calls(),
        vec!["get_pull_request", "update_pull_request_body"]
    );
    assert_eq!(
        success_api.mutations(),
        vec!["update_pull_request_body(\"pr-node\", \"Updated description\")"]
    );

    let failure_api = Arc::new(FakeGitHubApi::default());
    failure_api.push_pull_request_detail(Ok(pull_request()));
    failure_api.push_update_pull_request_body(Err(github_error("permission denied")));
    let (failure_view, cx) = open_detail_view(cx, failure_api);
    let reports = DetailReports::record(&failure_view, cx);

    failure_view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.start_pull_request_description_edit(window, cx);

        detail
            .pull_request_editor
            .description_input
            .update(cx, |input, cx| {
                input.set_value("Keep this draft", window, cx);
            });

        detail.save_pull_request_description(window, cx);
    });
    cx.run_until_parked();

    failure_view.read_with(cx, |detail, cx| {
        assert!(detail.description_editing());
        assert_eq!(
            detail
                .pull_request_editor
                .description_input
                .read(cx)
                .value()
                .as_ref(),
            "Keep this draft"
        );
        assert!(
            reports
                .errors()
                .iter()
                .any(|error| error.contains("permission denied"))
        );
    });
}

#[gpui::test]
async fn description_draft_survives_a_new_head(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut pushed = pull_request();
    pushed.head_sha = "new-head".to_string();
    api.push_pull_request_detail(Ok(pushed));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.start_pull_request_description_edit(window, cx);
        detail
            .pull_request_editor
            .description_input
            .update(cx, |input, cx| input.set_value("draft", window, cx));
        detail.refresh_selected_pull_request_metadata_only(cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.head_sha.as_str()),
            Some("new-head")
        );
        assert!(detail.description_editing());
        assert_eq!(
            detail
                .pull_request_editor
                .description_input
                .read(cx)
                .value()
                .as_ref(),
            "draft"
        );
    });
}

#[gpui::test]
async fn description_save_finished_after_a_new_head_closes_the_editor(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let current = api.pending_detail();
    api.push_update_pull_request_body(Ok(()));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.start_pull_request_description_edit(window, cx);
        detail
            .pull_request_editor
            .description_input
            .update(cx, |input, cx| input.set_value("Mine", window, cx));
        detail.save_pull_request_description(window, cx);
    });
    cx.run_until_parked();

    let mut pushed = pull_request();
    pushed.head_sha = "new-head".to_string();
    api.push_pull_request_detail(Ok(pushed));
    view.update(cx, |detail, cx| {
        detail.refresh_selected_pull_request_metadata_only(cx);
    });
    cx.run_until_parked();
    assert!(current.send(Ok(pull_request())).is_ok());
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert_eq!(
            detail
                .selected_pull_request()
                .map(|pull_request| pull_request.head_sha.as_str()),
            Some("new-head")
        );
        assert!(!detail.description_editing());
    });
    assert_eq!(
        api.mutations(),
        vec!["update_pull_request_body(\"pr-node\", \"Mine\")"]
    );
}

#[gpui::test]
async fn description_edit_waits_for_a_save_in_flight(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let current = api.pending_detail();
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.start_pull_request_description_edit(window, cx);
        detail.save_pull_request_description(window, cx);
        detail.pull_request_editor.description_edit = None;
        detail.start_pull_request_description_edit(window, cx);
        assert!(!detail.description_editing());
    });
    drop(current);
}

#[gpui::test]
async fn description_save_over_a_newer_github_edit_asks_to_save_again(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut on_github = pull_request();
    on_github.body = Some("Edited on GitHub".to_string());
    api.push_pull_request_detail(Ok(on_github.clone()));
    api.push_pull_request_detail(Ok(on_github));
    api.push_update_pull_request_body(Ok(()));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        let mut shown = pull_request();
        shown.body = Some("Original".to_string());
        detail.set_pull_request(Some(shown));
        detail.start_pull_request_description_edit(window, cx);
        detail
            .pull_request_editor
            .description_input
            .update(cx, |input, cx| input.set_value("Mine", window, cx));
        detail.save_pull_request_description(window, cx);
    });
    cx.run_until_parked();

    assert!(api.mutations().is_empty());
    view.read_with(cx, |detail, _| assert!(detail.description_editing()));

    view.update_in(cx, |detail, window, cx| {
        detail.save_pull_request_description(window, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        api.mutations(),
        vec!["update_pull_request_body(\"pr-node\", \"Mine\")"]
    );
}

#[gpui::test]
async fn pull_request_metadata_actions_update_people_and_labels(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_request_pull_request_reviewer(Ok(()));
    api.push_add_pull_request_assignee(Ok(()));
    api.push_add_pull_request_label(Ok(()));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail
            .pull_request_editor
            .reviewer_input
            .update(cx, |input, cx| input.set_value("reviewer", window, cx));

        detail.add_pull_request_metadata(PullRequestMetadataField::Reviewer, window, cx);
    });
    cx.run_until_parked();

    view.update_in(cx, |detail, window, cx| {
        detail
            .pull_request_editor
            .assignee_input
            .update(cx, |input, cx| input.set_value("assignee", window, cx));

        detail.add_pull_request_metadata(PullRequestMetadataField::Assignee, window, cx);
    });
    cx.run_until_parked();

    view.update_in(cx, |detail, window, cx| {
        detail
            .pull_request_editor
            .label_input
            .update(cx, |input, cx| input.set_value("needs review", window, cx));

        detail.add_pull_request_metadata(PullRequestMetadataField::Label, window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        let pull_request = detail
            .selected_pull_request()
            .expect("selected pull request");
        assert_eq!(pull_request.requested_reviewers[0].login, "reviewer");
        assert_eq!(pull_request.assignees[0].login, "assignee");
        assert_eq!(pull_request.labels[0].name, "needs review");
        assert!(
            detail
                .pull_request_editor
                .reviewer_input
                .read(cx)
                .value()
                .is_empty()
        );
        assert!(
            detail
                .pull_request_editor
                .assignee_input
                .read(cx)
                .value()
                .is_empty()
        );
        assert!(
            detail
                .pull_request_editor
                .label_input
                .read(cx)
                .value()
                .is_empty()
        );
    });
    assert_eq!(
        api.calls(),
        vec![
            "request_pull_request_reviewer",
            "add_pull_request_assignee",
            "add_pull_request_label",
        ]
    );
    assert_eq!(
        api.mutations(),
        vec![
            "request_pull_request_reviewer(7, \"reviewer\")",
            "add_pull_request_assignee(7, \"assignee\")",
            "add_pull_request_label(7, \"needs review\")",
        ]
    );
}

#[gpui::test]
async fn pull_request_metadata_removal_keeps_values_github_did_not_remove(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_remove_pull_request_reviewer(Ok(()));
    api.push_remove_pull_request_assignee(Ok(()));
    api.push_remove_pull_request_label(Err(github_error("offline")));
    let (view, cx) = open_detail_view(cx, api.clone());
    let person = |login: &str| PullRequestPerson {
        login: login.to_string(),
        avatar_url: None,
    };
    let mut shown = pull_request();
    shown.requested_reviewers = vec![person("reviewer"), person("other")];
    shown.assignees = vec![person("assignee")];
    shown.labels = vec![Label {
        name: "bug".to_string(),
        color: None,
    }];
    view.update(cx, |detail, _| detail.set_pull_request(Some(shown)));

    for (field, value) in [
        (PullRequestMetadataField::Reviewer, "reviewer"),
        (PullRequestMetadataField::Assignee, "assignee"),
        (PullRequestMetadataField::Label, "bug"),
    ] {
        view.update_in(cx, |detail, window, cx| {
            detail.remove_pull_request_metadata(field, value.to_string(), window, cx);
        });
        cx.run_until_parked();
    }

    view.read_with(cx, |detail, _| {
        let pull_request = detail
            .selected_pull_request()
            .expect("selected pull request");
        assert_eq!(pull_request.requested_reviewers, vec![person("other")]);
        assert!(pull_request.assignees.is_empty());
        assert_eq!(pull_request.labels[0].name, "bug");
    });
    assert_eq!(
        api.mutations(),
        vec![
            "remove_pull_request_reviewer(7, \"reviewer\")",
            "remove_pull_request_assignee(7, \"assignee\")",
            "remove_pull_request_label(7, \"bug\")",
        ]
    );
}

#[gpui::test]
async fn workflow_action_reports_success_and_failure_from_service(cx: &mut TestAppContext) {
    let success_api = Arc::new(FakeGitHubApi::default());
    success_api.push_dispatch_workflow(Ok(()));
    let (success_view, cx) = open_detail_view(cx, success_api.clone());
    let reports = DetailReports::record(&success_view, cx);

    success_view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);

        detail.run_workflow_action(WorkflowAction::DispatchBuild, cx);

        assert!(detail.action_runtime.workflow_action_running());
    });
    assert_eq!(reports.status(), "Dispatching CI on feature");
    success_view.update(cx, |detail, _| {
        detail.set_pull_request(None);
    });
    cx.run_until_parked();

    success_view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.workflow_action_running());
        assert_eq!(reports.status(), "Dispatched CI on feature");
    });
    assert_eq!(success_api.calls(), vec!["dispatch_workflow"]);
    assert_eq!(
        success_api.mutations(),
        vec!["dispatch_workflow(\"acme/app\", 9, \"feature\")"]
    );

    let failure_api = Arc::new(FakeGitHubApi::default());
    failure_api.push_dispatch_workflow(Err(github_error("dispatch failed")));
    let (failure_view, cx) = open_detail_view(cx, failure_api);
    let reports = DetailReports::record(&failure_view, cx);

    failure_view.update(cx, |detail, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail
            .selected
            .detail
            .replace_workflow_runs(vec![workflow_run()]);

        detail.run_workflow_action(WorkflowAction::DispatchBuild, cx);
    });
    assert_eq!(reports.status(), "Dispatching CI on feature");
    cx.run_until_parked();

    failure_view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.workflow_action_running());
        assert!(
            reports
                .errors()
                .iter()
                .any(|error| error.contains("Failed to dispatch workflow"))
        );
        assert!(reports.status().contains("dispatch failed"));
    });
}

#[gpui::test]
async fn comment_refused_while_an_action_runs_keeps_its_text(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail
            .action_runtime
            .start_pull_request_action(PullRequestActionKind::Merge);
        detail.overview_comment_input.update(cx, |input, cx| {
            input.set_value("Looks ready to me.", window, cx);
        });

        detail.submit_overview_comment(window, cx);

        assert_eq!(
            detail.overview_comment_input.read(cx).value(),
            "Looks ready to me."
        );
    });
    assert!(api.mutations().is_empty());
}

#[gpui::test]
async fn comment_typed_on_another_pull_request_asks_before_posting(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_create_pull_request_comment(Ok(()));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.overview_comment_input.update(cx, |input, cx| {
            input.set_value("Ship it", window, cx);
            cx.emit(InputEvent::Change);
        });
    });
    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request_numbered(8)));
        detail.submit_overview_comment(window, cx);
    });
    cx.run_until_parked();

    assert!(api.mutations().is_empty());
    view.read_with(cx, |detail, cx| {
        assert_eq!(detail.overview_comment_input.read(cx).value(), "Ship it");
    });

    view.update_in(cx, |detail, window, cx| {
        detail.submit_overview_comment(window, cx)
    });
    cx.run_until_parked();

    assert_eq!(
        api.mutations(),
        vec![r#"create_pull_request_comment(8, "Ship it")"#]
    );
}

#[gpui::test]
async fn failed_comment_keeps_its_text(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_create_pull_request_comment(Err(github_error("conversation locked")));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.overview_comment_input.update(cx, |input, cx| {
            input.set_value("Looks ready to me.", window, cx);
        });
        detail.submit_overview_comment(window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert_eq!(
            detail.overview_comment_input.read(cx).value(),
            "Looks ready to me."
        );
    });
}

#[gpui::test]
async fn failed_approval_reopens_its_dialog_with_its_text(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_approve_pull_request(Err(github_error("approval failed")));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.open_review_action_comment_dialog(ReviewActionCommentTarget::Approve, window, cx);
        detail
            .review_action_comment
            .input
            .update(cx, |input, cx| input.set_value("Looks good", window, cx));
        detail.submit_review_action_comment_dialog(window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert_eq!(
            detail.review_action_comment.target(),
            Some(ReviewActionCommentTarget::Approve)
        );
        assert_eq!(
            detail.review_action_comment.input.read(cx).value().as_ref(),
            "Looks good"
        );
    });
}

#[gpui::test]
async fn refused_change_request_keeps_its_dialog_and_text(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.open_review_action_comment_dialog(
            ReviewActionCommentTarget::RequestChanges,
            window,
            cx,
        );
        detail
            .review_action_comment
            .input
            .update(cx, |input, cx| input.set_value("Add a test", window, cx));
        // Merged by someone else while the dialog was open.
        let mut merged = pull_request();
        merged.state = PullRequestState::Merged;
        detail.set_pull_request(Some(merged));
        detail.submit_review_action_comment_dialog(window, cx);
    });
    cx.run_until_parked();

    assert!(api.mutations().is_empty());
    view.read_with(cx, |detail, cx| {
        assert_eq!(
            detail.review_action_comment.target(),
            Some(ReviewActionCommentTarget::RequestChanges)
        );
        assert_eq!(
            detail.review_action_comment.input.read(cx).value().as_ref(),
            "Add a test"
        );
    });
}

#[gpui::test]
async fn failed_change_request_reopens_its_dialog_with_its_text(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_request_pull_request_changes(Err(github_error("review failed")));
    let (view, cx) = open_detail_view(cx, api.clone());

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.open_review_action_comment_dialog(
            ReviewActionCommentTarget::RequestChanges,
            window,
            cx,
        );
        detail
            .review_action_comment
            .input
            .update(cx, |input, cx| input.set_value("Add a test", window, cx));
        detail.submit_review_action_comment_dialog(window, cx);
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, cx| {
        assert_eq!(
            detail.review_action_comment.target(),
            Some(ReviewActionCommentTarget::RequestChanges)
        );
        assert_eq!(
            detail.review_action_comment.input.read(cx).value().as_ref(),
            "Add a test"
        );
    });
}

#[gpui::test]
async fn clearing_the_account_closes_an_open_review_dialog(cx: &mut TestAppContext) {
    let (view, cx) = open_detail_view(cx, Arc::new(FakeGitHubApi::default()));

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.open_review_action_comment_dialog(ReviewActionCommentTarget::Approve, window, cx);
    });
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

    // A background 401 clears the account with no window at hand.
    view.update(cx, |detail, cx| detail.clear_account_content(cx));
    cx.run_until_parked();

    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui::test]
async fn failed_approval_does_not_reopen_over_another_dialog(cx: &mut TestAppContext) {
    let (view, cx) = open_detail_view(cx, Arc::new(FakeGitHubApi::default()));

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        // Settings opened while the approval was in flight.
        window.open_dialog(cx, |dialog, _, _| dialog);
        detail.reopen_review_action_comment_dialog(
            ReviewActionCommentTarget::Approve,
            PullRequestDetailCacheKey::for_pull_request(&pull_request()),
            "Looks good".to_string(),
            window,
            cx,
        );
        assert_eq!(detail.review_action_comment.target(), None);
    });
}

#[gpui::test]
async fn reopened_approval_dialog_keeps_the_head_it_approved(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_approve_pull_request(Err(github_error("approval failed")));
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.open_review_action_comment_dialog(ReviewActionCommentTarget::Approve, window, cx);
        detail
            .review_action_comment
            .input
            .update(cx, |input, cx| input.set_value("Looks good", window, cx));
        detail.submit_review_action_comment_dialog(window, cx);
        let mut pushed = pull_request();
        pushed.head_sha = "new-head".to_string();
        detail.set_pull_request(Some(pushed));
    });
    cx.run_until_parked();
    view.update_in(cx, |detail, window, cx| {
        detail.submit_review_action_comment_dialog(window, cx);
    });
    cx.run_until_parked();

    assert!(
        reports
            .errors()
            .iter()
            .any(|error| error.contains("new commits"))
    );
    assert_eq!(
        api.mutations(),
        vec!["approve_pull_request(7, \"abc123\", Some(\"Looks good\"))"]
    );
}

#[gpui::test]
async fn pull_request_comment_action_posts_and_refreshes_review_data(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_create_pull_request_comment(Ok(()));
    api.push_current_user(Ok("octocat".to_string()));
    api.push_reviews(Ok(Vec::new()));
    api.push_pull_request_comments(Ok(Vec::<PullRequestComment>::new()));
    api.push_review_threads(Ok(Vec::new()));
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.overview_comment_input.update(cx, |input, cx| {
            input.set_value("Looks ready to me.", window, cx);
        });

        detail.submit_overview_comment(window, cx);

        assert!(detail.action_runtime.pull_request_action_running());
    });
    assert_eq!(reports.status(), "Posting comment on PR #7");
    view.update(cx, |detail, cx| {
        assert!(detail.overview_comment_input.read(cx).value().is_empty());
    });
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.pull_request_action_running());
    });
    assert_eq!(
        api.calls(),
        vec![
            "create_pull_request_comment",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
        ]
    );
    assert_eq!(
        api.mutations(),
        vec!["create_pull_request_comment(7, \"Looks ready to me.\")"]
    ); // The comment changes the inbox row's activity, which the next inbox visit shows.
    assert_eq!(reports.inbox_requests(), vec!["stale"]);
}

#[gpui::test]
async fn approve_dialog_over_a_new_head_asks_to_approve_again(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    let mut pushed = pull_request();
    pushed.head_sha = "new-head".to_string();
    api.push_pull_request_detail(Ok(pushed));
    api.push_approve_pull_request(Ok(()));
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);

    view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.open_review_action_comment_dialog(ReviewActionCommentTarget::Approve, window, cx);
        detail
            .review_action_comment
            .input
            .update(cx, |input, cx| input.set_value("Looks good", window, cx));
        detail.refresh_selected_pull_request_metadata_only(cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |detail, window, cx| {
        detail.submit_review_action_comment_dialog(window, cx);
    });
    cx.run_until_parked();

    assert!(api.mutations().is_empty());
    assert!(
        reports
            .errors()
            .iter()
            .any(|error| error.contains("new commits"))
    );
    view.read_with(cx, |detail, cx| {
        assert!(detail.has_transient_ui());
        assert_eq!(
            detail.review_action_comment.input.read(cx).value().as_ref(),
            "Looks good"
        );
    });

    view.update_in(cx, |detail, window, cx| {
        detail.submit_review_action_comment_dialog(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        api.mutations(),
        vec!["approve_pull_request(7, \"new-head\", Some(\"Looks good\"))"]
    );
}

#[gpui::test]
async fn pull_request_action_reports_success_and_failure_from_service(cx: &mut TestAppContext) {
    let success_api = Arc::new(FakeGitHubApi::default());
    success_api.push_approve_pull_request(Ok(()));
    success_api.push_current_user(Ok("octocat".to_string()));
    success_api.push_reviews(Ok(Vec::new()));
    success_api.push_pull_request_comments(Ok(Vec::<PullRequestComment>::new()));
    success_api.push_review_threads(Ok(Vec::new()));
    let (success_view, cx) = open_detail_view(cx, success_api.clone());
    let reports = DetailReports::record(&success_view, cx);

    success_view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.run_pull_request_action(PullRequestAction::Approve { body: None }, window, cx);

        assert!(detail.action_runtime.pull_request_action_running());
    });
    assert_eq!(reports.status(), "Approving PR #7");
    cx.run_until_parked();

    success_view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.pull_request_action_running());
    });
    // The approval shows in the timeline and reviewer list only once reviews and the pull
    // request reload.
    assert_calls_unordered(
        success_api.calls(),
        vec![
            "approve_pull_request",
            "current_user",
            "list_pull_request_reviews",
            "list_pull_request_comments",
            "list_review_threads",
            "get_pull_request",
        ],
    );
    assert_eq!(
        success_api.mutations(),
        vec!["approve_pull_request(7, \"abc123\", None)"]
    );
    // The review decision shows in the inbox row.
    assert_eq!(reports.inbox_requests(), vec!["stale", "reload"]);

    let failure_api = Arc::new(FakeGitHubApi::default());
    failure_api.push_approve_pull_request(Err(github_error("approval failed")));
    let (failure_view, cx) = open_detail_view(cx, failure_api);
    let reports = DetailReports::record(&failure_view, cx);

    failure_view.update_in(cx, |detail, window, cx| {
        detail.set_pull_request(Some(pull_request()));
        detail.run_pull_request_action(PullRequestAction::Approve { body: None }, window, cx);
    });
    assert_eq!(reports.status(), "Approving PR #7");
    cx.run_until_parked();

    failure_view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.pull_request_action_running());
        assert!(
            reports
                .errors()
                .iter()
                .any(|error| error.contains("Failed to approve pull request"))
        );
        assert!(reports.status().contains("approval failed"));
        assert!(
            reports
                .errors()
                .iter()
                .any(|message| message.contains("approval failed"))
        );
    });
    assert!(reports.inbox_requests().is_empty());
}

#[gpui::test]
async fn merge_when_ready_uses_merge_queue_action(cx: &mut TestAppContext) {
    let api = Arc::new(FakeGitHubApi::default());
    api.push_merge_pull_request_when_ready(Ok(()));
    let (view, cx) = open_detail_view(cx, api.clone());
    let reports = DetailReports::record(&view, cx);

    view.update_in(cx, |detail, window, cx| {
        let mut pull_request = pull_request();
        pull_request.merge_capabilities = PullRequestMergeCapabilities {
            queue_state: MergeQueueState::Enabled,
            viewer_can_queue: true,
            ..Default::default()
        };
        detail.set_pull_request(Some(pull_request));
        detail.run_pull_request_action(PullRequestAction::MergeWhenReady, window, cx);
    });
    assert_eq!(reports.status(), "Setting PR #7 to merge when ready");
    cx.run_until_parked();

    view.read_with(cx, |detail, _| {
        assert!(!detail.action_runtime.pull_request_action_running());
        assert_eq!(reports.status(), "PR #7 will merge when ready");
        // Only inbox rows reload with auto-merge state, so the open pull request shows it itself.
        assert!(
            detail
                .selected_pull_request()
                .is_some_and(|pull_request| pull_request.merge_capabilities.auto_merge_enabled)
        );
    });
    assert_eq!(api.calls(), vec!["merge_pull_request_when_ready"]);
    assert_eq!(
        api.mutations(),
        vec!["merge_pull_request_when_ready(\"pr-node\", \"abc123\")"]
    );
    assert_eq!(reports.inbox_requests(), vec!["reload"]);
}
