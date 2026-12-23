//! The pull requests the viewer is in the middle of: what puts one on the list, what takes it
//! off, and what is kept so that returning to one resumes where they left it.

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    PullRequest, PullRequestRef, PullRequestState, checks::ChecksOutcome,
    reviews::ReviewLineSelection,
};

const IDLE_LIMIT: TimeDelta = TimeDelta::days(7);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum PanelTab {
    #[default]
    Overview,
    Diff,
    Commits,
    Checks,
    Actions,
    Logs,
}

impl PanelTab {
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::Diff,
        Self::Commits,
        Self::Checks,
        Self::Actions,
        Self::Logs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Diff => "Diff",
            Self::Commits => "Commits",
            Self::Checks => "Checks",
            Self::Actions => "Actions",
            Self::Logs => "Logs",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Overview => Self::Diff,
            Self::Diff => Self::Commits,
            Self::Commits => Self::Checks,
            Self::Checks => Self::Actions,
            Self::Actions => Self::Logs,
            Self::Logs => Self::Overview,
        }
    }
}

/// Where the viewer was reading in a pull request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadingPlace {
    pub tab: PanelTab,
    /// The first row on screen in a tab other than the diff.
    pub list: Option<ListPlace>,
    pub diff: Option<DiffPlace>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListPlace {
    pub item_index: usize,
    pub offset: f32,
}

/// The first diff row on screen. It names the row rather than counting rows, since comments and
/// collapsed files move the count.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiffPlace {
    pub path: String,
    /// `None` when the file's header is the first row.
    pub line: Option<DiffLinePlace>,
    pub offset: f32,
    /// Lines are only found again on the head they were read on.
    pub head_sha: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiffLinePlace {
    pub hunk_index: usize,
    pub line_index: usize,
    pub number: Option<u32>,
}

impl ReadingPlace {
    /// Such as "Diff, report.rs:52".
    pub fn label(&self) -> String {
        let tab = self.tab.label();
        let Some(diff) = self.diff.as_ref().filter(|_| self.tab == PanelTab::Diff) else {
            return tab.to_string();
        };
        let file_name = diff.path.rsplit('/').next().unwrap_or(&diff.path);
        match diff.line.and_then(|line| line.number) {
            Some(number) => format!("{tab}, {file_name}:{number}"),
            None => format!("{tab}, {file_name}"),
        }
    }
}

/// Text typed on one pull request and not sent.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRequestDrafts {
    pub comment: String,
    pub review_summary: String,
    pub line_comment: Option<LineCommentDraft>,
    pub thread_reply: Option<ThreadReplyDraft>,
    pub comment_edit: Option<CommentEditDraft>,
    pub description: Option<DescriptionDraft>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LineCommentDraft {
    pub selection: ReviewLineSelection,
    /// The lines belong to this head's diff.
    pub head_sha: String,
    pub body: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ThreadReplyDraft {
    pub thread_id: String,
    pub body: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommentEditDraft {
    pub comment_id: String,
    pub body: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DescriptionDraft {
    /// The GitHub description the edit started from.
    pub base: Option<String>,
    pub body: String,
}

impl PullRequestDrafts {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PullRequestResume {
    pub place: ReadingPlace,
    #[serde(default)]
    pub drafts: PullRequestDrafts,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ViewedFiles {
    pub viewed: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InProgressPullRequest {
    pub pull_request: PullRequest,
    pub pinned: bool,
    pub viewed_files: ViewedFiles,
    last_touched_at: DateTime<Utc>,
    seen_head_sha: String,
    /// The review went out, or was never started, so only an unsent draft or a pin keeps this on
    /// the list.
    settled: bool,
}

/// An entry as it is stored, together with what resuming it needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPullRequest {
    pub entry: InProgressPullRequest,
    pub resume: PullRequestResume,
}

/// Why a pull request on the list deserves attention, most pressing first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InProgressLabel {
    ChecksFailed,
    NewCommits,
    UnsentDraft,
    FilesViewed(ViewedFiles),
}

/// The list, most recently opened first.
#[derive(Clone, Debug, Default)]
pub struct InProgressList {
    entries: Vec<InProgressPullRequest>,
    /// The pull request opened last and the one before it. They are listed even without an
    /// entry, so switching can always flip back.
    current: Option<PullRequest>,
    previous: Option<PullRequest>,
}

#[derive(Clone, Copy, Debug)]
pub struct InProgressRow<'a> {
    pub pull_request: &'a PullRequest,
    /// `None` for a pull request that is listed only because it was open last.
    pub entry: Option<&'a InProgressPullRequest>,
}

impl InProgressRow<'_> {
    pub fn is_pinned(&self) -> bool {
        self.entry.is_some_and(|entry| entry.pinned)
    }

    pub fn label(&self, has_draft: bool) -> Option<InProgressLabel> {
        if self.pull_request.checks_summary.outcome() == Some(ChecksOutcome::Failed) {
            return Some(InProgressLabel::ChecksFailed);
        }
        if self
            .entry
            .is_some_and(|entry| entry.seen_head_sha != entry.pull_request.head_sha)
        {
            return Some(InProgressLabel::NewCommits);
        }
        if has_draft {
            return Some(InProgressLabel::UnsentDraft);
        }
        self.entry
            .map(|entry| entry.viewed_files)
            .filter(|files| files.viewed > 0)
            .map(InProgressLabel::FilesViewed)
    }
}

impl InProgressList {
    pub fn entries(&self) -> &[InProgressPullRequest] {
        &self.entries
    }

    pub fn get(&self, pull_request: &PullRequestRef) -> Option<&InProgressPullRequest> {
        self.entries
            .iter()
            .find(|entry| pull_request.refers_to(&entry.pull_request))
    }

    pub fn current(&self) -> Option<&PullRequest> {
        self.current.as_ref()
    }

    /// The current pull request, the one before it, then the rest.
    pub fn rows(&self) -> Vec<InProgressRow<'_>> {
        let mut rows: Vec<InProgressRow<'_>> = Vec::with_capacity(self.entries.len() + 2);
        let recent = self.current.iter().chain(&self.previous);
        for pull_request in recent.chain(self.entries.iter().map(|entry| &entry.pull_request)) {
            let reference = pull_request.reference();
            if rows.iter().any(|row| reference.refers_to(row.pull_request)) {
                continue;
            }
            rows.push(InProgressRow {
                pull_request,
                entry: self.get(&reference),
            });
        }
        rows
    }

    /// Adds stored entries behind the ones already here, which are newer.
    pub fn restore(&mut self, stored: Vec<InProgressPullRequest>) {
        for entry in stored {
            if self.get(&entry.pull_request.reference()).is_none() {
                self.entries.push(entry);
            }
        }
    }

    /// The viewer opened `pull_request`. That alone does not put it on the list. Returns whether
    /// anything changed.
    pub fn open(&mut self, pull_request: &PullRequest, now: DateTime<Utc>) -> bool {
        let reference = pull_request.reference();
        if !self
            .current
            .as_ref()
            .is_some_and(|current| reference.refers_to(current))
        {
            self.previous = self.current.replace(pull_request.clone());
            self.touch(&reference, now);
            self.see(pull_request);
            return true;
        }
        self.see(pull_request)
    }

    /// The viewer started or went on working on `pull_request`.
    pub fn work_on(&mut self, pull_request: &PullRequest, now: DateTime<Utc>) {
        let entry = self.touch_or_add(pull_request, now);
        entry.settled = false;
    }

    /// Returns whether it is pinned now.
    pub fn toggle_pin(&mut self, pull_request: &PullRequest, now: DateTime<Utc>) -> bool {
        let reference = pull_request.reference();
        // Pinning works on the highlighted row, which must not jump to the top.
        if let Some(entry) = self.get_mut(&reference) {
            entry.pinned = !entry.pinned;
            entry.last_touched_at = now;
            return entry.pinned;
        }
        let entry = self.touch_or_add(pull_request, now);
        entry.pinned = true;
        entry.settled = true;
        true
    }

    pub fn submit_review(&mut self, pull_request: &PullRequestRef) {
        if let Some(entry) = self.get_mut(pull_request) {
            entry.settled = true;
        }
    }

    pub fn remove(&mut self, pull_request: &PullRequestRef) {
        self.entries
            .retain(|entry| !pull_request.refers_to(&entry.pull_request));
        self.previous
            .take_if(|previous| pull_request.refers_to(previous));
    }

    /// Takes a newer copy of a listed pull request. Returns whether anything changed.
    pub fn update(&mut self, pull_request: &PullRequest) -> bool {
        let reference = pull_request.reference();
        let entries = self.entries.iter_mut().map(|entry| &mut entry.pull_request);
        let mut changed = false;
        for listed in entries.chain(&mut self.current).chain(&mut self.previous) {
            if reference.refers_to(listed) && listed != pull_request {
                *listed = pull_request.clone();
                changed = true;
            }
        }
        changed
    }

    /// The viewer has `pull_request` on screen, so its commits are no longer new. Returns
    /// whether anything changed.
    pub fn see(&mut self, pull_request: &PullRequest) -> bool {
        let mut changed = self.update(pull_request);
        if let Some(entry) = self.get_mut(&pull_request.reference())
            && entry.seen_head_sha != pull_request.head_sha
        {
            entry.seen_head_sha = pull_request.head_sha.clone();
            changed = true;
        }
        changed
    }

    /// Returns whether anything changed.
    pub fn set_viewed_files(&mut self, pull_request: &PullRequestRef, files: ViewedFiles) -> bool {
        match self.get_mut(pull_request) {
            Some(entry) if entry.viewed_files != files => {
                entry.viewed_files = files;
                true
            }
            _ => false,
        }
    }

    /// Drops the entries that are done or forgotten. An unsent draft keeps its pull request
    /// whatever happened to it, so its text is never lost. Returns whether anything changed.
    pub fn tidy(
        &mut self,
        now: DateTime<Utc>,
        has_draft: impl Fn(&PullRequestRef) -> bool,
    ) -> bool {
        let count = self.entries.len();
        self.entries.retain(|entry| {
            if has_draft(&entry.pull_request.reference()) {
                return true;
            }
            if entry.pull_request.state != PullRequestState::Open {
                return false;
            }
            entry.pinned || !entry.settled && now - entry.last_touched_at < IDLE_LIMIT
        });
        self.entries.len() != count
    }

    fn get_mut(&mut self, pull_request: &PullRequestRef) -> Option<&mut InProgressPullRequest> {
        self.entries
            .iter_mut()
            .find(|entry| pull_request.refers_to(&entry.pull_request))
    }

    fn touch(&mut self, pull_request: &PullRequestRef, now: DateTime<Utc>) -> bool {
        let Some(index) = self
            .entries
            .iter()
            .position(|entry| pull_request.refers_to(&entry.pull_request))
        else {
            return false;
        };
        self.entries[..=index].rotate_right(1);
        self.entries[0].last_touched_at = now;
        true
    }

    fn touch_or_add(
        &mut self,
        pull_request: &PullRequest,
        now: DateTime<Utc>,
    ) -> &mut InProgressPullRequest {
        if !self.touch(&pull_request.reference(), now) {
            self.entries.insert(
                0,
                InProgressPullRequest {
                    pull_request: pull_request.clone(),
                    pinned: false,
                    viewed_files: ViewedFiles::default(),
                    last_touched_at: now,
                    seen_head_sha: pull_request.head_sha.clone(),
                    settled: false,
                },
            );
        }
        &mut self.entries[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{pull_request_numbered, test_time};

    fn numbers(list: &InProgressList) -> Vec<u64> {
        list.rows()
            .iter()
            .map(|row| row.pull_request.number)
            .collect()
    }

    fn entry_numbers(list: &InProgressList) -> Vec<u64> {
        list.entries()
            .iter()
            .map(|entry| entry.pull_request.number)
            .collect()
    }

    fn no_draft(_: &PullRequestRef) -> bool {
        false
    }

    #[test]
    fn a_pull_request_that_was_only_opened_is_listed_until_the_next_one() {
        let mut list = InProgressList::default();
        for number in [1, 2, 3] {
            list.open(&pull_request_numbered(number), test_time());
        }

        assert_eq!(numbers(&list), [3, 2]);
        assert!(list.entries().is_empty());
    }

    #[test]
    fn opening_a_listed_pull_request_moves_it_to_the_front() {
        let mut list = InProgressList::default();
        for number in [1, 2, 3] {
            list.open(&pull_request_numbered(number), test_time());
            list.work_on(&pull_request_numbered(number), test_time());
        }

        list.open(&pull_request_numbered(1), test_time());

        assert_eq!(numbers(&list), [1, 3, 2]);
        assert_eq!(entry_numbers(&list), [1, 3, 2]);
    }

    #[test]
    fn submitting_a_review_finishes_a_pull_request_until_it_is_worked_on_again() {
        let mut list = InProgressList::default();
        let pull_request = pull_request_numbered(1);
        list.work_on(&pull_request, test_time());
        list.submit_review(&pull_request.reference());

        assert!(!list.tidy(test_time(), |_| true));
        assert!(list.tidy(test_time(), no_draft));
        assert!(list.entries().is_empty());

        list.work_on(&pull_request, test_time());
        assert!(!list.tidy(test_time(), no_draft));
    }

    #[test]
    fn a_draft_keeps_a_merged_pull_request_and_a_pin_does_not() {
        let mut list = InProgressList::default();
        for number in [1, 2] {
            list.toggle_pin(&pull_request_numbered(number), test_time());
            let mut merged = pull_request_numbered(number);
            merged.state = PullRequestState::Merged;
            list.update(&merged);
        }

        list.tidy(test_time(), |pull_request| pull_request.number == 1);

        assert_eq!(entry_numbers(&list), [1]);
    }

    #[test]
    fn a_pin_keeps_an_idle_or_reviewed_pull_request() {
        let mut list = InProgressList::default();
        for number in [1, 2, 3] {
            list.work_on(&pull_request_numbered(number), test_time());
        }
        assert!(list.toggle_pin(&pull_request_numbered(1), test_time()));
        assert!(list.toggle_pin(&pull_request_numbered(2), test_time()));
        list.submit_review(&pull_request_numbered(1).reference());

        list.tidy(test_time() + TimeDelta::days(8), no_draft);

        assert_eq!(entry_numbers(&list), [2, 1]);
    }

    #[test]
    fn unpinning_drops_a_pull_request_that_was_only_pinned() {
        let mut list = InProgressList::default();
        let pull_request = pull_request_numbered(1);
        assert!(list.toggle_pin(&pull_request, test_time()));
        assert!(!list.toggle_pin(&pull_request, test_time()));

        list.tidy(test_time(), no_draft);

        assert!(list.entries().is_empty());
    }

    #[test]
    fn labels_show_the_most_pressing_reason() {
        let mut list = InProgressList::default();
        let mut pull_request = pull_request_numbered(1);
        let reference = pull_request.reference();
        list.work_on(&pull_request, test_time());
        let label = |list: &InProgressList, has_draft| list.rows()[0].label(has_draft);
        assert_eq!(label(&list, false), None);

        let files = ViewedFiles {
            viewed: 2,
            total: 5,
        };
        assert!(list.set_viewed_files(&reference, files));
        assert_eq!(
            label(&list, false),
            Some(InProgressLabel::FilesViewed(files))
        );
        assert_eq!(label(&list, true), Some(InProgressLabel::UnsentDraft));

        pull_request.head_sha = "pushed".to_string();
        assert!(list.update(&pull_request));
        assert_eq!(label(&list, true), Some(InProgressLabel::NewCommits));

        pull_request.checks_summary.failed = 1;
        list.update(&pull_request);
        assert_eq!(label(&list, true), Some(InProgressLabel::ChecksFailed));

        pull_request.checks_summary.failed = 0;
        assert!(list.see(&pull_request));
        assert_eq!(label(&list, true), Some(InProgressLabel::UnsentDraft));
    }

    #[test]
    fn removing_the_previous_pull_request_takes_its_temporary_row_too() {
        let mut list = InProgressList::default();
        list.open(&pull_request_numbered(1), test_time());
        list.open(&pull_request_numbered(2), test_time());

        list.remove(&pull_request_numbered(1).reference());

        assert_eq!(numbers(&list), [2]);
    }

    #[test]
    fn places_name_the_file_and_line_in_the_diff_only() {
        let mut place = ReadingPlace {
            tab: PanelTab::Diff,
            list: None,
            diff: Some(DiffPlace {
                path: "crates/logs/src/report.rs".to_string(),
                line: Some(DiffLinePlace {
                    hunk_index: 0,
                    line_index: 3,
                    number: Some(52),
                }),
                offset: 0.0,
                head_sha: "abc123".to_string(),
            }),
        };
        assert_eq!(place.label(), "Diff, report.rs:52");

        place.tab = PanelTab::Checks;
        assert_eq!(place.label(), "Checks");
    }
}
