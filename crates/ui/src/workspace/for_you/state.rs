use std::{collections::HashMap, rc::Rc};

use chrono::{DateTime, Utc};
use gpui::{ScrollStrategy, Task, UniformListScrollHandle};
use harbor_domain::{
    PullRequest, PullRequestRef, PullRequestState, RepoId,
    notifications::{NotificationReason, NotificationSubject, NotificationThread},
    preferences::ForYouLayout,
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
    pub(crate) item: ForYouItem,
    pub(crate) waiting_since: Option<DateTime<Utc>>,
}

pub(crate) enum ForYouItem {
    PullRequest {
        pull_request: Rc<PullRequest>,
        /// An unread notification about the pull request, which then has no row of its own.
        notification: Option<NotificationThread>,
    },
    Notification(NotificationThread),
}

impl ForYouRow {
    pub(crate) fn pull_request(&self) -> Option<&Rc<PullRequest>> {
        match &self.item {
            ForYouItem::PullRequest { pull_request, .. } => Some(pull_request),
            ForYouItem::Notification(_) => None,
        }
    }

    pub(crate) fn notification(&self) -> Option<&NotificationThread> {
        match &self.item {
            ForYouItem::PullRequest { notification, .. } => notification.as_ref(),
            ForYouItem::Notification(notification) => Some(notification),
        }
    }
}

struct WaitingPullRequest {
    group: PullRequestInboxGroup,
    pull_request: Rc<PullRequest>,
    waiting_since: Option<DateTime<Utc>>,
}

enum ForYouSelection {
    PullRequest(PullRequestRef),
    Notification(String),
}

impl ForYouSelection {
    fn refers_to(&self, row: &ForYouRow) -> bool {
        match (self, &row.item) {
            (Self::PullRequest(selected), ForYouItem::PullRequest { pull_request, .. }) => {
                selected.refers_to(pull_request)
            }
            (Self::Notification(selected), ForYouItem::Notification(notification)) => {
                *selected == notification.id
            }
            _ => false,
        }
    }
}

/// What waits on the viewer in one repository, as the repository sidebar shows it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RepositorySignals {
    pub(crate) review_requests: usize,
    pub(crate) failing: usize,
    pub(crate) ready: usize,
}

/// The pull requests and notifications that wait on the viewer, across repositories.
#[derive(Default)]
pub(crate) struct ForYouState {
    /// Everything loaded, including what the layout hides.
    pull_requests: Vec<WaitingPullRequest>,
    repository_signals: HashMap<RepoId, RepositorySignals>,
    notifications: Vec<NotificationThread>,
    /// In display order.
    rows: Vec<ForYouRow>,
    selected: Option<ForYouSelection>,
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

    pub(crate) fn install(&mut self, pull_requests: ViewerPullRequests, layout: &ForYouLayout) {
        let ViewerPullRequests {
            review_requested,
            authored,
        } = pull_requests;
        // A review request for one of the viewer's teams can name their own pull request, and
        // GitHub's search can still list one that was just merged.
        let mut waiting = review_requested
            .into_iter()
            .filter(|requested| {
                requested.pull_request.state == PullRequestState::Open
                    && !authored.iter().any(|own| {
                        own.pull_request
                            .is_same_pull_request(&requested.pull_request)
                    })
            })
            .map(|requested| WaitingPullRequest {
                group: PullRequestInboxGroup::NeedsYourReview,
                pull_request: Rc::new(requested.pull_request),
                waiting_since: requested.waiting_since,
            })
            .collect::<Vec<_>>();
        self.repository_signals.clear();
        // The groups show one reason each and leave out drafts, so they miss failing checks.
        for own in &authored {
            let pull_request = &own.pull_request;
            if pull_request.state == PullRequestState::Open
                && pull_request.checks_summary.failed > 0
            {
                self.repository_signals
                    .entry(pull_request.repo.clone())
                    .or_default()
                    .failing += 1;
            }
        }
        waiting.extend(authored.into_iter().filter_map(|own| {
            Some(WaitingPullRequest {
                group: authored_pull_request_needing_viewer(&own.pull_request)?,
                pull_request: Rc::new(own.pull_request),
                waiting_since: own.waiting_since,
            })
        }));
        for waiting in &waiting {
            let signals = self
                .repository_signals
                .entry(waiting.pull_request.repo.clone())
                .or_default();
            match waiting.group {
                PullRequestInboxGroup::NeedsYourReview => signals.review_requests += 1,
                PullRequestInboxGroup::ReadyToMerge => signals.ready += 1,
                _ => {}
            }
        }
        self.pull_requests = waiting;
        self.arrange(layout);
    }

    pub(crate) fn repository_signals(&self, repository: &RepoId) -> RepositorySignals {
        self.repository_signals
            .get(repository)
            .copied()
            .unwrap_or_default()
    }

    /// Takes over the unread notifications that ask something of the viewer, and returns
    /// whether that changed any.
    pub(crate) fn set_notifications(
        &mut self,
        threads: &[NotificationThread],
        layout: &ForYouLayout,
    ) -> bool {
        let relevant = || {
            threads
                .iter()
                .filter(|thread| thread.unread && notification_group(thread).is_some())
        };
        if self.notifications.iter().eq(relevant()) {
            return false;
        }
        self.notifications = relevant().cloned().collect();
        self.arrange(layout);
        true
    }

    pub(crate) fn arrange(&mut self, layout: &ForYouLayout) {
        let mut rows = self
            .pull_requests
            .iter()
            .filter_map(|waiting| {
                let row = ForYouRow {
                    group: waiting.group,
                    item: ForYouItem::PullRequest {
                        pull_request: waiting.pull_request.clone(),
                        notification: None,
                    },
                    waiting_since: waiting.waiting_since,
                };
                Some((layout.visible_position(waiting.group)?, row))
            })
            .collect::<Vec<_>>();
        for thread in &self.notifications {
            let Some(group) = notification_group(thread) else {
                continue;
            };
            let Some(position) = layout.visible_position(group) else {
                continue;
            };
            let listed = rows.iter_mut().find_map(|(_, row)| match &mut row.item {
                ForYouItem::PullRequest {
                    pull_request,
                    notification,
                } if thread.subject == NotificationSubject::PullRequest(pull_request.number)
                    && thread.repo == pull_request.repo =>
                {
                    Some(notification)
                }
                _ => None,
            });
            if let Some(notification) = listed {
                *notification = Some(thread.clone());
            } else {
                rows.push((
                    position,
                    ForYouRow {
                        group,
                        item: ForYouItem::Notification(thread.clone()),
                        waiting_since: Some(thread.updated_at),
                    },
                ));
            }
        }
        rows.sort_by_key(|(position, row)| {
            (*position, row.waiting_since.is_none(), row.waiting_since)
        });
        self.rows = rows.into_iter().map(|(_, row)| row).collect();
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
        self.selected = self.rows.get(index).map(|row| match &row.item {
            ForYouItem::PullRequest { pull_request, .. } => {
                ForYouSelection::PullRequest(pull_request.reference())
            }
            ForYouItem::Notification(notification) => {
                ForYouSelection::Notification(notification.id.clone())
            }
        });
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

    /// Like `index_after_step`, but passes over notifications, which may open in the browser.
    pub(crate) fn pull_request_index_after_step(&self, delta: isize) -> Option<usize> {
        let count = self.rows.len();
        let first = self.index_after_step(delta)?;
        std::iter::successors(Some(first), |index| {
            Some(next_switcher_index(*index, count, delta))
        })
        .take(count)
        .find(|index| {
            self.rows
                .get(*index)
                .is_some_and(|row| row.pull_request().is_some())
        })
    }

    pub(crate) fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|row| selected.refers_to(row))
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

/// The section for a notification that asks something of the viewer; the rest stay behind the
/// title bar bell.
fn notification_group(thread: &NotificationThread) -> Option<PullRequestInboxGroup> {
    match thread.reason {
        NotificationReason::Mention => Some(PullRequestInboxGroup::Mentions),
        NotificationReason::Assigned => Some(PullRequestInboxGroup::Assigned),
        NotificationReason::TeamMention => Some(PullRequestInboxGroup::TeamMentions),
        NotificationReason::ReviewRequested
        | NotificationReason::Comment
        | NotificationReason::Author
        | NotificationReason::CiActivity
        | NotificationReason::StateChange
        | NotificationReason::Subscribed
        | NotificationReason::Other => None,
    }
}
