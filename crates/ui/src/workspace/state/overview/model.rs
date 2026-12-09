use std::sync::Arc;

use gpui::{ListOffset, px};

use crate::list_sync::list_splice;
use harbor_domain::{
    PullRequestComment, PullRequestCommit, PullRequestReview, ReviewThread, ReviewThreadState,
    reviews::{OverviewTimelineItem, overview_timeline_items},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum OverviewPanelItem {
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
    pub(crate) fn key(&self) -> String {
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
    pub(crate) inputs: OverviewPanelItemsInputs,
    pub(crate) items: Arc<[OverviewPanelItem]>,
    pub(crate) unresolved_thread_count: usize,
}

pub(crate) struct OverviewPanelItemsInputs {
    pub(crate) description: OverviewDescriptionItems,
    pub(crate) data: OverviewPanelData,
    pub(crate) error: Option<String>,
    pub(crate) unresolved_threads_only: bool,
}

impl OverviewPanelItemsInputs {
    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.description == other.description
            && self.data.is_same(&other.data)
            && self.error == other.error
            && self.unresolved_threads_only == other.unresolved_threads_only
    }
}

/// Loaded data is replaced with new `Arc`s rather than edited in place, and holding these
/// clones keeps the old allocations alive, so pointer equality means the data is unchanged.
#[derive(Clone)]
pub(crate) struct OverviewPanelData {
    pub(crate) commits: Arc<Vec<PullRequestCommit>>,
    pub(crate) reviews: Arc<Vec<PullRequestReview>>,
    pub(crate) comments: Arc<Vec<PullRequestComment>>,
    pub(crate) threads: Arc<Vec<ReviewThread>>,
}

impl OverviewPanelData {
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.commits, &other.commits)
            && Arc::ptr_eq(&self.reviews, &other.reviews)
            && Arc::ptr_eq(&self.comments, &other.comments)
            && Arc::ptr_eq(&self.threads, &other.threads)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OverviewDescriptionItems {
    Blocks(usize),
    Empty,
    Editor,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum OverviewTimelineMessage {
    Empty,
    Error(String),
}

pub(crate) fn sync_overview_list_items(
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

    let Some((replaced, inserted_count)) = list_splice(previous_keys, &next_keys) else {
        return;
    };
    list_state.splice(replaced, inserted_count);
    if was_at_top {
        list_state.scroll_to(ListOffset::default());
    }
    *previous_keys = next_keys;
}

pub(crate) fn overview_has_unresolved_threads(threads: &[ReviewThread]) -> bool {
    threads
        .iter()
        .any(|thread| thread.state == ReviewThreadState::Unresolved)
}

pub(crate) fn overview_panel_items(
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

#[cfg(test)]
mod tests {
    use gpui::{ListAlignment, ListOffset, ListState, px};
    use harbor_domain::{ReviewThread, ReviewThreadState};

    use super::*;
    use crate::test_fixtures::review_thread;

    #[test]
    fn finds_thread_index_in_virtual_overview_items() {
        let thread = review_thread(ReviewThreadState::Unresolved);
        let items = overview_panel_items(
            OverviewDescriptionItems::Empty,
            &[],
            &[],
            &[],
            &[thread],
            None,
            false,
        );

        assert_eq!(
            items.get(4),
            Some(&OverviewPanelItem::Thread {
                id: "thread-1".into()
            })
        );
    }

    #[test]
    fn preserves_scroll_anchor_when_timeline_item_is_inserted_above() {
        let list_state = ListState::new(3, ListAlignment::Top, px(160.0));
        list_state.scroll_to(ListOffset {
            item_ix: 1,
            offset_in_item: px(18.0),
        });
        let mut previous_keys = vec![
            "comment:1".to_string(),
            "thread:1".to_string(),
            "composer".to_string(),
        ];
        let next_keys = vec![
            "review:1".to_string(),
            "comment:1".to_string(),
            "thread:1".to_string(),
            "composer".to_string(),
        ];

        sync_overview_list_items(&list_state, &mut previous_keys, next_keys.clone());

        assert_eq!(previous_keys, next_keys);
        assert_eq!(list_state.item_count(), 4);
        assert_eq!(list_state.logical_scroll_top().item_ix, 2);
        assert_eq!(list_state.logical_scroll_top().offset_in_item, px(18.0));
    }

    #[test]
    fn unresolved_filter_keeps_only_unresolved_threads_until_none_remain() {
        let mut unresolved = review_thread(ReviewThreadState::Unresolved);
        unresolved.id = "thread-unresolved".to_string();
        let mut resolved = review_thread(ReviewThreadState::Resolved);
        resolved.id = "thread-resolved".to_string();
        let activity_keys = |threads: &[ReviewThread]| {
            overview_panel_items(
                OverviewDescriptionItems::Empty,
                &[],
                &[],
                &[],
                threads,
                None,
                true,
            )
            .iter()
            .map(OverviewPanelItem::key)
            .filter(|key| key.starts_with("thread:"))
            .collect::<Vec<_>>()
        };

        assert_eq!(
            activity_keys(&[unresolved, resolved.clone()]),
            vec!["thread:thread-unresolved"]
        );
        assert_eq!(activity_keys(&[resolved]), vec!["thread:thread-resolved"]);
    }

    #[test]
    fn overview_rows_include_description_and_activity_in_one_list() {
        let keys = overview_panel_items(
            OverviewDescriptionItems::Empty,
            &[],
            &[],
            &[],
            &[],
            None,
            false,
        )
        .iter()
        .map(OverviewPanelItem::key)
        .collect::<Vec<_>>();

        assert_eq!(
            keys,
            vec![
                "description:header",
                "description:empty",
                "activity:header",
                "composer",
                "activity:empty",
                "activity:opened"
            ]
        );
    }

    #[test]
    fn description_markdown_blocks_are_individual_overview_rows() {
        let keys = overview_panel_items(
            OverviewDescriptionItems::Blocks(3),
            &[],
            &[],
            &[],
            &[],
            None,
            false,
        )
        .iter()
        .map(OverviewPanelItem::key)
        .collect::<Vec<_>>();

        assert_eq!(
            keys,
            vec![
                "description:header",
                "description:block:0",
                "description:block:1",
                "description:block:2",
                "activity:header",
                "composer",
                "activity:empty",
                "activity:opened"
            ]
        );
    }
}
