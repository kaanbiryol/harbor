use crate::gpui_component::{Icon, StyledExt};
use gpui::{AnyElement, Context, Div, Stateful, div, prelude::*, px};
use harbor_domain::{MergeState, PullRequest, ReviewDecision};

use crate::panels::{PullRequestMergeQueueStatus, pull_request_merge_queue_status};
use crate::{
    icons::Octicon,
    visual::{Tone, color, tone_colors},
    workspace::AppView,
};

use crate::panels::{
    MergeReadiness, PullRequestReadiness, ReviewReadiness,
    merge_readiness as classify_merge_readiness,
    pull_request_readiness as classify_pull_request_readiness,
    review_readiness as classify_review_readiness,
};

impl AppView {
    pub(super) fn render_merge_readiness_card(
        &self,
        pr: &PullRequest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (_, review_tone) = review_readiness(pr.review_decision);
        let (_, merge_description, merge_tone) = merge_readiness(pr);
        // Most merge states repeat the status headline; only surface the ones it cannot express.
        let show_merge_row = match classify_merge_readiness(pr) {
            MergeReadiness::Behind => true,
            MergeReadiness::Blocked => {
                classify_pull_request_readiness(pr) == PullRequestReadiness::Ready
            }
            _ => false,
        };
        let (status_label, status_description, status_tone) = pull_request_readiness(pr);
        let merge_queue_status = pull_request_merge_queue_status(pr);
        let unresolved_tone = if pr.unresolved_threads == 0 {
            Tone::Success
        } else {
            Tone::Warning
        };
        let checks_tone = if pr.checks_summary.failed > 0 {
            Tone::Danger
        } else if pr.checks_summary.pending > 0 {
            Tone::Warning
        } else {
            Tone::Success
        };
        let checks_label = if pr.checks_summary.failed > 0 {
            format!("{} failed", pr.checks_summary.failed)
        } else if pr.checks_summary.pending > 0 {
            format!("{} pending", pr.checks_summary.pending)
        } else {
            format!("{} passed", pr.checks_summary.passed)
        };
        let (conflicts_label, conflicts_tone) = if pr.merge_state == Some(MergeState::Dirty) {
            ("Resolve to merge", Tone::Danger)
        } else {
            ("None", Tone::Success)
        };

        let (review_label, _) = review_readiness(pr.review_decision);
        let conversations_label = match pr.unresolved_threads {
            0 => "All resolved".to_string(),
            count => format!("{count} open"),
        };

        div()
            .debug_selector(|| "pull-request-merge-readiness".to_string())
            .flex()
            .flex_col()
            .child(render_readiness_status(
                status_label,
                status_description,
                status_tone,
            ))
            .child(render_summary_row(
                "pull-request-review-readiness-row",
                "Approval",
                review_label,
                review_tone,
            ))
            .child(render_summary_row(
                "pull-request-checks-summary-row",
                "Checks",
                checks_label,
                checks_tone,
            ))
            .child(render_summary_row(
                "pull-request-conflicts-summary-row",
                "Conflicts",
                conflicts_label,
                conflicts_tone,
            ))
            .child(
                div()
                    .debug_selector(|| "pull-request-unresolved-conversations".to_string())
                    .child(
                        render_summary_row(
                            "pull-request-unresolved-conversations-row",
                            "Conversations",
                            conversations_label,
                            unresolved_tone,
                        )
                        .cursor_pointer()
                        .rounded_md()
                        .hover(|style| style.bg(color::row_hover()))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.set_overview_unresolved_threads_only(true, cx);
                        })),
                    ),
            )
            .when(show_merge_row, |card| {
                card.child(render_summary_row(
                    "pull-request-merge-readiness-row",
                    "Merge",
                    merge_description,
                    merge_tone,
                ))
            })
            .when_some(merge_queue_status, |card, queue_status| {
                let value = match queue_status {
                    PullRequestMergeQueueStatus::Waiting => queue_status.label().to_string(),
                    PullRequestMergeQueueStatus::Queued => format!("Queued for {}", pr.base_ref),
                };
                card.child(render_summary_row(
                    "pull-request-merge-queue-summary-row",
                    "Merge queue",
                    value,
                    Tone::Warning,
                ))
            })
            .into_any_element()
    }
}

pub(super) fn render_readiness_status(
    label: &'static str,
    description: &'static str,
    tone: Tone,
) -> Div {
    let colors = tone_colors(tone);

    div()
        .pb_3()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(8.0)).rounded_full().bg(colors.text))
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(color::text_primary())
                        .child(label),
                ),
        )
        .child(
            div()
                .pl_4()
                .text_sm()
                .text_color(color::text_muted())
                .child(description),
        )
}

pub(super) fn render_summary_row(
    id: &'static str,
    label: &'static str,
    value: impl Into<String>,
    tone: Tone,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.0))
        .flex()
        .items_center()
        .gap_2p5()
        .child(render_check_mark(tone))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(color::text_secondary())
                .child(label),
        )
        .child(
            div()
                .text_sm()
                .text_color(color::text_muted())
                .child(value.into()),
        )
}

/// A filled mark for met requirements and a hollow ring for ones still open.
fn render_check_mark(tone: Tone) -> impl IntoElement {
    let colors = tone_colors(tone);
    let mark = div()
        .size(px(16.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full();

    match tone {
        Tone::Success | Tone::Danger => mark.bg(colors.text).child(
            Icon::new(if tone == Tone::Success {
                Octicon::Check
            } else {
                Octicon::X
            })
            .size(px(11.0))
            .text_color(color::content_background()),
        ),
        _ => mark.border_2().border_color(colors.text),
    }
}

pub(super) fn pull_request_readiness(pr: &PullRequest) -> (&'static str, &'static str, Tone) {
    let readiness = classify_pull_request_readiness(pr);
    let tone = match readiness {
        PullRequestReadiness::Conflicts
        | PullRequestReadiness::ChecksFailed
        | PullRequestReadiness::ChangesRequested => Tone::Danger,
        PullRequestReadiness::ChecksPending
        | PullRequestReadiness::ReviewRequired
        | PullRequestReadiness::ConversationsOpen => Tone::Warning,
        PullRequestReadiness::Draft => Tone::Neutral,
        PullRequestReadiness::Ready => Tone::Success,
    };

    (readiness.label(), readiness.description(), tone)
}

pub(super) fn review_readiness(decision: Option<ReviewDecision>) -> (&'static str, Tone) {
    let readiness = classify_review_readiness(decision);
    let tone = match readiness {
        ReviewReadiness::Approved => Tone::Success,
        ReviewReadiness::ChangesRequested => Tone::Danger,
        ReviewReadiness::Pending => Tone::Warning,
    };

    (readiness.label(), tone)
}

pub(super) fn merge_readiness(pr: &PullRequest) -> (&'static str, &'static str, Tone) {
    let readiness = classify_merge_readiness(pr);
    let tone = match readiness {
        MergeReadiness::Conflicts | MergeReadiness::Blocked => Tone::Danger,
        MergeReadiness::Behind
        | MergeReadiness::WaitingForApproval
        | MergeReadiness::ConversationsOpen
        | MergeReadiness::ChecksPending => Tone::Warning,
        MergeReadiness::Unknown => Tone::Neutral,
        MergeReadiness::Ready => Tone::Success,
    };

    (readiness.label(), readiness.description(), tone)
}
