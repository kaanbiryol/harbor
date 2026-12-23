//! The pull requests the viewer opened and may come back to: what puts one on the list, what
//! takes it off, and what is kept so that returning to one resumes where they left it.

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::{PullRequest, PullRequestRef, PullRequestState, reviews::ReviewLineSelection};

const IDLE_LIMIT: TimeDelta = TimeDelta::days(7);
/// How many pull requests stay listed for no other reason than having been opened.
const RECENT_LIMIT: usize = 20;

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
}

/// An entry as it is stored, together with what resuming it needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPullRequest {
    pub entry: InProgressPullRequest,
    pub resume: PullRequestResume,
}

/// The list, most recently opened first.
#[derive(Clone, Debug, Default)]
pub struct InProgressList {
    entries: Vec<InProgressPullRequest>,
    /// The pull request on screen. Removing it from the list lasts until it is opened again.
    open: Option<PullRequestRef>,
}

impl InProgressPullRequest {
    /// Whether every word of `query` is in the title, repository, number or author.
    pub fn matches(&self, query: &str) -> bool {
        let pull_request = &self.pull_request;
        let text = format!(
            "{} {} #{} {}",
            pull_request.title,
            pull_request.repo.full_name(),
            pull_request.number,
            pull_request.author,
        )
        .to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| text.contains(word))
    }

    /// Whether commits were pushed since the viewer last had it on screen.
    pub fn has_new_commits(&self) -> bool {
        self.seen_head_sha != self.pull_request.head_sha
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

    /// Adds stored entries behind the ones already here, which are newer.
    pub fn restore(&mut self, stored: Vec<InProgressPullRequest>) {
        for entry in stored {
            if self.get(&entry.pull_request.reference()).is_none() {
                self.entries.push(entry);
            }
        }
    }

    /// The viewer has `pull_request` on screen. Returns whether anything changed.
    pub fn open(&mut self, pull_request: &PullRequest, now: DateTime<Utc>) -> bool {
        let reference = pull_request.reference();
        if self.open.as_ref() == Some(&reference) {
            return self.see(pull_request);
        }
        if pull_request.state == PullRequestState::Open || self.get(&reference).is_some() {
            self.work_on(pull_request, now);
            self.see(pull_request);
        }
        self.open = Some(reference);
        true
    }

    /// The pull request on screen was left, so showing it again counts as opening it.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// Moves `pull_request` to the front, and adds it when it is not listed.
    pub fn work_on(&mut self, pull_request: &PullRequest, now: DateTime<Utc>) {
        let reference = pull_request.reference();
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| reference.refers_to(&entry.pull_request))
        {
            self.entries[..=index].rotate_right(1);
            self.entries[0].last_touched_at = now;
            return;
        }
        self.entries.insert(
            0,
            InProgressPullRequest {
                pull_request: pull_request.clone(),
                pinned: false,
                viewed_files: ViewedFiles::default(),
                last_touched_at: now,
                seen_head_sha: pull_request.head_sha.clone(),
            },
        );
    }

    pub fn toggle_pin(&mut self, pull_request: &PullRequestRef, now: DateTime<Utc>) {
        if let Some(entry) = self.get_mut(pull_request) {
            entry.pinned = !entry.pinned;
            entry.last_touched_at = now;
        }
    }

    pub fn remove(&mut self, pull_request: &PullRequestRef) {
        self.entries
            .retain(|entry| !pull_request.refers_to(&entry.pull_request));
    }

    /// Takes a newer copy of a listed pull request. Returns whether anything changed.
    pub fn update(&mut self, pull_request: &PullRequest) -> bool {
        match self.get_mut(&pull_request.reference()) {
            Some(entry) if entry.pull_request != *pull_request => {
                entry.pull_request = pull_request.clone();
                true
            }
            _ => false,
        }
    }

    /// Takes a newer copy whose commits are on screen, so no longer new.
    fn see(&mut self, pull_request: &PullRequest) -> bool {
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
        let mut recent = 0;
        self.entries.retain(|entry| {
            if has_draft(&entry.pull_request.reference()) {
                return true;
            }
            if entry.pull_request.state != PullRequestState::Open {
                return false;
            }
            if entry.pinned {
                return true;
            }
            recent += 1;
            recent <= RECENT_LIMIT && now - entry.last_touched_at < IDLE_LIMIT
        });
        self.entries.len() != count
    }

    fn get_mut(&mut self, pull_request: &PullRequestRef) -> Option<&mut InProgressPullRequest> {
        self.entries
            .iter_mut()
            .find(|entry| pull_request.refers_to(&entry.pull_request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{pull_request_numbered, test_time};

    fn numbers(list: &InProgressList) -> Vec<u64> {
        list.entries()
            .iter()
            .map(|entry| entry.pull_request.number)
            .collect()
    }

    fn no_draft(_: &PullRequestRef) -> bool {
        false
    }

    #[test]
    fn a_row_matches_every_word_in_any_order() {
        let mut list = InProgressList::default();
        let pull_request = PullRequest {
            title: "Format Slack alerts".to_string(),
            ..pull_request_numbered(140)
        };
        list.open(&pull_request, test_time());
        let entry = &list.entries()[0];
        let repository = &pull_request.repo.name;

        for query in ["", " ", "slack", "alerts format", "#14", "140"] {
            assert!(entry.matches(query), "{query}");
        }
        assert!(entry.matches(&format!("{repository} slack")));
        assert!(!entry.matches("slack retry"));
    }

    #[test]
    fn opening_a_pull_request_lists_it_in_front() {
        let mut list = InProgressList::default();
        for number in [1, 2, 3, 1] {
            list.open(&pull_request_numbered(number), test_time());
        }
        let merged = PullRequest {
            state: PullRequestState::Merged,
            ..pull_request_numbered(4)
        };
        list.open(&merged, test_time());

        assert_eq!(numbers(&list), [1, 3, 2]);
    }

    #[test]
    fn a_removed_pull_request_returns_when_it_is_opened_again() {
        let mut list = InProgressList::default();
        let pull_request = pull_request_numbered(1);
        list.open(&pull_request, test_time());
        list.remove(&pull_request.reference());

        assert!(!list.open(&pull_request, test_time()));
        assert!(list.entries().is_empty());

        list.close();
        assert!(list.open(&pull_request, test_time()));
        assert_eq!(numbers(&list), [1]);
    }

    #[test]
    fn a_draft_keeps_a_merged_pull_request_and_a_pin_does_not() {
        let mut list = InProgressList::default();
        for number in [1, 2] {
            let mut pull_request = pull_request_numbered(number);
            list.open(&pull_request, test_time());
            list.toggle_pin(&pull_request.reference(), test_time());
            pull_request.state = PullRequestState::Merged;
            list.update(&pull_request);
        }

        assert!(list.tidy(test_time(), |pull_request| pull_request.number == 1));

        assert_eq!(numbers(&list), [1]);
    }

    #[test]
    fn a_pin_keeps_an_idle_pull_request() {
        let mut list = InProgressList::default();
        for number in [1, 2] {
            list.open(&pull_request_numbered(number), test_time());
        }
        list.toggle_pin(&pull_request_numbered(1).reference(), test_time());

        assert!(!list.tidy(test_time() + TimeDelta::days(6), no_draft));
        assert!(list.tidy(test_time() + TimeDelta::days(8), no_draft));

        assert_eq!(numbers(&list), [1]);
    }

    #[test]
    fn only_the_most_recent_pull_requests_stay_besides_pins_and_drafts() {
        let mut list = InProgressList::default();
        let count = RECENT_LIMIT as u64 + 4;
        for number in 1..=count {
            list.open(&pull_request_numbered(number), test_time());
        }
        list.toggle_pin(&pull_request_numbered(1).reference(), test_time());

        list.tidy(test_time(), |pull_request| pull_request.number == 2);

        let expected = (5..=count).rev().chain([2, 1]).collect::<Vec<_>>();
        assert_eq!(numbers(&list), expected);
    }

    #[test]
    fn commits_are_new_until_the_pull_request_is_on_screen() {
        let mut list = InProgressList::default();
        let mut pull_request = pull_request_numbered(1);
        list.open(&pull_request, test_time());
        assert!(!list.entries()[0].has_new_commits());

        pull_request.head_sha = "pushed".to_string();
        assert!(list.update(&pull_request));
        assert!(list.entries()[0].has_new_commits());

        assert!(list.open(&pull_request, test_time()));
        assert!(!list.entries()[0].has_new_commits());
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
