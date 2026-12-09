use crate::workspace::notifications::NotificationState;
use crate::workspace::{
    PullRequestDetailCache, PullRequestInboxCache, changed_file_cache::ChangedFileTreeCache,
};

/// State derived from the signed-in GitHub account. It is replaced wholesale when the
/// account signs out or changes, so account data added here cannot leak into the next one.
#[derive(Default)]
pub(crate) struct AccountState {
    pub(crate) login: Option<String>,
    pub(crate) detail_cache: PullRequestDetailCache,
    pub(crate) inbox_cache: PullRequestInboxCache,
    pub(crate) changed_file_cache: ChangedFileTreeCache,
    pub(crate) notification_state: NotificationState,
}
