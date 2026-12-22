use chrono::{DateTime, Utc};
use gpui::{ScrollStrategy, Task, UniformListScrollHandle};
use harbor_domain::{
    PullRequest, PullRequestRef, PullRequestState,
    pull_request_signals::{PullRequestInboxGroup, authored_pull_request_needing_viewer},
    repository_switcher::next_switcher_index,
};
use harbor_github::ViewerPullRequests;

use crate::{
    load_status::LoadStatus,
    workspace::{PullRequestInboxListRow, inbox::group_list_rows},
};

pub(crate) struct ForYouRow {
    pub(crate) group: PullRequestInboxGroup,
    pub(crate) pull_request: PullRequest,
    pub(crate) waiting_since: Option<DateTime<Utc>>,
}

/// The pull requests that wait on the viewer, across repositories.
#[derive(Default)]
pub(crate) struct ForYouState {
    /// In display order.
    rows: Vec<ForYouRow>,
    selected: Option<PullRequestRef>,
    /// Where the selection was last listed, so that moving on continues from there once a
    /// refresh drops a pull request the viewer dealt with.
    selected_position: Option<usize>,
    pub(crate) load: LoadStatus,
    pub(crate) load_task: Option<Task<()>>,
    pub(crate) list_scroll: UniformListScrollHandle,
}

impl ForYouState {
    pub(crate) fn rows(&self) -> &[ForYouRow] {
        &self.rows
    }

    pub(crate) fn install(&mut self, pull_requests: ViewerPullRequests) {
        let ViewerPullRequests {
            review_requested,
            authored,
        } = pull_requests;
        // A review request for one of the viewer's teams can name their own pull request, and
        // GitHub's search can still list one that was just merged.
        let mut rows = review_requested
            .into_iter()
            .filter(|requested| {
                requested.pull_request.state == PullRequestState::Open
                    && !authored.iter().any(|own| {
                        own.pull_request
                            .is_same_pull_request(&requested.pull_request)
                    })
            })
            .map(|requested| ForYouRow {
                group: PullRequestInboxGroup::NeedsYourReview,
                pull_request: requested.pull_request,
                waiting_since: requested.waiting_since,
            })
            .collect::<Vec<_>>();
        rows.extend(authored.into_iter().filter_map(|own| {
            Some(ForYouRow {
                group: authored_pull_request_needing_viewer(&own.pull_request)?,
                pull_request: own.pull_request,
                waiting_since: own.waiting_since,
            })
        }));
        rows.sort_by_key(|row| (row.group, row.waiting_since.is_none(), row.waiting_since));
        self.rows = rows;
        self.selected_position = self.selected_index().or(self.selected_position);
    }

    pub(crate) fn list_rows(&self) -> Vec<PullRequestInboxListRow> {
        let grouped = self
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.group, index))
            .collect::<Vec<_>>();
        group_list_rows(&grouped)
    }

    pub(crate) fn select(&mut self, index: usize) {
        self.selected = self.rows.get(index).map(|row| row.pull_request.reference());
        self.selected_position = Some(index);
    }

    /// The row `delta` steps away from the selected one, or from the gap it left.
    pub(crate) fn index_after_step(&self, delta: isize) -> Option<usize> {
        let count = self.rows.len();
        if count == 0 {
            return None;
        }
        Some(match (self.selected_index(), self.selected_position) {
            (Some(index), _) => next_switcher_index(index, count, delta),
            // The row that followed has moved up into the gap.
            (None, Some(position)) if delta > 0 => position % count,
            (None, Some(position)) => position.checked_sub(1).unwrap_or(count - 1).min(count - 1),
            (None, None) if delta > 0 => 0,
            (None, None) => count - 1,
        })
    }

    pub(crate) fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows
            .iter()
            .position(|row| selected.refers_to(&row.pull_request))
    }

    pub(crate) fn selected_row(&self) -> Option<&ForYouRow> {
        self.rows.get(self.selected_index()?)
    }

    pub(crate) fn scroll_selected_into_view(&self, strategy: ScrollStrategy) {
        let Some(selected) = self.selected_index() else {
            return;
        };
        if let Some(position) = self
            .list_rows()
            .iter()
            .position(|row| *row == PullRequestInboxListRow::PullRequest(selected))
        {
            self.list_scroll.scroll_to_item(position, strategy);
        }
    }
}
