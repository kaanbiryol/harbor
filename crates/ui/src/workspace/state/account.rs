use crate::workspace::PullRequestInboxCache;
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
}
