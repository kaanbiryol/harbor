use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CheckConclusion, CheckStatus};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum WorkflowStatus {
    Queued,
    InProgress,
    Completed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum WorkflowConclusion {
    Success,
    Failure,
    Cancelled,
    Skipped,
    TimedOut,
    ActionRequired,
}

impl From<WorkflowStatus> for CheckStatus {
    fn from(status: WorkflowStatus) -> Self {
        match status {
            WorkflowStatus::Queued => Self::Queued,
            WorkflowStatus::InProgress => Self::InProgress,
            WorkflowStatus::Completed => Self::Completed,
        }
    }
}

impl From<WorkflowConclusion> for CheckConclusion {
    fn from(conclusion: WorkflowConclusion) -> Self {
        match conclusion {
            WorkflowConclusion::Success => Self::Success,
            WorkflowConclusion::Failure => Self::Failure,
            WorkflowConclusion::Cancelled => Self::Cancelled,
            WorkflowConclusion::Skipped => Self::Skipped,
            WorkflowConclusion::TimedOut => Self::TimedOut,
            WorkflowConclusion::ActionRequired => Self::ActionRequired,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum WorkflowState {
    Active,
    DisabledManually,
    DisabledInactivity,
    DisabledFork,
    Deleted,
    Unknown(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub state: WorkflowState,
    pub html_url: String,
    pub badge_url: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub id: u64,
    pub workflow_id: Option<u64>,
    pub name: String,
    pub workflow_name: Option<String>,
    pub status: WorkflowStatus,
    pub conclusion: Option<WorkflowConclusion>,
    pub head_branch: String,
    pub head_sha: String,
    pub event: String,
    pub url: String,
    pub html_url: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub run_number: Option<u64>,
    pub run_attempt: Option<u64>,
    pub actor_login: Option<String>,
    pub run_started_at: Option<DateTime<Utc>>,
}

impl WorkflowRun {
    pub fn label(&self) -> &str {
        self.workflow_name.as_deref().unwrap_or(&self.name)
    }

    pub fn failed(&self) -> bool {
        matches!(
            (self.status, self.conclusion),
            (
                WorkflowStatus::Completed,
                Some(
                    WorkflowConclusion::Failure
                        | WorkflowConclusion::Cancelled
                        | WorkflowConclusion::TimedOut
                        | WorkflowConclusion::ActionRequired
                )
            )
        )
    }
}

/// The run a rerun or a log view starts from: the first failed run, else the first run.
pub fn failed_or_first_workflow_run(runs: &[WorkflowRun]) -> Option<&WorkflowRun> {
    runs.iter()
        .find(|run| run.failed())
        .or_else(|| runs.first())
}

/// The first run that knows its workflow, with that workflow's id. A new dispatch targets it.
pub fn dispatchable_workflow_run(runs: &[WorkflowRun]) -> Option<(&WorkflowRun, u64)> {
    runs.iter().find_map(|run| Some((run, run.workflow_id?)))
}

pub fn workflow_outcome_label(
    status: WorkflowStatus,
    conclusion: Option<WorkflowConclusion>,
) -> &'static str {
    match (status, conclusion) {
        (WorkflowStatus::Completed, Some(WorkflowConclusion::Success)) => "passed",
        (WorkflowStatus::Completed, Some(WorkflowConclusion::Skipped)) => "skipped",
        (WorkflowStatus::Completed, Some(WorkflowConclusion::Cancelled)) => "cancelled",
        (WorkflowStatus::Completed, Some(WorkflowConclusion::TimedOut)) => "timed out",
        (WorkflowStatus::Completed, Some(WorkflowConclusion::ActionRequired)) => "action required",
        (WorkflowStatus::Completed, Some(WorkflowConclusion::Failure) | None) => "failed",
        (WorkflowStatus::InProgress, _) => "running",
        (WorkflowStatus::Queued, _) => "queued",
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkflowJob {
    pub id: u64,
    pub name: String,
    pub status: WorkflowStatus,
    pub conclusion: Option<WorkflowConclusion>,
    pub steps: Vec<WorkflowStep>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkflowStep {
    pub name: String,
    pub number: u32,
    pub status: WorkflowStatus,
    pub conclusion: Option<WorkflowConclusion>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
}

/// Removes `${{ ... }}` expressions GitHub left unexpanded, which happens when a
/// matrix job is skipped before its matrix is evaluated.
pub fn job_display_name(name: &str) -> std::borrow::Cow<'_, str> {
    if !name.contains("${{") {
        return name.into();
    }

    let mut stripped = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(start) = rest.find("${{") {
        stripped.push_str(&rest[..start]);
        match rest[start..].find("}}") {
            Some(end) => rest = &rest[start + end + 2..],
            None => {
                rest = &rest[start..];
                break;
            }
        }
    }
    stripped.push_str(rest);

    let collapsed = stripped
        .replace("()", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = collapsed.trim_matches(|character: char| {
        character.is_whitespace() || matches!(character, '/' | '-' | ',')
    });
    if trimmed.is_empty() {
        name.into()
    } else {
        trimmed.to_string().into()
    }
}

#[cfg(test)]
mod workflow_run_target_tests {
    use chrono::{TimeZone, Utc};

    use super::*;

    fn run(id: u64, workflow_id: Option<u64>, conclusion: WorkflowConclusion) -> WorkflowRun {
        let time = Utc.timestamp_opt(0, 0).single().expect("valid test time");
        WorkflowRun {
            id,
            workflow_id,
            name: format!("run {id}"),
            workflow_name: None,
            status: WorkflowStatus::Completed,
            conclusion: Some(conclusion),
            head_branch: "main".into(),
            head_sha: "abc123".into(),
            event: "push".into(),
            url: String::new(),
            html_url: String::new(),
            created_at: time,
            updated_at: time,
            run_number: None,
            run_attempt: None,
            actor_login: None,
            run_started_at: None,
        }
    }

    #[test]
    fn rerun_starts_from_the_first_failed_run_or_the_first_run() {
        let passed = run(1, None, WorkflowConclusion::Success);
        let cancelled = run(2, None, WorkflowConclusion::Cancelled);
        let failed = run(3, None, WorkflowConclusion::Failure);

        let runs = [passed.clone(), cancelled, failed];
        assert_eq!(
            failed_or_first_workflow_run(&runs).map(|run| run.id),
            Some(2)
        );
        assert_eq!(
            failed_or_first_workflow_run(std::slice::from_ref(&passed)).map(|run| run.id),
            Some(1)
        );
        assert_eq!(failed_or_first_workflow_run(&[]), None);
    }

    #[test]
    fn dispatch_targets_the_first_run_with_a_workflow_id() {
        let runs = [
            run(1, None, WorkflowConclusion::Failure),
            run(2, Some(20), WorkflowConclusion::Success),
            run(3, Some(30), WorkflowConclusion::Success),
        ];

        assert_eq!(
            dispatchable_workflow_run(&runs).map(|(run, workflow_id)| (run.id, workflow_id)),
            Some((2, 20))
        );
        assert_eq!(dispatchable_workflow_run(&runs[..1]), None);
    }
}

#[cfg(test)]
mod job_display_name_tests {
    use super::job_display_name;

    #[test]
    fn strips_unexpanded_matrix_expressions() {
        assert_eq!(
            job_display_name("partial matrix / shard ${{ matrix.shard }}"),
            "partial matrix / shard"
        );
        assert_eq!(
            job_display_name("workflow 105 jobs / ${{ matrix.index }}"),
            "workflow 105 jobs"
        );
        assert_eq!(job_display_name("build (${{ matrix.os }})"), "build");
    }

    #[test]
    fn keeps_names_without_expressions_or_with_nothing_left() {
        assert_eq!(job_display_name("build (ubuntu)"), "build (ubuntu)");
        assert_eq!(
            job_display_name("${{ matrix.index }}"),
            "${{ matrix.index }}"
        );
    }
}
