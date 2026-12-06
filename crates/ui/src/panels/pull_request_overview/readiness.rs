use crate::gpui_component::{Icon, Sizable, StyledExt, list::ListItem};
use gpui::{AnyElement, Context, Div, SharedString, div, prelude::*, px};
use harbor_domain::{MergeState, PullRequest, ReviewDecision};

use crate::panels::{PullRequestMergeQueueStatus, pull_request_merge_queue_status};
use crate::{
    icons::Octicon,
    visual::{Tone, color, tone_colors},
    workspace::AppView,
};

use super::sidebar::render_overview_card;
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

        render_overview_card("PR status")
            .debug_selector(|| "pull-request-merge-readiness".to_string())
            .gap_0()
            .child(render_readiness_status(
                status_label,
                status_description,
                status_tone,
            ))
            .child(render_readiness_divider())
            .child(render_readiness_row(
                "pull-request-review-readiness-row",
                "Review",
                review_readiness_description(pr.review_decision),
                Octicon::Eye,
                review_tone,
                false,
            ))
            .when(show_merge_row, |card| {
                card.child(render_readiness_row(
                    "pull-request-merge-readiness-row",
                    "Merge",
                    merge_description,
                    Octicon::CheckCircle,
                    merge_tone,
                    false,
                ))
            })
            .child(
                div()
                    .debug_selector(|| "pull-request-unresolved-conversations".to_string())
                    .child(
                        render_readiness_row(
                            "pull-request-unresolved-conversations-row",
                            "Conversations",
                            match pr.unresolved_threads {
                                0 => "No open threads".to_string(),
                                1 => "Resolve 1 open thread".to_string(),
                                count => format!("Resolve {count} open threads"),
                            },
                            if pr.unresolved_threads == 0 {
                                Octicon::Check
                            } else {
                                Octicon::CommentDiscussion
                            },
                            unresolved_tone,
                            true,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.set_overview_unresolved_threads_only(true, cx);
                        })),
                    ),
            )
            .child(render_readiness_divider())
            .when_some(merge_queue_status, |card, queue_status| {
                let (icon, value) = match queue_status {
                    PullRequestMergeQueueStatus::Waiting => {
                        (Octicon::Clock, queue_status.label().to_string())
                    }
                    PullRequestMergeQueueStatus::Queued => (
                        Octicon::GitPullRequest,
                        format!("Queued for {}", pr.base_ref),
                    ),
                };
                card.child(render_summary_row(
                    "pull-request-merge-queue-summary-row",
                    "Merge queue",
                    value,
                    icon,
                    Tone::Warning,
                ))
            })
            .child(render_summary_row(
                "pull-request-checks-summary-row",
                "Checks",
                checks_label,
                Octicon::CheckCircle,
                checks_tone,
            ))
            .child(render_summary_row(
                "pull-request-conflicts-summary-row",
                "Conflicts",
                conflicts_label,
                if conflicts_tone == Tone::Success {
                    Octicon::CheckCircle
                } else {
                    Octicon::Alert
                },
                conflicts_tone,
            ))
            .into_any_element()
    }
}

pub(super) fn render_readiness_row(
    id: &'static str,
    label: &'static str,
    description: impl Into<SharedString>,
    icon: Octicon,
    tone: Tone,
    navigable: bool,
) -> ListItem {
    // The status headline carries the warning, so pending rows stay neutral.
    let colors = tone_colors(if tone == Tone::Warning {
        Tone::Neutral
    } else {
        tone
    });
    let description = description.into();

    ListItem::new(id)
        .w_full()
        .h(px(52.0))
        .px_0()
        .py_0()
        .rounded_none()
        .disabled(!navigable)
        .when(label != "Review", |element| {
            element.border_t_1().border_color(color::border_subtle())
        })
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).xsmall().text_color(colors.text))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .text_color(color::text_primary())
                                .child(label),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color::text_muted())
                                .child(description),
                        ),
                ),
        )
}

pub(super) fn render_readiness_status(
    label: &'static str,
    description: &'static str,
    tone: Tone,
) -> Div {
    let colors = tone_colors(tone);

    div()
        .py_2()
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
                        .text_color(colors.text)
                        .child(label),
                ),
        )
        .child(
            div()
                .pl_4()
                .text_xs()
                .text_color(color::text_muted())
                .child(description),
        )
}

fn render_readiness_divider() -> Div {
    div()
        .my_2()
        .border_t_1()
        .border_color(color::border_subtle())
}

pub(super) fn render_summary_row(
    id: &'static str,
    label: &'static str,
    value: impl Into<String>,
    icon: Octicon,
    tone: Tone,
) -> impl IntoElement {
    let colors = tone_colors(tone);

    div()
        .id(id)
        .h(px(36.0))
        .flex()
        .items_center()
        .gap_2()
        .child(Icon::new(icon).xsmall().text_color(colors.text))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(color::text_secondary())
                .child(label),
        )
        .child(
            div()
                .text_xs()
                .text_color(color::text_muted())
                .child(value.into()),
        )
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

pub(super) fn review_readiness_description(decision: Option<ReviewDecision>) -> &'static str {
    classify_review_readiness(decision).description()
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
