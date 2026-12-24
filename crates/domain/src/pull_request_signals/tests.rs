use super::*;
use crate::{
    ChecksSummary, PullRequestMergeCapabilities, PullRequestPerson, test_fixtures::pull_request,
};

#[test]
fn missing_checks_and_review_do_not_add_a_row_signal() {
    let mut pr = pull_request();
    pr.checks_summary = ChecksSummary::default();

    assert_eq!(pull_request_row_signal(&pr), None);
}

#[test]
fn conflict_takes_priority_over_review_feedback() {
    let mut pr = pull_request();
    pr.merge_state = Some(MergeState::Dirty);
    pr.checks_summary.failed = 1;
    pr.review_decision = Some(ReviewDecision::ChangesRequested);
    pr.unresolved_threads = 2;

    assert_eq!(
        pull_request_row_signal(&pr),
        Some(PullRequestRowSignal::MergeConflict)
    );

    pr.merge_state = Some(MergeState::Clean);
    assert_eq!(
        pull_request_row_signal(&pr),
        Some(PullRequestRowSignal::ChangesRequested)
    );
}

#[test]
fn changes_requested_without_threads_still_has_review_signal() {
    let mut pr = pull_request();
    pr.review_decision = Some(ReviewDecision::ChangesRequested);

    assert_eq!(
        pull_request_row_signal(&pr),
        Some(PullRequestRowSignal::ChangesRequested)
    );
}

#[test]
fn approval_and_threads_do_not_add_row_signals() {
    let mut pr = pull_request();
    pr.review_decision = Some(ReviewDecision::Approved);

    assert_eq!(pull_request_row_signal(&pr), None);

    pr.unresolved_threads = 2;
    assert_eq!(pull_request_row_signal(&pr), None);
}

#[test]
fn queue_status_remains_available_without_adding_row_signals() {
    let mut pr = pull_request();
    pr.review_decision = Some(ReviewDecision::Approved);
    pr.merge_capabilities = PullRequestMergeCapabilities {
        queue_state: MergeQueueState::Enabled,
        auto_merge_enabled: true,
        ..Default::default()
    };

    assert_eq!(
        pull_request_merge_queue_status(&pr),
        Some(PullRequestMergeQueueStatus::Waiting)
    );
    assert_eq!(pull_request_row_signal(&pr), None);

    pr.merge_capabilities.queue_state = MergeQueueState::Queued;
    assert_eq!(
        pull_request_merge_queue_status(&pr),
        Some(PullRequestMergeQueueStatus::Queued)
    );
    assert_eq!(pull_request_row_signal(&pr), None);

    pr.is_draft = true;
    assert_eq!(pull_request_merge_queue_status(&pr), None);
    pr.is_draft = false;
    pr.state = PullRequestState::Closed;
    assert_eq!(pull_request_merge_queue_status(&pr), None);
}

#[test]
fn review_required_stays_visible_alongside_ci() {
    let mut pr = pull_request();
    pr.review_decision = Some(ReviewDecision::ReviewRequired);

    for (failed, pending) in [(0, 0), (0, 1), (1, 0)] {
        pr.checks_summary.failed = failed;
        pr.checks_summary.pending = pending;
        assert_eq!(
            pull_request_row_signal(&pr),
            Some(PullRequestRowSignal::ReviewNeeded)
        );
    }
}

#[test]
fn ready_to_merge_requires_a_clean_merge_state() {
    let mut pr = pull_request();
    pr.review_decision = Some(ReviewDecision::Approved);
    assert!(is_ready_to_merge(&pr));

    for merge_state in [
        None,
        Some(MergeState::Unknown),
        Some(MergeState::Blocked),
        Some(MergeState::Behind),
    ] {
        pr.merge_state = merge_state;
        assert!(!is_ready_to_merge(&pr));
    }
}

#[test]
fn ci_status_does_not_add_a_duplicate_blocker_icon() {
    let mut pr = pull_request();
    pr.review_decision = Some(ReviewDecision::Approved);
    pr.checks_summary.failed = 1;
    assert_eq!(pull_request_row_signal(&pr), None);

    pr.checks_summary.failed = 0;
    pr.checks_summary.pending = 1;
    assert_eq!(pull_request_row_signal(&pr), None);
}

#[test]
fn drafts_and_finished_pull_requests_have_no_action_signal() {
    let mut pr = pull_request();
    pr.merge_state = Some(MergeState::Dirty);
    pr.review_decision = Some(ReviewDecision::ChangesRequested);
    pr.checks_summary.failed = 1;

    for (state, is_draft) in [
        (PullRequestState::Open, true),
        (PullRequestState::Closed, false),
        (PullRequestState::Merged, false),
    ] {
        pr.state = state;
        pr.is_draft = is_draft;
        assert!(!is_ready_to_merge(&pr));
        assert_eq!(pull_request_row_signal(&pr), None);
    }
}

#[test]
fn allows_review_actions_for_open_pull_requests() {
    assert_eq!(review_action_blocker(&pull_request(), None), None);
}

#[test]
fn blocks_merge_until_pull_request_is_ready() {
    let mut pr = pull_request();
    pr.checks_summary.pending = 1;

    assert_eq!(
        merge_blocker(&pr)
            .map(|blocker| blocker.message(pr.number))
            .as_deref(),
        Some("PR #7 still has pending checks")
    );

    pr.checks_summary.pending = 0;
    pr.unresolved_threads = 2;

    assert_eq!(
        merge_blocker(&pr)
            .map(|blocker| blocker.message(pr.number))
            .as_deref(),
        Some("PR #7 still has 2 unresolved review threads")
    );
}

#[test]
fn allows_clean_pull_request_merge() {
    assert_eq!(merge_blocker(&pull_request()), None);
}

#[test]
fn merge_when_ready_allows_pending_requirements_for_queue() {
    let mut pr = pull_request();
    pr.checks_summary.pending = 1;
    pr.review_decision = Some(ReviewDecision::ReviewRequired);
    pr.merge_capabilities = PullRequestMergeCapabilities {
        queue_state: MergeQueueState::Enabled,
        viewer_can_queue: true,
        ..Default::default()
    };

    assert_eq!(merge_when_ready_blocker(&pr), None);

    pr.merge_capabilities.queue_state = MergeQueueState::Queued;
    assert_eq!(
        merge_when_ready_blocker(&pr)
            .map(|blocker| blocker.message(pr.number))
            .as_deref(),
        Some("PR #7 is already queued to merge")
    );

    pr.merge_capabilities.queue_state = MergeQueueState::Enabled;
    pr.merge_capabilities.viewer_can_queue = false;
    assert_eq!(
        merge_when_ready_blocker(&pr)
            .map(|blocker| blocker.message(pr.number))
            .as_deref(),
        Some("You do not have permission to queue PR #7")
    );
}

#[test]
fn admin_bypass_ignores_requirements_but_not_conflicts() {
    let mut pr = pull_request();
    pr.merge_state = Some(MergeState::Blocked);
    pr.checks_summary.failed = 1;
    pr.unresolved_threads = 2;
    pr.merge_capabilities.viewer_can_merge_as_admin = true;

    assert_eq!(merge_without_requirements_blocker(&pr), None);

    pr.merge_state = Some(MergeState::Dirty);
    assert_eq!(
        merge_without_requirements_blocker(&pr)
            .map(|blocker| blocker.message(pr.number))
            .as_deref(),
        Some("PR #7 has merge conflicts")
    );
}

#[test]
fn merge_plan_uses_direct_merge_when_queue_is_disabled() {
    let mut pr = pull_request();
    pr.merge_capabilities.queue_state = MergeQueueState::Disabled;

    let plan = merge_action_plan(&pr, false, false);

    assert_eq!(plan.control, MergeControl::Merge);
    assert!(!plan.disabled);
    assert_eq!(plan.tooltip, "Merge pull request");
    assert!(!plan.show_bypass);

    pr.checks_summary.failed = 1;
    let plan = merge_action_plan(&pr, false, false);

    assert!(plan.disabled);
    assert_eq!(plan.tooltip, "PR #7 still has failing checks");
}

#[test]
fn merge_plan_waits_for_queue_settings() {
    let plan = merge_action_plan(&pull_request(), false, false);

    assert_eq!(plan.control, MergeControl::Merge);
    assert!(plan.disabled);
    assert_eq!(plan.tooltip, "Loading merge queue settings from GitHub");
}

#[test]
fn merge_plan_queues_when_merge_queue_is_enabled() {
    let mut pr = pull_request();
    pr.merge_capabilities = PullRequestMergeCapabilities {
        queue_state: MergeQueueState::Enabled,
        viewer_can_queue: true,
        ..Default::default()
    };

    let plan = merge_action_plan(&pr, false, false);

    assert_eq!(plan.control, MergeControl::MergeWhenReady);
    assert_eq!(
        plan.tooltip,
        "Add pull request to the merge queue when requirements are met"
    );

    pr.merge_capabilities.auto_merge_enabled = true;
    assert_eq!(
        merge_action_plan(&pr, false, false).control,
        MergeControl::QueueStatus(PullRequestMergeQueueStatus::Waiting)
    );
}

#[test]
fn merge_plan_offers_admin_bypass_for_a_queue() {
    let mut pr = pull_request();
    pr.merge_capabilities = PullRequestMergeCapabilities {
        queue_state: MergeQueueState::Enabled,
        viewer_can_queue: true,
        viewer_can_merge_as_admin: true,
        ..Default::default()
    };

    assert!(merge_action_plan(&pr, false, false).show_bypass);
    assert!(merge_action_plan(&pr, false, true).show_bypass);

    pr.merge_capabilities.queue_state = MergeQueueState::Queued;
    let plan = merge_action_plan(&pr, false, false);
    assert_eq!(
        plan.control,
        MergeControl::QueueStatus(PullRequestMergeQueueStatus::Queued)
    );
    assert!(plan.show_bypass);

    let plan = merge_action_plan(&pr, true, false);
    assert!(plan.bypass_enabled);
    assert_eq!(plan.control, MergeControl::Merge);
    assert_eq!(
        plan.tooltip,
        "Merge immediately without waiting for requirements"
    );
    assert!(plan.show_bypass);
}

#[test]
fn merge_plan_keeps_selected_bypass_visible_when_blockers_clear() {
    let mut pr = pull_request();
    pr.merge_capabilities.queue_state = MergeQueueState::Disabled;
    pr.merge_capabilities.viewer_can_merge_as_admin = true;
    assert!(merge_blocker(&pr).is_none());
    assert!(!merge_action_plan(&pr, false, false).show_bypass);
    assert!(merge_action_plan(&pr, true, false).show_bypass);
}

#[test]
fn merge_plan_ignores_bypass_request_without_admin_permission() {
    let mut pr = pull_request();
    pr.merge_capabilities.queue_state = MergeQueueState::Disabled;

    let plan = merge_action_plan(&pr, true, false);

    assert!(!plan.bypass_enabled);
    assert!(!plan.show_bypass);
}

#[test]
fn classifies_overview_readiness_in_priority_order() {
    let mut pr = pull_request();
    pr.merge_state = Some(MergeState::Dirty);
    pr.checks_summary.failed = 1;
    pr.review_decision = Some(ReviewDecision::ChangesRequested);
    assert_eq!(pull_request_readiness(&pr), PullRequestReadiness::Conflicts);

    pr.merge_state = Some(MergeState::Clean);
    assert_eq!(
        pull_request_readiness(&pr),
        PullRequestReadiness::ChecksFailed
    );

    pr.checks_summary.failed = 0;
    pr.review_decision = Some(ReviewDecision::Approved);
    pr.unresolved_threads = 1;
    assert_eq!(
        pull_request_readiness(&pr),
        PullRequestReadiness::ConversationsOpen
    );
    assert_eq!(merge_readiness(&pr), MergeReadiness::ConversationsOpen);

    pr.unresolved_threads = 0;
    assert_eq!(pull_request_readiness(&pr), PullRequestReadiness::Ready);
    assert_eq!(merge_readiness(&pr), MergeReadiness::Ready);
}

#[test]
fn keeps_merge_action_eligibility_distinct_from_visual_approval_readiness() {
    let mut pr = pull_request();
    pr.review_decision = None;

    assert_eq!(merge_blocker(&pr), None);
    assert_eq!(merge_readiness(&pr), MergeReadiness::WaitingForApproval);
    assert_eq!(
        pull_request_readiness(&pr),
        PullRequestReadiness::ReviewRequired
    );
}

#[test]
fn inbox_group_puts_review_requests_for_the_viewer_first() {
    let mut pr = pull_request();
    pr.checks_summary.failed = 1;
    pr.requested_reviewers = vec![PullRequestPerson {
        login: "Reviewer".to_string(),
        avatar_url: None,
    }];

    assert_eq!(
        pull_request_inbox_group(&pr, Some("reviewer")),
        PullRequestInboxGroup::NeedsYourReview
    );
    assert_eq!(
        pull_request_inbox_group(&pr, Some("someone-else")),
        PullRequestInboxGroup::FailingChecks
    );
}

#[test]
fn inbox_group_separates_attention_failures_ready_and_in_review() {
    let mut pr = pull_request();
    assert_eq!(
        pull_request_inbox_group(&pr, None),
        PullRequestInboxGroup::ReadyToMerge
    );

    pr.review_decision = Some(ReviewDecision::ReviewRequired);
    assert_eq!(
        pull_request_inbox_group(&pr, None),
        PullRequestInboxGroup::InReview
    );

    pr.review_decision = Some(ReviewDecision::Approved);
    pr.checks_summary.pending = 1;
    assert_eq!(
        pull_request_inbox_group(&pr, None),
        PullRequestInboxGroup::InReview
    );

    pr.checks_summary.failed = 1;
    assert_eq!(
        pull_request_inbox_group(&pr, None),
        PullRequestInboxGroup::FailingChecks
    );

    pr.merge_state = Some(MergeState::Dirty);
    assert_eq!(
        pull_request_inbox_group(&pr, None),
        PullRequestInboxGroup::NeedsAttention
    );
}

#[test]
fn inbox_group_keeps_drafts_and_finished_pull_requests_apart() {
    let mut pr = pull_request();
    pr.is_draft = true;
    pr.merge_state = Some(MergeState::Dirty);
    assert_eq!(
        pull_request_inbox_group(&pr, None),
        PullRequestInboxGroup::Drafts
    );

    pr.state = PullRequestState::Merged;
    assert_eq!(
        pull_request_inbox_group(&pr, None),
        PullRequestInboxGroup::Merged
    );

    pr.state = PullRequestState::Closed;
    assert_eq!(
        pull_request_inbox_group(&pr, None),
        PullRequestInboxGroup::Closed
    );
}

#[test]
fn authored_pull_requests_need_the_viewer_only_when_they_can_act() {
    let mut pr = pull_request();
    assert_eq!(
        authored_pull_request_needing_viewer(&pr),
        Some(PullRequestInboxGroup::ReadyToMerge)
    );

    pr.merge_capabilities.queue_state = MergeQueueState::Queued;
    assert_eq!(authored_pull_request_needing_viewer(&pr), None);

    pr.checks_summary.failed = 1;
    assert_eq!(
        authored_pull_request_needing_viewer(&pr),
        Some(PullRequestInboxGroup::FailingChecks)
    );

    pr.is_draft = true;
    assert_eq!(authored_pull_request_needing_viewer(&pr), None);

    let mut waiting = pull_request();
    waiting.review_decision = Some(ReviewDecision::ReviewRequired);
    assert_eq!(authored_pull_request_needing_viewer(&waiting), None);

    waiting.unresolved_threads = 1;
    let mut approved = pull_request();
    approved.unresolved_threads = 1;
    for pr in [&waiting, &approved] {
        assert_eq!(
            authored_pull_request_needing_viewer(pr),
            Some(PullRequestInboxGroup::CommentsToAddress)
        );
    }
    approved.merge_capabilities.queue_state = MergeQueueState::Queued;
    assert_eq!(authored_pull_request_needing_viewer(&approved), None);
}
