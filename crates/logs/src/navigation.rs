use std::{collections::HashMap, sync::Arc};

use harbor_domain::{
    WorkflowConclusion, WorkflowJob, WorkflowRun, WorkflowStatus, job_display_name,
    workflow_outcome_label,
};

// Narrower than `WorkflowRun::failed`: cancelled and action-required steps are stopped, not
// broken, so failed-step navigation skips them.
fn is_failure(conclusion: Option<WorkflowConclusion>) -> bool {
    matches!(
        conclusion,
        Some(WorkflowConclusion::Failure | WorkflowConclusion::TimedOut)
    )
}

/// Returns the first failed job and its first failed step, used as the initial log section.
pub fn first_failed_section(jobs: &[WorkflowJob]) -> Option<(String, Option<String>)> {
    let job = jobs.iter().find(|job| is_failure(job.conclusion))?;
    let step = job
        .steps
        .iter()
        .find(|step| is_failure(step.conclusion))
        .map(|step| step.name.clone());
    Some((job.name.clone(), step))
}

/// Returns every failed step as a `(job, step)` log section, in job and step order.
pub fn failed_step_sections(jobs: &[WorkflowJob]) -> Vec<(String, Option<String>)> {
    jobs.iter()
        .flat_map(|job| {
            job.steps
                .iter()
                .filter(|step| is_failure(step.conclusion))
                .map(|step| (job.name.clone(), Some(step.name.clone())))
        })
        .collect()
}

pub fn all_jobs_skipped(jobs: &[WorkflowJob]) -> bool {
    !jobs.is_empty()
        && jobs
            .iter()
            .all(|job| job.conclusion == Some(WorkflowConclusion::Skipped))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogNavigationRow {
    pub id: String,
    pub run_id: u64,
    pub job: Option<String>,
    pub step: Option<String>,
    pub label: String,
    pub detail: String,
    pub status: WorkflowStatus,
    pub conclusion: Option<WorkflowConclusion>,
    pub jobs_unavailable: bool,
}

pub fn navigation_rows(
    runs: &[WorkflowRun],
    jobs_by_run: &HashMap<u64, Result<Arc<Vec<WorkflowJob>>, String>>,
    selected_run: Option<u64>,
    selected_job: Option<&str>,
) -> Vec<LogNavigationRow> {
    let mut rows = Vec::new();
    for run in runs {
        let jobs = jobs_by_run.get(&run.id);
        rows.push(LogNavigationRow {
            id: format!("run-{}", run.id),
            run_id: run.id,
            job: None,
            step: None,
            label: run.label().to_string(),
            detail: match jobs {
                Some(Ok(jobs)) => format!(
                    "{} checks · {}",
                    jobs.len(),
                    workflow_outcome_label(run.status, run.conclusion)
                ),
                Some(Err(error)) => format!("Checks unavailable: {error}"),
                None => "Loading checks…".to_string(),
            },
            status: run.status,
            conclusion: run.conclusion,
            jobs_unavailable: jobs.is_some_and(Result::is_err),
        });
        let Some(Ok(jobs)) = jobs else {
            continue;
        };
        for job in jobs.iter() {
            rows.push(LogNavigationRow {
                id: format!("{}-{}", run.id, job.id),
                run_id: run.id,
                job: Some(job.name.clone()),
                step: None,
                label: job_display_name(&job.name).into_owned(),
                detail: workflow_outcome_label(job.status, job.conclusion).to_string(),
                status: job.status,
                conclusion: job.conclusion,
                jobs_unavailable: false,
            });
            if selected_run != Some(run.id) || selected_job != Some(job.name.as_str()) {
                continue;
            }
            for step in &job.steps {
                let duration = step
                    .started_at
                    .zip(step.completed_at)
                    .map(|(start, end)| format!(" · {}s", (end - start).num_seconds().max(0)))
                    .unwrap_or_default();
                rows.push(LogNavigationRow {
                    id: format!("{}-{}-{}", run.id, job.id, step.number),
                    run_id: run.id,
                    job: Some(job.name.clone()),
                    step: Some(step.name.clone()),
                    label: step.name.clone(),
                    detail: format!(
                        "{}{duration}",
                        workflow_outcome_label(step.status, step.conclusion)
                    ),
                    status: step.status,
                    conclusion: step.conclusion,
                    jobs_unavailable: false,
                });
            }
        }
    }
    rows
}
