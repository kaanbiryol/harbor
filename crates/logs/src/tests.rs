use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use chrono::{TimeZone, Utc};
use harbor_domain::{CheckConclusion, CheckStatus, WorkflowJob, WorkflowRun, WorkflowStep};

use super::*;

#[test]
fn navigation_includes_checks_from_every_workflow_and_expands_only_the_selected_job() {
    let time = Utc
        .with_ymd_and_hms(2026, 5, 1, 10, 0, 0)
        .single()
        .expect("valid test timestamp");
    let first = WorkflowRun {
        id: 42,
        workflow_id: Some(9),
        name: "build".to_string(),
        workflow_name: Some("CI".to_string()),
        status: CheckStatus::Completed,
        conclusion: Some(CheckConclusion::Failure),
        head_branch: "feature".to_string(),
        head_sha: "abc123".to_string(),
        event: "pull_request".to_string(),
        url: "https://api.github.com/repos/acme/app/actions/runs/42".to_string(),
        html_url: "https://github.com/acme/app/actions/runs/42".to_string(),
        created_at: time,
        updated_at: time,
        run_number: Some(7),
        run_attempt: Some(1),
        actor_login: Some("octocat".to_string()),
        run_started_at: Some(time),
    };
    let mut second = first.clone();
    second.id = 84;
    let job = |name: &str| WorkflowJob {
        id: 1,
        name: name.into(),
        status: CheckStatus::Completed,
        conclusion: None,
        steps: vec![WorkflowStep {
            number: 1,
            name: "Run tests".into(),
            status: CheckStatus::Completed,
            conclusion: None,
            started_at: None,
            completed_at: None,
        }],
    };
    let mut jobs_by_run = HashMap::new();
    jobs_by_run.insert(first.id, Ok(Arc::new(vec![job("PR Title")])));
    jobs_by_run.insert(second.id, Ok(Arc::new(vec![job("Android")])));

    let rows = navigation_rows(&[first, second], &jobs_by_run, Some(84), Some("Android"));

    assert_eq!(
        rows.iter()
            .filter(|row| row.job.is_some())
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["PR Title", "Android", "Run tests"]
    );
    let ids = rows.iter().map(|row| &row.id).collect::<HashSet<_>>();
    assert_eq!(ids.len(), rows.len());
    assert!(
        rows.iter()
            .filter(|row| row.step.is_some())
            .all(|row| row.run_id == 84)
    );
}

#[test]
fn filters_by_job_step_and_case_insensitive_query() {
    let chunk = parse_workflow_log(
        1,
        "test (1)\tBuild\tok\ntest (2)\tBuild\tERROR: failed\ntest (2)\tTest\tok",
    );
    assert_eq!(
        filter_log_lines(&chunk, Some(&("test (2)".into(), None)), ""),
        vec![1, 2]
    );
    assert_eq!(
        filter_log_lines(
            &chunk,
            Some(&("test (2)".into(), Some("Build".into()))),
            "error"
        ),
        vec![1]
    );
    assert!(filter_log_lines(&chunk, None, "missing").is_empty());
}

#[test]
fn query_matching_preserves_unicode_lowercasing() {
    let chunk = parse_workflow_log(1, "Build OK\n\u{212A}elvin\nÉCHEC du test\nplain");
    assert_eq!(filter_log_lines(&chunk, None, "build ok"), vec![0]);
    assert_eq!(filter_log_lines(&chunk, None, "kelvin"), vec![1]);
    assert_eq!(filter_log_lines(&chunk, None, "échec"), vec![2]);
    assert_eq!(filter_log_lines(&chunk, None, "\u{212A}"), vec![0, 1]);
}
#[test]
fn measures_and_joins_visible_lines() {
    let chunk = parse_workflow_log(1, "short\nthe longest line\nmid line");
    assert_eq!(widest_line_position(&chunk, &[0, 1, 2]), Some(1));
    assert_eq!(widest_line_position(&chunk, &[2, 0]), Some(0));
    assert_eq!(widest_line_position(&chunk, &[]), None);
    assert_eq!(joined_log_text(&chunk, &[2, 0, 99]), "mid line\nshort");
}

#[test]
fn selects_first_failed_job_and_step() {
    let job = |name: &str, conclusion, steps: Vec<(&str, Option<CheckConclusion>)>| WorkflowJob {
        id: 1,
        name: name.to_string(),
        status: CheckStatus::Completed,
        conclusion,
        steps: steps
            .into_iter()
            .enumerate()
            .map(|(index, (name, conclusion))| WorkflowStep {
                name: name.to_string(),
                number: index as u32 + 1,
                status: CheckStatus::Completed,
                conclusion,
                started_at: None,
                completed_at: None,
            })
            .collect(),
    };
    let jobs = [
        job("lint", Some(CheckConclusion::Success), Vec::new()),
        job(
            "test",
            Some(CheckConclusion::TimedOut),
            vec![
                ("Checkout", Some(CheckConclusion::Success)),
                ("Run tests", Some(CheckConclusion::Failure)),
            ],
        ),
        job("build", Some(CheckConclusion::Failure), Vec::new()),
    ];
    assert_eq!(
        first_failed_section(&jobs),
        Some(("test".to_string(), Some("Run tests".to_string())))
    );
    assert_eq!(
        first_failed_section(&jobs[2..]),
        Some(("build".to_string(), None))
    );
    assert_eq!(first_failed_section(&jobs[..1]), None);
    assert_eq!(
        failed_step_sections(&jobs),
        vec![("test".to_string(), Some("Run tests".to_string()))]
    );
    assert!(!all_jobs_skipped(&jobs));
    assert!(!all_jobs_skipped(&[]));
    assert!(all_jobs_skipped(&[job(
        "deploy",
        Some(CheckConclusion::Skipped),
        Vec::new()
    )]));
}

#[test]
fn indexes_large_logs() {
    let text = "job\tstep\t2026-01-01T00:00:00Z output\n".repeat(100_000);
    let start = std::time::Instant::now();
    let chunk = parse_workflow_log(1, &text);
    let indices = filter_log_lines(&chunk, None, "output");
    assert_eq!(indices.len(), 100_000);
    eprintln!(
        "100k log lines parsed and searched in {:?}",
        start.elapsed()
    );
}

#[test]
fn matches_sanitized_archive_job_names() {
    let chunk = parse_workflow_log(
        1,
        "profile _ branch\tOutput\tbuild output\nBuild windows-2025 node-\tOutput\tother output",
    );
    assert_eq!(
        filter_log_lines(&chunk, Some(&("profile / branch".into(), None)), ""),
        vec![0]
    );
    assert_eq!(
        filter_log_lines(
            &chunk,
            Some(&("Build: \"windows-2025\" node-*\n".into(), None)),
            ""
        ),
        vec![1]
    );
}

#[test]
fn parses_log_lines_with_severity() {
    let chunk = parse_workflow_log(42, "build\nwarning: slow\n::error::failed\n");

    assert_eq!(chunk.run_id, 42);
    assert_eq!(chunk.lines.len(), 3);
    assert_eq!(chunk.lines[0].number, 1);
    assert_eq!(chunk.lines[0].severity, LogSeverity::Info);
    assert_eq!(chunk.lines[1].severity, LogSeverity::Warning);
    assert_eq!(chunk.lines[2].severity, LogSeverity::Error);
    assert_eq!(chunk.warning_line_indices, [1]);
    assert_eq!(chunk.error_line_indices, [2]);
}

#[test]
fn incrementally_parses_lines_split_across_chunks() {
    let mut parser = WorkflowLogParser::new(42);
    parser.push("build\nwarn");
    parser.push("ing: slow\r\n::error::failed");
    let chunk = parser.finish();

    assert_eq!(
        chunk
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["build", "warning: slow", "::error::failed"]
    );
    assert_eq!(chunk.warning_line_indices, [1]);
    assert_eq!(chunk.error_line_indices, [2]);
}

#[test]
fn classifies_mixed_case_severity_without_normalizing_line_text() {
    let chunk = parse_workflow_log(42, "ERROR: failed\n[Warning] slow\n::Debug::details\n");

    assert_eq!(chunk.lines[0].severity, LogSeverity::Error);
    assert_eq!(chunk.lines[1].severity, LogSeverity::Warning);
    assert_eq!(chunk.lines[2].severity, LogSeverity::Trace);
    assert_eq!(chunk.lines[0].text, "ERROR: failed");
}

#[test]
fn maps_combined_job_output_to_steps_using_timestamps() {
    let start = Utc.with_ymd_and_hms(2026, 9, 7, 12, 0, 0).unwrap();
    let jobs = [WorkflowJob {
        id: 1,
        name: "build / test".to_string(),
        status: CheckStatus::Completed,
        conclusion: None,
        steps: ["Set up job", "Run / tests"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| WorkflowStep {
                name: name.to_string(),
                number: index as u32 + 1,
                status: CheckStatus::Completed,
                conclusion: None,
                started_at: Some(start + chrono::Duration::seconds(index as i64 * 10)),
                completed_at: Some(start + chrono::Duration::seconds((index as i64 + 1) * 10)),
            })
            .collect(),
    }];
    let chunk = parse_workflow_log_with_jobs(
        1,
        concat!(
            "build _ test\tOutput\t2026-09-07T12:00:01Z setup\n",
            "build _ test\tUNKNOWN STEP\t2026-09-07T12:00:10.100Z test output\n",
            "build _ test\tRun _ tests\toutput without timestamp\n",
            "build _ test\tOutput\t2026-09-07T12:00:20.500Z final output\n",
            "build _ test\tOutput\t2026-09-07T12:00:30Z outside any step\n",
        ),
        &jobs,
    );

    assert_eq!(chunk.lines[0].step.as_deref(), Some("Set up job"));
    assert_eq!(chunk.lines[4].step.as_deref(), Some("Output"));
    assert_eq!(
        filter_log_lines(
            &chunk,
            Some(&("build / test".into(), Some("Run / tests".into()))),
            ""
        ),
        [1, 2, 3]
    );
}

#[test]
fn displays_terminal_output_without_escape_sequences_or_runner_markers() {
    let chunk = parse_workflow_log(
        1,
        concat!(
            "job\tTest\t2026-09-07T12:00:00Z ##[group]Run tests\n",
            "job\tTest\t2026-09-07T12:00:00Z ##[command]cargo test\n",
            "job\tTest\t\u{1b}[31merror: failed café\u{1b}[0m\n",
            "job\tTest\t\u{1b}]8;;https://example.com\u{1b}\\details\u{1b}]8;;\u{1b}\\\n",
            "job\tTest\t2026-09-07T12:00:01Z ##[endgroup]\n",
        ),
    );
    assert_eq!(chunk.lines.len(), 4);
    assert_eq!(chunk.lines[0].text, "2026-09-07T12:00:00Z Run tests");
    assert_eq!(chunk.lines[1].text, "2026-09-07T12:00:00Z cargo test");
    assert_eq!(chunk.lines[2].text, "error: failed café");
    assert_eq!(chunk.lines[3].text, "details");
    assert_eq!(chunk.error_line_indices, [2]);
}

#[test]
fn preserves_job_step_and_output_tabs() {
    let chunk = parse_workflow_log(
        1,
        "test (2)\tRun tests\t2026-01-01T00:00:00Z error: a\tb\nplain",
    );
    assert_eq!(chunk.lines[0].job.as_deref(), Some("test (2)"));
    assert_eq!(chunk.lines[0].step.as_deref(), Some("Run tests"));
    assert!(chunk.lines[0].text.ends_with("a\tb"));
    assert_eq!(chunk.lines[1].job, None);
}
