use crate::{MergeQueueState, MergeState, PullRequest, PullRequestState, ReviewDecision};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PullRequestRowSignal {
    MergeConflict,
    ChangesRequested,
    ReviewNeeded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PullRequestMergeQueueStatus {
    Waiting,
    Queued,
}

impl PullRequestMergeQueueStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting to queue",
            Self::Queued => "Queued to merge",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Waiting => "Requirements must pass before this pull request enters the queue",
            Self::Queued => "GitHub will merge this pull request through the merge queue",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeControl {
    QueueStatus(PullRequestMergeQueueStatus),
    MergeWhenReady,
    Merge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeBypassPlacement {
    MergeMenu,
    Separate,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeActionPlan {
    pub bypass_enabled: bool,
    pub control: MergeControl,
    pub disabled: bool,
    pub tooltip: String,
    pub bypass_placement: Option<MergeBypassPlacement>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PullRequestReadiness {
    Conflicts,
    ChecksFailed,
    ChecksPending,
    Draft,
    ChangesRequested,
    ReviewRequired,
    ConversationsOpen,
    Ready,
}

impl PullRequestReadiness {
    pub fn label(self) -> &'static str {
        match self {
            Self::Conflicts => "Conflicts",
            Self::ChecksFailed => "Checks failed",
            Self::ChecksPending => "Checks pending",
            Self::Draft => "Draft",
            Self::ChangesRequested => "Changes requested",
            Self::ReviewRequired => "Review required",
            Self::ConversationsOpen => "Conversations open",
            Self::Ready => "Ready",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Conflicts => "Resolve conflicts to merge.",
            Self::ChecksFailed => "Fix failing checks.",
            Self::ChecksPending => "Waiting for checks.",
            Self::Draft => "Not ready for review.",
            Self::ChangesRequested => "Address review feedback.",
            Self::ReviewRequired => "Approval needed to merge.",
            Self::ConversationsOpen => "Resolve threads to merge.",
            Self::Ready => "Ready to merge.",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeReadiness {
    Conflicts,
    Blocked,
    Behind,
    Unknown,
    WaitingForApproval,
    ConversationsOpen,
    ChecksPending,
    Ready,
}

impl MergeReadiness {
    pub fn label(self) -> &'static str {
        match self {
            Self::Conflicts => "Conflicts",
            Self::Blocked
            | Self::WaitingForApproval
            | Self::ConversationsOpen
            | Self::ChecksPending => "Blocked",
            Self::Behind => "Behind",
            Self::Unknown => "Unknown",
            Self::Ready => "Ready",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Conflicts => "Resolve merge conflicts",
            Self::Blocked => "Requirements not met",
            Self::Behind => "Update branch",
            Self::Unknown => "Status unavailable",
            Self::WaitingForApproval => "Waiting for approval",
            Self::ConversationsOpen => "Resolve open threads",
            Self::ChecksPending => "Waiting for checks",
            Self::Ready => "Requirements met",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewReadiness {
    Approved,
    ChangesRequested,
    Pending,
}

impl ReviewReadiness {
    pub fn label(self) -> &'static str {
        match self {
            Self::Approved => "Approved",
            Self::ChangesRequested => "Changes requested",
            Self::Pending => "Pending",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Approved => "Approvals received",
            Self::ChangesRequested => "Changes were requested",
            Self::Pending => "1 approval required",
        }
    }
}

pub fn review_action_blocker(pr: &PullRequest) -> Option<String> {
    if pr.state != PullRequestState::Open {
        Some(format!("PR #{} is not open", pr.number))
    } else {
        None
    }
}

pub fn pull_request_readiness(pr: &PullRequest) -> PullRequestReadiness {
    if pr.merge_state == Some(MergeState::Dirty) {
        PullRequestReadiness::Conflicts
    } else if pr.checks_summary.failed > 0 {
        PullRequestReadiness::ChecksFailed
    } else if pr.checks_summary.pending > 0 {
        PullRequestReadiness::ChecksPending
    } else if pr.is_draft {
        PullRequestReadiness::Draft
    } else if pr.review_decision == Some(ReviewDecision::ChangesRequested) {
        PullRequestReadiness::ChangesRequested
    } else if pr.review_decision != Some(ReviewDecision::Approved) {
        PullRequestReadiness::ReviewRequired
    } else if pr.unresolved_threads > 0 {
        PullRequestReadiness::ConversationsOpen
    } else {
        PullRequestReadiness::Ready
    }
}

pub fn review_readiness(decision: Option<ReviewDecision>) -> ReviewReadiness {
    match decision {
        Some(ReviewDecision::Approved) => ReviewReadiness::Approved,
        Some(ReviewDecision::ChangesRequested) => ReviewReadiness::ChangesRequested,
        Some(ReviewDecision::ReviewRequired) | None => ReviewReadiness::Pending,
    }
}

pub fn merge_readiness(pr: &PullRequest) -> MergeReadiness {
    match pr.merge_state {
        Some(MergeState::Dirty) => MergeReadiness::Conflicts,
        Some(MergeState::Blocked) => MergeReadiness::Blocked,
        Some(MergeState::Behind) => MergeReadiness::Behind,
        Some(MergeState::Unknown) | None => MergeReadiness::Unknown,
        Some(MergeState::Clean) if pr.review_decision != Some(ReviewDecision::Approved) => {
            MergeReadiness::WaitingForApproval
        }
        Some(MergeState::Clean) if pr.unresolved_threads > 0 => MergeReadiness::ConversationsOpen,
        Some(MergeState::Clean)
            if pr.checks_summary.failed > 0 || pr.checks_summary.pending > 0 =>
        {
            MergeReadiness::ChecksPending
        }
        Some(MergeState::Clean) => MergeReadiness::Ready,
    }
}

pub fn merge_blocker(pr: &PullRequest) -> Option<String> {
    if pr.state != PullRequestState::Open {
        return Some(format!("PR #{} is not open", pr.number));
    }

    if pr.is_draft {
        return Some(format!("PR #{} is still a draft", pr.number));
    }

    if pr.head_sha.is_empty() {
        return Some(format!("PR #{} is missing a head SHA", pr.number));
    }

    match pr.merge_state {
        Some(MergeState::Clean) => {}
        Some(MergeState::Dirty) => {
            return Some(format!("PR #{} has merge conflicts", pr.number));
        }
        Some(MergeState::Blocked) => {
            return Some(format!("PR #{} is blocked by repository rules", pr.number));
        }
        Some(MergeState::Behind) => {
            return Some(format!("PR #{} is behind the base branch", pr.number));
        }
        Some(MergeState::Unknown) | None => {
            return Some(format!(
                "PR #{} is not confirmed mergeable by GitHub",
                pr.number
            ));
        }
    }

    if pr.checks_summary.failed > 0 {
        return Some(format!("PR #{} still has failing checks", pr.number));
    }

    if pr.checks_summary.pending > 0 {
        return Some(format!("PR #{} still has pending checks", pr.number));
    }

    if pr.unresolved_threads > 0 {
        return Some(format!(
            "PR #{} still has {} unresolved review threads",
            pr.number, pr.unresolved_threads
        ));
    }

    None
}

pub fn merge_when_ready_blocker(pr: &PullRequest) -> Option<String> {
    if pr.state != PullRequestState::Open {
        return Some(format!("PR #{} is not open", pr.number));
    }
    if pr.is_draft {
        return Some(format!("PR #{} is still a draft", pr.number));
    }
    if pr.node_id.is_empty() || pr.head_sha.is_empty() {
        return Some(format!(
            "PR #{} is missing GitHub merge metadata",
            pr.number
        ));
    }

    match pr.merge_capabilities.queue_state {
        MergeQueueState::Unknown => {
            return Some("Loading merge queue settings from GitHub".to_string());
        }
        MergeQueueState::Disabled => {
            return Some(format!("PR #{} does not target a merge queue", pr.number));
        }
        MergeQueueState::Queued => {
            return Some(format!("PR #{} is already queued to merge", pr.number));
        }
        MergeQueueState::Enabled => {}
    }

    if pr.merge_capabilities.auto_merge_enabled {
        return Some(format!(
            "PR #{} is already set to merge when ready",
            pr.number
        ));
    }
    if !pr.merge_capabilities.viewer_can_queue {
        return Some(format!(
            "You do not have permission to queue PR #{}",
            pr.number
        ));
    }

    None
}

pub fn merge_without_requirements_blocker(pr: &PullRequest) -> Option<String> {
    if !pr.merge_capabilities.viewer_can_merge_as_admin {
        return Some(format!(
            "You do not have permission to bypass requirements for PR #{}",
            pr.number
        ));
    }
    if pr.state != PullRequestState::Open {
        return Some(format!("PR #{} is not open", pr.number));
    }
    if pr.is_draft {
        return Some(format!("PR #{} is still a draft", pr.number));
    }
    if pr.head_sha.is_empty() {
        return Some(format!("PR #{} is missing a head SHA", pr.number));
    }

    match pr.merge_state {
        Some(MergeState::Dirty) => Some(format!("PR #{} has merge conflicts", pr.number)),
        Some(MergeState::Unknown) | None => Some(format!(
            "PR #{} is not confirmed mergeable by GitHub",
            pr.number
        )),
        Some(MergeState::Clean | MergeState::Blocked | MergeState::Behind) => None,
    }
}

pub fn merge_action_plan(
    pr: &PullRequest,
    bypass_requested: bool,
    action_running: bool,
) -> MergeActionPlan {
    let bypass_available = pr.merge_capabilities.viewer_can_merge_as_admin;
    let bypass_enabled = bypass_available && bypass_requested;
    let queue_state = pr.merge_capabilities.queue_state;
    let show_bypass = bypass_available
        && (queue_state != MergeQueueState::Disabled || merge_blocker(pr).is_some());
    let blocker = if bypass_enabled {
        merge_without_requirements_blocker(pr)
    } else {
        match queue_state {
            MergeQueueState::Unknown => {
                Some("Loading merge queue settings from GitHub".to_string())
            }
            MergeQueueState::Enabled | MergeQueueState::Queued => merge_when_ready_blocker(pr),
            MergeQueueState::Disabled => merge_blocker(pr),
        }
    };
    let disabled = action_running || blocker.is_some();
    let tooltip = blocker.unwrap_or_else(|| {
        if bypass_enabled {
            "Merge immediately without waiting for requirements".to_string()
        } else if queue_state == MergeQueueState::Enabled {
            "Add pull request to the merge queue when requirements are met".to_string()
        } else {
            "Merge pull request".to_string()
        }
    });
    let control = match pull_request_merge_queue_status(pr).filter(|_| !bypass_enabled) {
        Some(status) => MergeControl::QueueStatus(status),
        None if !bypass_enabled && queue_state == MergeQueueState::Enabled => {
            MergeControl::MergeWhenReady
        }
        None => MergeControl::Merge,
    };
    let bypass_placement = show_bypass.then_some(
        if !disabled && !matches!(control, MergeControl::QueueStatus(_)) {
            MergeBypassPlacement::MergeMenu
        } else {
            MergeBypassPlacement::Separate
        },
    );

    MergeActionPlan {
        bypass_enabled,
        control,
        disabled,
        tooltip,
        bypass_placement,
    }
}

pub fn pull_request_row_signal(pr: &PullRequest) -> Option<PullRequestRowSignal> {
    if pr.state != PullRequestState::Open || pr.is_draft {
        return None;
    }

    if pr.merge_state == Some(MergeState::Dirty) {
        Some(PullRequestRowSignal::MergeConflict)
    } else {
        match pr.review_decision {
            Some(ReviewDecision::ChangesRequested) => Some(PullRequestRowSignal::ChangesRequested),
            Some(ReviewDecision::ReviewRequired) => Some(PullRequestRowSignal::ReviewNeeded),
            Some(ReviewDecision::Approved) | None => None,
        }
    }
}

pub fn pull_request_merge_queue_status(pr: &PullRequest) -> Option<PullRequestMergeQueueStatus> {
    if pr.state != PullRequestState::Open {
        return None;
    }

    match pr.merge_capabilities.queue_state {
        MergeQueueState::Queued => Some(PullRequestMergeQueueStatus::Queued),
        MergeQueueState::Enabled if pr.merge_capabilities.auto_merge_enabled => {
            Some(PullRequestMergeQueueStatus::Waiting)
        }
        MergeQueueState::Unknown | MergeQueueState::Disabled | MergeQueueState::Enabled => None,
    }
}

pub fn is_ready_to_merge(pr: &PullRequest) -> bool {
    pr.state == PullRequestState::Open
        && !pr.is_draft
        && pr.merge_state == Some(MergeState::Clean)
        && pr.checks_summary.total > 0
        && pr.checks_summary.failed == 0
        && pr.checks_summary.pending == 0
        && pr.unresolved_threads == 0
        && !matches!(
            pr.review_decision,
            Some(ReviewDecision::ChangesRequested | ReviewDecision::ReviewRequired)
        )
}

/// Sections of the grouped pull request list, in display order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PullRequestInboxGroup {
    NeedsYourReview,
    /// All open lists the viewer's own pull requests, then everything else, after their review
    /// requests.
    YourPullRequests,
    EverythingElse,
    NeedsAttention,
    FailingChecks,
    ReadyToMerge,
    InReview,
    Drafts,
    Merged,
    Closed,
}

impl PullRequestInboxGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsYourReview => "Needs your review",
            Self::YourPullRequests => "Your pull requests",
            Self::EverythingElse => "Everything else",
            Self::NeedsAttention => "Needs attention",
            Self::FailingChecks => "Failing checks",
            Self::ReadyToMerge => "Ready to merge",
            Self::InReview => "In review",
            Self::Drafts => "Drafts",
            Self::Merged => "Merged",
            Self::Closed => "Closed",
        }
    }
}

pub fn pull_request_inbox_group(
    pr: &PullRequest,
    viewer_login: Option<&str>,
) -> PullRequestInboxGroup {
    match pr.state {
        PullRequestState::Merged => return PullRequestInboxGroup::Merged,
        PullRequestState::Closed => return PullRequestInboxGroup::Closed,
        PullRequestState::Open => {}
    }
    if pr.is_draft {
        return PullRequestInboxGroup::Drafts;
    }

    let review_requested_from_viewer = viewer_login.is_some_and(|login| {
        pr.requested_reviewers
            .iter()
            .any(|reviewer| reviewer.login.eq_ignore_ascii_case(login))
    });
    if review_requested_from_viewer {
        PullRequestInboxGroup::NeedsYourReview
    } else if matches!(
        pull_request_row_signal(pr),
        Some(PullRequestRowSignal::MergeConflict | PullRequestRowSignal::ChangesRequested)
    ) {
        PullRequestInboxGroup::NeedsAttention
    } else if pr.checks_summary.failed > 0 {
        PullRequestInboxGroup::FailingChecks
    } else if is_ready_to_merge(pr) {
        PullRequestInboxGroup::ReadyToMerge
    } else {
        PullRequestInboxGroup::InReview
    }
}

#[cfg(test)]
mod tests;
