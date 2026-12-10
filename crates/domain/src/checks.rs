use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChecksSummary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub pending: usize,
    pub skipped: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChecksOutcome {
    Failed,
    Pending,
    Passed,
}

impl ChecksSummary {
    /// Any failure outweighs pending checks, which outweigh passes. Skipped checks count as
    /// passed, and `None` means there are no checks at all.
    pub fn outcome(self) -> Option<ChecksOutcome> {
        if self.failed > 0 {
            Some(ChecksOutcome::Failed)
        } else if self.pending > 0 {
            Some(ChecksOutcome::Pending)
        } else if self.total > 0 {
            Some(ChecksOutcome::Passed)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum CheckStatus {
    Queued,
    InProgress,
    Completed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum CheckConclusion {
    Success,
    Failure,
    Neutral,
    Cancelled,
    Skipped,
    TimedOut,
    ActionRequired,
}

pub fn check_outcome_label(
    status: CheckStatus,
    conclusion: Option<CheckConclusion>,
) -> &'static str {
    match (status, conclusion) {
        (CheckStatus::Completed, Some(CheckConclusion::Success)) => "passed",
        (CheckStatus::Completed, Some(CheckConclusion::Skipped)) => "skipped",
        (CheckStatus::Completed, Some(CheckConclusion::Neutral)) => "neutral",
        (CheckStatus::Completed, Some(CheckConclusion::Cancelled)) => "cancelled",
        (CheckStatus::Completed, Some(CheckConclusion::TimedOut)) => "timed out",
        (CheckStatus::Completed, Some(CheckConclusion::ActionRequired)) => "action required",
        (CheckStatus::Completed, Some(CheckConclusion::Failure) | None) => "failed",
        (CheckStatus::InProgress, _) => "running",
        (CheckStatus::Queued, _) => "queued",
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CheckRun {
    pub id: Option<u64>,
    pub name: String,
    pub status: CheckStatus,
    pub conclusion: Option<CheckConclusion>,
    pub details_url: Option<String>,
    pub html_url: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
}

pub fn checks_summary_from_runs(check_runs: &[CheckRun]) -> ChecksSummary {
    summarize_check_runs(check_runs)
}

fn summarize_check_runs<'a>(check_runs: impl IntoIterator<Item = &'a CheckRun>) -> ChecksSummary {
    let mut summary = ChecksSummary::default();

    for check_run in check_runs {
        summary.total += 1;
        match check_run_filter(check_run) {
            CheckRunFilter::Passed => summary.passed += 1,
            CheckRunFilter::Skipped => summary.skipped += 1,
            CheckRunFilter::Failed => summary.failed += 1,
            CheckRunFilter::Pending => summary.pending += 1,
            // `check_run_filter` never sorts a run into `All`.
            CheckRunFilter::All => {}
        }
    }

    summary
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CheckRunFilter {
    #[default]
    All,
    Passed,
    Failed,
    Pending,
    Skipped,
}

impl CheckRunFilter {
    pub fn id(self) -> usize {
        match self {
            Self::All => 0,
            Self::Passed => 1,
            Self::Failed => 2,
            Self::Pending => 3,
            Self::Skipped => 4,
        }
    }

    pub fn status_label(self) -> &'static str {
        match self {
            Self::All => "total",
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Pending => "pending",
            Self::Skipped => "skipped",
        }
    }

    pub fn status_message(self) -> &'static str {
        match self {
            Self::All => "Showing all checks",
            Self::Passed => "Showing passed checks",
            Self::Failed => "Showing failed checks",
            Self::Pending => "Showing pending checks",
            Self::Skipped => "Showing skipped checks",
        }
    }

    pub fn empty_message(self) -> &'static str {
        match self {
            Self::All => "No check runs found for this PR head",
            Self::Passed => "No passed check runs",
            Self::Failed => "No failed check runs",
            Self::Pending => "No pending check runs",
            Self::Skipped => "No skipped check runs",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CheckRunGroup {
    pub name: String,
    pub check_indices: Vec<usize>,
    pub summary: ChecksSummary,
    pub expanded: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CheckPanelRow {
    Group(CheckRunGroup),
    Check { check_index: usize },
}

pub fn check_panel_rows(
    check_runs: &[CheckRun],
    expanded_groups: &HashSet<String>,
    active_filter: CheckRunFilter,
) -> Vec<CheckPanelRow> {
    let mut rows = Vec::new();

    for group in check_run_groups(check_runs, expanded_groups, active_filter) {
        rows.push(CheckPanelRow::Group(group.clone()));
        if group.expanded {
            rows.extend(
                group
                    .check_indices
                    .into_iter()
                    .map(|check_index| CheckPanelRow::Check { check_index }),
            );
        }
    }

    rows
}

fn check_run_groups(
    check_runs: &[CheckRun],
    expanded_groups: &HashSet<String>,
    active_filter: CheckRunFilter,
) -> Vec<CheckRunGroup> {
    let mut indices_by_group = BTreeMap::<String, Vec<usize>>::new();

    for (index, check_run) in check_runs.iter().enumerate() {
        if !check_run_matches_filter(check_run, active_filter) {
            continue;
        }

        indices_by_group
            .entry(check_group_name(&check_run.name).to_string())
            .or_default()
            .push(index);
    }

    indices_by_group
        .into_iter()
        .map(|(name, check_indices)| {
            let summary = checks_summary_for_indices(check_runs, &check_indices);
            let expanded = expanded_groups.contains(&name);

            CheckRunGroup {
                name,
                check_indices,
                summary,
                expanded,
            }
        })
        .collect()
}

fn check_run_matches_filter(check_run: &CheckRun, active_filter: CheckRunFilter) -> bool {
    active_filter == CheckRunFilter::All || check_run_filter(check_run) == active_filter
}

/// The one bucket a check run belongs to, for both the summary counts and the filter.
fn check_run_filter(check_run: &CheckRun) -> CheckRunFilter {
    match (check_run.status, check_run.conclusion) {
        (CheckStatus::Completed, Some(CheckConclusion::Success)) => CheckRunFilter::Passed,
        (CheckStatus::Completed, Some(CheckConclusion::Skipped | CheckConclusion::Neutral)) => {
            CheckRunFilter::Skipped
        }
        (
            CheckStatus::Completed,
            Some(
                CheckConclusion::Cancelled
                | CheckConclusion::Failure
                | CheckConclusion::TimedOut
                | CheckConclusion::ActionRequired,
            )
            | None,
        ) => CheckRunFilter::Failed,
        (CheckStatus::InProgress | CheckStatus::Queued, _) => CheckRunFilter::Pending,
    }
}

fn checks_summary_for_indices(check_runs: &[CheckRun], check_indices: &[usize]) -> ChecksSummary {
    summarize_check_runs(
        check_indices
            .iter()
            .filter_map(|index| check_runs.get(*index)),
    )
}

fn check_group_name(check_name: &str) -> &str {
    check_name
        .split_once(" / ")
        .and_then(|(group_name, check_name)| {
            let group_name = group_name.trim();
            let check_name = check_name.trim();
            (!group_name.is_empty() && !check_name.is_empty()).then_some(group_name)
        })
        .unwrap_or("other checks")
}

pub fn check_run_display_name(check_run: &CheckRun) -> String {
    let name = crate::job_display_name(&check_run.name);
    name.split_once(" / ")
        .and_then(|(group_name, check_name)| {
            let group_name = group_name.trim();
            let check_name = check_name.trim();
            (group_name == check_group_name(&check_run.name) && !check_name.is_empty())
                .then_some(check_name.to_string())
        })
        .unwrap_or_else(|| name.to_string())
}

/// The GitHub Actions run id in a check's `https://github.com/{owner}/{repo}/actions/runs/{id}` URL.
pub fn actions_run_id(url: &str) -> Option<u64> {
    let path = url
        .strip_prefix("https://github.com/")?
        .split(['?', '#'])
        .next()?;
    let mut segments = path.split('/').skip(2);
    if segments.next()? != "actions" || segments.next()? != "runs" {
        return None;
    }
    segments.next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_prefers_failures_then_pending_then_passed() {
        let summary = |failed, pending, passed, skipped| ChecksSummary {
            total: failed + pending + passed + skipped,
            passed,
            failed,
            pending,
            skipped,
        };

        assert_eq!(summary(1, 1, 1, 0).outcome(), Some(ChecksOutcome::Failed));
        assert_eq!(summary(0, 1, 1, 0).outcome(), Some(ChecksOutcome::Pending));
        assert_eq!(summary(0, 0, 1, 1).outcome(), Some(ChecksOutcome::Passed));
        assert_eq!(summary(0, 0, 0, 2).outcome(), Some(ChecksOutcome::Passed));
        assert_eq!(ChecksSummary::default().outcome(), None);
    }

    #[test]
    fn reads_actions_run_id_from_check_urls() {
        assert_eq!(
            actions_run_id("https://github.com/acme/app/actions/runs/42/job/7?pr=3#step:2:1"),
            Some(42)
        );
        assert_eq!(
            actions_run_id("https://github.com/acme/app/actions/runs/42"),
            Some(42)
        );
        assert_eq!(
            actions_run_id("https://github.com/acme/app/actions/runs/latest"),
            None
        );
        assert_eq!(actions_run_id("https://github.com/acme/app/pull/42"), None);
        assert_eq!(
            actions_run_id("https://example.com/acme/app/actions/runs/42"),
            None
        );
        assert_eq!(actions_run_id("https://github.com/acme/app"), None);
    }

    #[test]
    fn summarizes_check_runs() {
        let check_runs = vec![
            check_run(CheckStatus::Completed, Some(CheckConclusion::Success)),
            check_run(CheckStatus::Completed, Some(CheckConclusion::Failure)),
            check_run(CheckStatus::Completed, Some(CheckConclusion::Skipped)),
            check_run(CheckStatus::InProgress, None),
        ];

        let summary = checks_summary_from_runs(&check_runs);

        assert_eq!(summary.total, 4);
        assert_eq!(summary.passed, 1);
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.skipped, 1);
        assert_eq!(summary.pending, 1);
    }

    #[test]
    fn groups_checks_by_name_prefix_and_collapses_them_by_default() {
        let checks = vec![
            named_check(
                "ci / unit",
                CheckStatus::Completed,
                Some(CheckConclusion::Success),
            ),
            named_check(
                "ci / lint",
                CheckStatus::Completed,
                Some(CheckConclusion::Failure),
            ),
            named_check("security / scan", CheckStatus::InProgress, None),
            named_check("external", CheckStatus::Queued, None),
        ];

        let rows = check_panel_rows(&checks, &HashSet::new(), CheckRunFilter::All);

        assert_eq!(
            row_labels(&rows),
            vec![
                "group:ci:2:closed",
                "group:other checks:1:closed",
                "group:security:1:closed",
            ]
        );
    }

    #[test]
    fn shows_checks_for_expanded_groups() {
        let checks = vec![
            named_check(
                "ci / unit",
                CheckStatus::Completed,
                Some(CheckConclusion::Success),
            ),
            named_check(
                "ci / lint",
                CheckStatus::Completed,
                Some(CheckConclusion::Failure),
            ),
        ];
        let expanded_groups = HashSet::from(["ci".to_string()]);

        let rows = check_panel_rows(&checks, &expanded_groups, CheckRunFilter::All);

        assert_eq!(
            row_labels(&rows),
            vec!["group:ci:2:open", "check:0", "check:1"]
        );
    }

    #[test]
    fn trims_group_prefix_from_check_display_names() {
        let check = named_check(
            "ci / unit",
            CheckStatus::Completed,
            Some(CheckConclusion::Success),
        );
        let external = named_check("external", CheckStatus::Queued, None);

        assert_eq!(check_run_display_name(&check), "unit");
        assert_eq!(check_run_display_name(&external), "external");
    }

    #[test]
    fn filters_checks_by_outcome_before_grouping() {
        let checks = vec![
            named_check(
                "ci / unit",
                CheckStatus::Completed,
                Some(CheckConclusion::Success),
            ),
            named_check(
                "ci / lint",
                CheckStatus::Completed,
                Some(CheckConclusion::Failure),
            ),
            named_check(
                "deploy / smoke",
                CheckStatus::Completed,
                Some(CheckConclusion::Skipped),
            ),
            named_check("external", CheckStatus::Queued, None),
        ];

        let expanded_groups = HashSet::from(["ci".to_string(), "other checks".to_string()]);
        let rows = check_panel_rows(&checks, &expanded_groups, CheckRunFilter::Failed);

        assert_eq!(row_labels(&rows), vec!["group:ci:1:open", "check:1"]);

        let rows = check_panel_rows(&checks, &expanded_groups, CheckRunFilter::Pending);

        assert_eq!(
            row_labels(&rows),
            vec!["group:other checks:1:open", "check:3"]
        );
    }

    fn named_check(
        name: &str,
        status: CheckStatus,
        conclusion: Option<CheckConclusion>,
    ) -> CheckRun {
        let mut check = check_run(status, conclusion);
        check.name = name.to_string();
        check
    }

    fn row_labels(rows: &[CheckPanelRow]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                CheckPanelRow::Group(group) => format!(
                    "group:{}:{}:{}",
                    group.name,
                    group.summary.total,
                    if group.expanded { "open" } else { "closed" }
                ),
                CheckPanelRow::Check { check_index } => format!("check:{check_index}"),
            })
            .collect()
    }

    fn check_run(status: CheckStatus, conclusion: Option<CheckConclusion>) -> CheckRun {
        CheckRun {
            id: None,
            name: "check".to_string(),
            status,
            conclusion,
            details_url: None,
            html_url: None,
            started_at: None,
            completed_at: None,
        }
    }
}
