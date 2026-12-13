mod cache;
mod changed_files;
mod commands;
mod description;
mod description_actions;
pub(crate) mod diff_display;
mod loading;
pub(crate) mod metadata_actions;
pub(crate) mod panels;
mod patch;
mod render;
mod repository_actions;
mod reviews;
mod stacks;
mod state;
mod state_reset;
#[cfg(test)]
mod tests;
mod view;
mod workflow_logs;

pub(crate) use cache::PullRequestDetailCacheKey;
pub(crate) use changed_files::ChangedFilesUiState;
pub(crate) use commands::{
    DEFAULT_REQUEST_CHANGES_BODY, PullRequestAction, PullRequestActionKind,
    PullRequestMetadataField, WorkflowAction,
};
pub(crate) use harbor_domain::changed_files::{
    ChangedFileFilters, ChangedFileFolderRow, ChangedFileRow, ChangedFileTreeRow,
    ChangedFileTypeFilter, changed_file_type_filters,
};
pub(crate) use patch::{PullRequestPatch, StackQueueChange};
#[cfg(test)]
pub(crate) use render::HeaderCopyTarget;
pub(crate) use reviews::{
    OpenReviewActionCommentDialog, PendingReviewSession, ReviewActionCommentDialogState,
    ReviewActionCommentTarget, ReviewCommentSubmission, ReviewCommentUiError, ReviewComposer,
    ReviewComposerState, ReviewData, ReviewLineSelection, ReviewLineTarget, ReviewReactionAction,
    ReviewReactionKey, ReviewRuntimeState, ReviewThreadUiError, review_comment_pending_sync,
    review_range_from_targets, review_reaction,
};
pub(crate) use state::{
    DescriptionEdit, DraftOwner, OverviewMarkdownState, PullRequestDetailLoadedState,
    RepositoryActionsTaskKind, SelectedPullRequestTaskKind, overview_model,
};
pub(crate) use view::{
    DetailContext, DetailOverlay, PullRequestDetailEvent, PullRequestDetailView,
};
