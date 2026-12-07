use std::sync::Arc;

use gpui::{ListOffset, px};
use harbor_domain::{
    PullRequestComment, PullRequestCommit, PullRequestReview, ReviewThread, ReviewThreadState,
    reviews::{OverviewTimelineItem, overview_timeline_items},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum OverviewPanelItem {
    DescriptionHeader,
    DescriptionBlock { index: usize },
    DescriptionEmpty,
    DescriptionEditor,
    ActivityHeader,
    Commit { sha: String },
    Comment { id: String },
    Review { id: String },
    Thread { id: String },
    Message(OverviewTimelineMessage),
    Composer,
    Opened,
}

impl OverviewPanelItem {
    pub(super) fn key(&self) -> String {
        match self {
            Self::DescriptionHeader => "description:header".to_string(),
            Self::DescriptionBlock { index } => format!("description:block:{index}"),
            Self::DescriptionEmpty => "description:empty".to_string(),
            Self::DescriptionEditor => "description:editor".to_string(),
            Self::ActivityHeader => "activity:header".to_string(),
            Self::Commit { sha } => format!("commit:{sha}"),
            Self::Comment { id } => format!("comment:{id}"),
            Self::Review { id } => format!("review:{id}"),
            Self::Thread { id } => format!("thread:{id}"),
            Self::Message(OverviewTimelineMessage::Empty) => "activity:empty".to_string(),
            Self::Message(OverviewTimelineMessage::Error(_)) => "activity:error".to_string(),
            Self::Composer => "composer".to_string(),
            Self::Opened => "activity:opened".to_string(),
        }
    }
}

/// Overview rows built from one set of loaded data, reused until that data changes so
/// scrolling does not rebuild and re-sort the whole timeline every frame.
pub(crate) struct OverviewPanelItemsCache {
    pub(super) inputs: OverviewPanelItemsInputs,
    pub(super) items: Arc<[OverviewPanelItem]>,
    pub(super) unresolved_thread_count: usize,
}

pub(super) struct OverviewPanelItemsInputs {
    pub(super) description: OverviewDescriptionItems,
    pub(super) data: OverviewPanelData,
    pub(super) error: Option<String>,
    pub(super) unresolved_threads_only: bool,
}

impl OverviewPanelItemsInputs {
    pub(super) fn matches(&self, other: &Self) -> bool {
        self.description == other.description
            && self.data.is_same(&other.data)
            && self.error == other.error
            && self.unresolved_threads_only == other.unresolved_threads_only
    }
}

/// Loaded data is replaced with new `Arc`s rather than edited in place, and holding these
/// clones keeps the old allocations alive, so pointer equality means the data is unchanged.
#[derive(Clone)]
pub(super) struct OverviewPanelData {
    pub(super) commits: Arc<Vec<PullRequestCommit>>,
    pub(super) reviews: Arc<Vec<PullRequestReview>>,
    pub(super) comments: Arc<Vec<PullRequestComment>>,
    pub(super) threads: Arc<Vec<ReviewThread>>,
}

impl OverviewPanelData {
    fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.commits, &other.commits)
            && Arc::ptr_eq(&self.reviews, &other.reviews)
            && Arc::ptr_eq(&self.comments, &other.comments)
            && Arc::ptr_eq(&self.threads, &other.threads)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OverviewDescriptionItems {
    Blocks(usize),
    Empty,
    Editor,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum OverviewTimelineMessage {
    Empty,
    Error(String),
}

pub(super) fn sync_overview_list_items(
    list_state: &gpui::ListState,
    previous_keys: &mut Vec<String>,
    next_keys: Vec<String>,
) {
    let scroll_top = list_state.logical_scroll_top();
    let was_at_top = scroll_top.item_ix == 0 && scroll_top.offset_in_item == px(0.0);
    let current_item_count = list_state.item_count();
    if current_item_count != previous_keys.len() {
        if current_item_count == 0 {
            list_state.reset(next_keys.len());
        } else {
            list_state.splice(0..current_item_count, next_keys.len());
        }
        if was_at_top {
            list_state.scroll_to(ListOffset::default());
        }
        *previous_keys = next_keys;
        return;
    }

    if previous_keys == &next_keys {
        return;
    }

    let prefix_len = previous_keys
        .iter()
        .zip(&next_keys)
        .take_while(|(previous, next)| previous == next)
        .count();
    let mut previous_suffix_start = previous_keys.len();
    let mut next_suffix_start = next_keys.len();
    while previous_suffix_start > prefix_len
        && next_suffix_start > prefix_len
        && previous_keys[previous_suffix_start - 1] == next_keys[next_suffix_start - 1]
    {
        previous_suffix_start -= 1;
        next_suffix_start -= 1;
    }

    list_state.splice(
        prefix_len..previous_suffix_start,
        next_suffix_start - prefix_len,
    );
    if was_at_top {
        list_state.scroll_to(ListOffset::default());
    }
    *previous_keys = next_keys;
}

pub(super) fn overview_has_unresolved_threads(threads: &[ReviewThread]) -> bool {
    threads
        .iter()
        .any(|thread| thread.state == ReviewThreadState::Unresolved)
}

pub(super) fn overview_thread_item_index(
    items: &[OverviewPanelItem],
    thread_id: &str,
) -> Option<usize> {
    items
        .iter()
        .position(|item| matches!(item, OverviewPanelItem::Thread { id } if id == thread_id))
}

pub(super) fn overview_panel_items(
    description: OverviewDescriptionItems,
    commits: &[PullRequestCommit],
    reviews: &[PullRequestReview],
    comments: &[PullRequestComment],
    threads: &[ReviewThread],
    error: Option<&str>,
    unresolved_threads_only: bool,
) -> Vec<OverviewPanelItem> {
    let mut timeline_items = overview_timeline_items(commits, reviews, comments, threads);
    // The filter is ignored once nothing is unresolved so resolving the last thread
    // falls back to the full timeline instead of an empty list.
    if unresolved_threads_only && overview_has_unresolved_threads(threads) {
        timeline_items.retain(|item| {
            matches!(item, OverviewTimelineItem::Thread(thread) if thread.state == ReviewThreadState::Unresolved)
        });
    }
    let description_item_count = match description {
        OverviewDescriptionItems::Blocks(block_count) => block_count,
        OverviewDescriptionItems::Empty | OverviewDescriptionItems::Editor => 1,
    };
    let mut items = Vec::with_capacity(timeline_items.len() + description_item_count + 5);
    items.push(OverviewPanelItem::DescriptionHeader);
    match description {
        OverviewDescriptionItems::Blocks(block_count) => {
            items.extend(
                (0..block_count).map(|index| OverviewPanelItem::DescriptionBlock { index }),
            );
        }
        OverviewDescriptionItems::Empty => items.push(OverviewPanelItem::DescriptionEmpty),
        OverviewDescriptionItems::Editor => items.push(OverviewPanelItem::DescriptionEditor),
    }
    items.push(OverviewPanelItem::ActivityHeader);
    // Newest first: the composer and latest activity lead, the opening event closes the list.
    items.push(OverviewPanelItem::Composer);

    if let Some(error) = error {
        items.push(OverviewPanelItem::Message(OverviewTimelineMessage::Error(
            error.to_string(),
        )));
    }

    if timeline_items.is_empty() && error.is_none() {
        items.push(OverviewPanelItem::Message(OverviewTimelineMessage::Empty));
    } else {
        items.extend(timeline_items.into_iter().map(|item| match item {
            OverviewTimelineItem::Commit(commit) => OverviewPanelItem::Commit {
                sha: commit.sha.clone(),
            },
            OverviewTimelineItem::Comment(comment) => OverviewPanelItem::Comment {
                id: comment.id.clone(),
            },
            OverviewTimelineItem::Review(review) => OverviewPanelItem::Review {
                id: review.id.clone(),
            },
            OverviewTimelineItem::Thread(thread) => OverviewPanelItem::Thread {
                id: thread.id.clone(),
            },
        }));
    }

    items.push(OverviewPanelItem::Opened);
    items
}
