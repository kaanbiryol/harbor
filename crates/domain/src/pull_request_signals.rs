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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeActionPlan {
    pub bypass_enabled: bool,
    pub control: MergeControl,
    pub disabled: bool,
    pub tooltip: String,
    pub show_bypass: bool,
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

/// Why the viewer cannot approve `pr` or request changes on it.
pub fn review_action_blocker(pr: &PullRequest, viewer: Option<&str>) -> Option<String> {
    if pr.state != PullRequestState::Open {
        Some(format!("PR #{} is not open", pr.number))
    } else if viewer.is_some_and(|viewer| viewer.eq_ignore_ascii_case(&pr.author)) {
        Some("You can't approve or request changes on your own pull request".to_string())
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

/// Why a merge action is unavailable for a pull request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeBlocker {
    NotOpen,
    Draft,
    MissingHeadSha,
    MissingMergeMetadata,
    Conflicts,
    BlockedByRules,
    BehindBase,
    MergeabilityUnknown,
    FailingChecks,
    PendingChecks,
    UnresolvedThreads(usize),
    QueueSettingsLoading,
    NoMergeQueue,
    RequiresMergeQueue,
    AlreadyQueued,
    AutoMergeEnabled,
    CannotQueue,
    CannotBypass,
}

impl MergeBlocker {
    pub fn message(self, number: u64) -> String {
        match self {
            Self::NotOpen => format!("PR #{number} is not open"),
            Self::Draft => format!("PR #{number} is still a draft"),
            Self::MissingHeadSha => format!("PR #{number} is missing a head SHA"),
            Self::MissingMergeMetadata => format!("PR #{number} is missing GitHub merge metadata"),
            Self::Conflicts => format!("PR #{number} has merge conflicts"),
            Self::BlockedByRules => format!("PR #{number} is blocked by repository rules"),
            Self::BehindBase => format!("PR #{number} is behind the base branch"),
            Self::MergeabilityUnknown => {
                format!("PR #{number} is not confirmed mergeable by GitHub")
            }
            Self::FailingChecks => format!("PR #{number} still has failing checks"),
            Self::PendingChecks => format!("PR #{number} still has pending checks"),
            Self::UnresolvedThreads(count) => {
                format!("PR #{number} still has {count} unresolved review threads")
            }
            Self::QueueSettingsLoading => "Loading merge queue settings from GitHub".to_string(),
            Self::NoMergeQueue => format!("PR #{number} does not target a merge queue"),
            Self::RequiresMergeQueue => {
                format!("PR #{number} must be merged through its merge queue")
            }
            Self::AlreadyQueued => format!("PR #{number} is already queued to merge"),
            Self::AutoMergeEnabled => format!("PR #{number} is already set to merge when ready"),
            Self::CannotQueue => format!("You do not have permission to queue PR #{number}"),
            Self::CannotBypass => {
                format!("You do not have permission to bypass requirements for PR #{number}")
            }
        }
    }
}

fn mergeable_state_blocker(pr: &PullRequest) -> Option<MergeBlocker> {
    if pr.state != PullRequestState::Open {
        Some(MergeBlocker::NotOpen)
    } else if pr.is_draft {
        Some(MergeBlocker::Draft)
    } else if pr.head_sha.is_empty() {
        Some(MergeBlocker::MissingHeadSha)
    } else {
        None
    }
}

pub fn merge_blocker(pr: &PullRequest) -> Option<MergeBlocker> {
    if let Some(blocker) = mergeable_state_blocker(pr) {
        return Some(blocker);
    }
    let blocker = match pr.merge_state {
        Some(MergeState::Clean) if pr.checks_summary.failed > 0 => MergeBlocker::FailingChecks,
        Some(MergeState::Clean) if pr.checks_summary.pending > 0 => MergeBlocker::PendingChecks,
        Some(MergeState::Clean) if pr.unresolved_threads > 0 => {
            MergeBlocker::UnresolvedThreads(pr.unresolved_threads)
        }
        Some(MergeState::Clean) => return None,
        Some(MergeState::Dirty) => MergeBlocker::Conflicts,
        Some(MergeState::Blocked) => MergeBlocker::BlockedByRules,
        Some(MergeState::Behind) => MergeBlocker::BehindBase,
        Some(MergeState::Unknown) | None => MergeBlocker::MergeabilityUnknown,
    };
    Some(blocker)
}

pub fn merge_when_ready_blocker(pr: &PullRequest) -> Option<MergeBlocker> {
    if pr.state != PullRequestState::Open {
        return Some(MergeBlocker::NotOpen);
    }
    if pr.is_draft {
        return Some(MergeBlocker::Draft);
    }
    if pr.node_id.is_empty() || pr.head_sha.is_empty() {
        return Some(MergeBlocker::MissingMergeMetadata);
    }
    match pr.merge_capabilities.queue_state {
        MergeQueueState::Unknown => Some(MergeBlocker::QueueSettingsLoading),
        MergeQueueState::Disabled => Some(MergeBlocker::NoMergeQueue),
        MergeQueueState::Queued => Some(MergeBlocker::AlreadyQueued),
        MergeQueueState::Enabled if pr.merge_capabilities.auto_merge_enabled => {
            Some(MergeBlocker::AutoMergeEnabled)
        }
        MergeQueueState::Enabled if !pr.merge_capabilities.viewer_can_queue => {
            Some(MergeBlocker::CannotQueue)
        }
        MergeQueueState::Enabled => None,
    }
}

pub fn merge_without_requirements_blocker(pr: &PullRequest) -> Option<MergeBlocker> {
    if !pr.merge_capabilities.viewer_can_merge_as_admin {
        return Some(MergeBlocker::CannotBypass);
    }
    if let Some(blocker) = mergeable_state_blocker(pr) {
        return Some(blocker);
    }
    match pr.merge_state {
        Some(MergeState::Dirty) => Some(MergeBlocker::Conflicts),
        Some(MergeState::Unknown) | None => Some(MergeBlocker::MergeabilityUnknown),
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
        && (bypass_enabled
            || queue_state != MergeQueueState::Disabled
            || merge_blocker(pr).is_some());
    let blocker = if bypass_enabled {
        merge_without_requirements_blocker(pr)
    } else {
        match queue_state {
            MergeQueueState::Unknown => Some(MergeBlocker::QueueSettingsLoading),
            MergeQueueState::Enabled | MergeQueueState::Queued => merge_when_ready_blocker(pr),
            MergeQueueState::Disabled => merge_blocker(pr),
        }
    };
    let disabled = action_running || blocker.is_some();
    let tooltip = blocker.map_or_else(
        || {
            if bypass_enabled {
                "Merge immediately without waiting for requirements".to_string()
            } else if queue_state == MergeQueueState::Enabled {
                "Add pull request to the merge queue when requirements are met".to_string()
            } else {
                "Merge pull request".to_string()
            }
        },
        |blocker| blocker.message(pr.number),
    );
    let control = match pull_request_merge_queue_status(pr).filter(|_| !bypass_enabled) {
        Some(status) => MergeControl::QueueStatus(status),
        None if !bypass_enabled && queue_state == MergeQueueState::Enabled => {
            MergeControl::MergeWhenReady
        }
        None => MergeControl::Merge,
    };
    MergeActionPlan {
        bypass_enabled,
        control,
        disabled,
        tooltip,
        show_bypass,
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
    if pr.state != PullRequestState::Open || pr.is_draft {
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
    CommentsToAddress,
    ReadyToMerge,
    /// For You also lists what the viewer was notified about, next to pull requests.
    Mentions,
    Assigned,
    TeamMentions,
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
            Self::CommentsToAddress => "Comments to address",
            Self::ReadyToMerge => "Ready to merge",
            Self::Mentions => "Mentions",
            Self::Assigned => "Assigned to you",
            Self::TeamMentions => "Team mentions",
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

/// Where one of the viewer's own pull requests goes in their cross-repository list, or `None`
/// while it waits on someone else.
pub fn authored_pull_request_needing_viewer(pr: &PullRequest) -> Option<PullRequestInboxGroup> {
    let group = pull_request_inbox_group(pr, None);
    match group {
        PullRequestInboxGroup::NeedsAttention | PullRequestInboxGroup::FailingChecks => Some(group),
        // GitHub merges a queued pull request on its own.
        PullRequestInboxGroup::ReadyToMerge | PullRequestInboxGroup::InReview
            if pull_request_merge_queue_status(pr).is_some() =>
        {
            None
        }
        PullRequestInboxGroup::ReadyToMerge => Some(group),
        PullRequestInboxGroup::InReview if pr.unresolved_threads > 0 => {
            Some(PullRequestInboxGroup::CommentsToAddress)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
