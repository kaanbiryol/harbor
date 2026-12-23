use std::collections::HashMap;

use harbor_domain::{PullRequest, RepoId};

use crate::workspace::PullRequestInboxCache;
use crate::workspace::for_you::ForYouState;
use crate::workspace::in_progress::InProgressState;
use crate::workspace::location_history::LocationHistory;
use crate::workspace::notifications::NotificationState;

/// State derived from the signed-in GitHub account. It is replaced wholesale when the
/// account signs out or changes, so account data added here cannot leak into the next one.
/// The detail view keeps its own account caches in `DetailAccount`.
#[derive(Default)]
pub(crate) struct AccountState {
    pub(crate) login: Option<String>,
    pub(crate) login_lookup_running: bool,
    pub(crate) inbox_cache: PullRequestInboxCache,
    pub(crate) notification_state: NotificationState,
    pub(crate) for_you: ForYouState,
    pub(crate) in_progress: InProgressState,
    pub(crate) location_history: LocationHistory,
    /// A pull request from another repository to open once that repository's inbox loads,
    /// whether search, a notification or a pasted link asked for it.
    pub(crate) pending_pull_request: Option<PullRequest>,
    pub(crate) repository_signals: HashMap<RepoId, RepositorySignals>,
}

/// What waits on the viewer in one repository, as the repository sidebar shows it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RepositorySignals {
    /// Open pull requests that request the viewer's review.
    pub(crate) review_requests: usize,
    /// The viewer's open pull requests with failing checks.
    pub(crate) failing: usize,
    /// The viewer's open pull requests that are approved with passing checks.
    pub(crate) ready: usize,
}
