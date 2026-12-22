use crate::gpui_component::{Icon, Sizable};
use chrono::Duration;
use gpui::{IntoElement, div, prelude::*, px};
use harbor_domain::{CheckStatus, WorkflowRun};

use crate::date_time::{natural_time_label, short_duration_label};
use crate::visual::{color, tone_colors};

use super::{ci_status_icon, ci_status_tone};

pub(crate) fn render_workflow_run_row(run: &WorkflowRun) -> impl IntoElement {
    let colors = tone_colors(ci_status_tone(run.conclusion, run.status));

    div()
        .w_full()
        .min_w_0()
        .border_b_1()
        .border_color(color::border_subtle())
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .child(
            Icon::new(ci_status_icon(run.conclusion, run.status))
                .small()
                .text_color(colors.text),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(color::text_primary())
                        .child(run.name.clone()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(run_metadata(run)),
                ),
        )
        .child(render_branch_label(run))
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .items_end()
                .gap_1()
                .text_xs()
                .text_color(color::text_muted())
                .child(natural_time_label(run.created_at))
                .when_some(run_duration_label(run), |this, label| this.child(label)),
        )
}

fn render_branch_label(run: &WorkflowRun) -> impl IntoElement {
    div()
        .flex_none()
        .max_w(px(220.0))
        .truncate()
        .text_xs()
        .text_color(color::text_muted())
        .child(if run.head_branch.is_empty() {
            "unknown branch".to_string()
        } else {
            run.head_branch.clone()
        })
}

fn run_metadata(run: &WorkflowRun) -> String {
    let workflow = run.workflow_name.as_deref().unwrap_or("workflow");
    let number = run
        .run_number
        .map(|number| format!(" #{number}"))
        .unwrap_or_default();
    let actor = run
        .actor_login
        .as_ref()
        .map(|actor| format!(" by {actor}"))
        .unwrap_or_default();
    let attempt = run
        .run_attempt
        .filter(|attempt| *attempt > 1)
        .map(|attempt| format!(" attempt {attempt}"))
        .unwrap_or_default();

    format!("{workflow}{number}: {}{actor}{attempt}", run.event)
}

// GitHub keeps bumping `updated_at` after a run finishes (for example when its
// logs expire), so a span longer than GitHub's 35-day workflow run limit is not
// a real duration.
fn run_duration_label(run: &WorkflowRun) -> Option<String> {
    if run.status != CheckStatus::Completed {
        return None;
    }

    let start = run.run_started_at.unwrap_or(run.created_at);
    let duration = run.updated_at.signed_duration_since(start);
    (duration >= Duration::zero() && duration <= Duration::days(35))
        .then(|| short_duration_label(duration))
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone, Utc};
    use harbor_domain::{CheckConclusion, CheckStatus, WorkflowRun};

    use super::{run_duration_label, run_metadata};

    fn run() -> WorkflowRun {
        let created_at = Utc
            .with_ymd_and_hms(2026, 7, 8, 10, 0, 0)
            .single()
            .expect("valid test time");
        WorkflowRun {
            id: 42,
            workflow_id: Some(9),
            name: "build".to_string(),
            workflow_name: Some("CI".to_string()),
            status: CheckStatus::Completed,
            conclusion: Some(CheckConclusion::Success),
            head_branch: "main".to_string(),
            head_sha: "abc123".to_string(),
            event: "push".to_string(),
            url: "https://api.github.com/repos/acme/app/actions/runs/42".to_string(),
            html_url: "https://github.com/acme/app/actions/runs/42".to_string(),
            created_at,
            updated_at: created_at + Duration::seconds(75),
            run_number: Some(12),
            run_attempt: Some(2),
            actor_login: Some("octocat".to_string()),
            run_started_at: Some(created_at + Duration::seconds(15)),
        }
    }

    #[test]
    fn formats_run_metadata() {
        assert_eq!(run_metadata(&run()), "CI #12: push by octocat attempt 2");
    }

    #[test]
    fn formats_run_duration_from_start_time() {
        assert_eq!(run_duration_label(&run()).as_deref(), Some("1m"));
    }

    #[test]
    fn hides_duration_when_updated_long_after_completion() {
        let mut run = run();
        run.updated_at = run.created_at + Duration::days(206);
        assert_eq!(run_duration_label(&run), None);
    }

    #[test]
    fn hides_duration_for_unfinished_runs() {
        let mut run = run();
        run.status = CheckStatus::InProgress;
        assert_eq!(run_duration_label(&run), None);
    }
}
