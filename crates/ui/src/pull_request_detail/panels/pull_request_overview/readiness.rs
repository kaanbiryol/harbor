use crate::gpui_component::{Icon, StyledExt, tooltip::Tooltip};
use gpui::{AnyElement, Context, Div, SharedString, Stateful, div, prelude::*, px};
use harbor_domain::{
    MergeState, PullRequest, ReviewDecision,
    checks::ChecksOutcome,
    pull_request_signals::{
        MergeReadiness, PullRequestMergeQueueStatus, PullRequestReadiness, ReviewReadiness,
        merge_readiness as classify_merge_readiness, pull_request_merge_queue_status,
        pull_request_readiness as classify_pull_request_readiness,
        review_readiness as classify_review_readiness,
    },
};

use crate::{
    actions::PanelTab,
    icons::Octicon,
    pull_request_detail::PullRequestDetailView,
    visual::{Tone, color, tone_colors},
};

struct MergeChecklistItem {
    id: &'static str,
    label: &'static str,
    value: String,
    tone: Tone,
    target: Option<ChecklistTarget>,
}

/// The requirements the sidebar lists, shared with the header so both name the same blockers.
fn merge_checklist(pr: &PullRequest) -> [MergeChecklistItem; 4] {
    let (review_label, review_tone) = review_readiness(pr.review_decision);
    let checks = pr.checks_summary;
    let (checks_label, checks_tone) = match checks.outcome().unwrap_or(ChecksOutcome::Passed) {
        ChecksOutcome::Failed => (format!("{} failed", checks.failed), Tone::Danger),
        ChecksOutcome::Pending => (format!("{} pending", checks.pending), Tone::Warning),
        ChecksOutcome::Passed => (format!("{} passed", checks.passed), Tone::Success),
    };
    let (conflicts_label, conflicts_tone) = if pr.merge_state == Some(MergeState::Dirty) {
        ("Resolve to merge", Tone::Danger)
    } else {
        ("None", Tone::Success)
    };
    let (conversations_label, conversations_tone) = match pr.unresolved_threads {
        0 => ("All resolved".to_string(), Tone::Success),
        count => (format!("{count} open"), Tone::Warning),
    };

    [
        MergeChecklistItem {
            id: "pull-request-review-readiness-row",
            label: "Approval",
            value: review_label.to_string(),
            tone: review_tone,
            target: None,
        },
        MergeChecklistItem {
            id: "pull-request-checks-summary-row",
            label: "Checks",
            value: checks_label,
            tone: checks_tone,
            target: Some(ChecklistTarget::Checks),
        },
        MergeChecklistItem {
            id: "pull-request-conflicts-summary-row",
            label: "Conflicts",
            value: conflicts_label.to_string(),
            tone: conflicts_tone,
            target: None,
        },
        MergeChecklistItem {
            id: "pull-request-unresolved-conversations-row",
            label: "Conversations",
            value: conversations_label,
            tone: conversations_tone,
            target: Some(ChecklistTarget::Conversations),
        },
    ]
}

/// The unmet checklist items, for the disabled merge button's tooltip.
pub(crate) fn merge_blocker_summary(pr: &PullRequest) -> Option<String> {
    let blockers = merge_checklist(pr)
        .into_iter()
        .filter(|item| item.tone != Tone::Success)
        .map(|item| format!("{}: {}", item.label, item.value))
        .collect::<Vec<_>>();
    (!blockers.is_empty()).then(|| blockers.join(" · "))
}

impl PullRequestDetailView {
    pub(super) fn render_merge_readiness_card(
        &self,
        pr: &PullRequest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (_, merge_description, merge_tone) = merge_readiness(pr);
        // Most merge states repeat a checklist row; only surface the ones it cannot express.
        let show_merge_row = match classify_merge_readiness(pr) {
            MergeReadiness::Behind => true,
            MergeReadiness::Blocked => {
                classify_pull_request_readiness(pr) == PullRequestReadiness::Ready
            }
            _ => false,
        };
        let merge_queue_status = pull_request_merge_queue_status(pr);
        let rows = merge_checklist(pr).map(|item| {
            let row = render_summary_row(item.id, item.label, item.value, item.tone);
            match item.target {
                Some(target) => row
                    .cursor_pointer()
                    .rounded_md()
                    .hover(|style| style.bg(color::row_hover()))
                    .on_click(cx.listener(move |view, _, _, cx| match target {
                        ChecklistTarget::Checks => view.select_panel_tab(PanelTab::Checks, cx),
                        ChecklistTarget::Conversations => {
                            view.set_overview_unresolved_threads_only(true, cx)
                        }
                    }))
                    .into_any_element(),
                None => row.into_any_element(),
            }
        });

        div()
            .debug_selector(|| "pull-request-merge-readiness".to_string())
            .flex()
            .flex_col()
            .child(
                div()
                    .pb_1()
                    .text_xs()
                    .font_medium()
                    .text_color(color::text_muted())
                    .child("Merge"),
            )
            .children(rows)
            .when(show_merge_row, |card| {
                card.child(render_summary_row(
                    "pull-request-merge-readiness-row",
                    "Requirements",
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

#[derive(Clone, Copy)]
enum ChecklistTarget {
    Checks,
    Conversations,
}

pub(super) fn render_summary_row(
    id: &'static str,
    label: &'static str,
    value: impl Into<SharedString>,
    tone: Tone,
) -> Stateful<Div> {
    let met = tone == Tone::Success;
    let value = value.into();
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .h(px(30.0))
        .flex()
        .items_center()
        .gap_2p5()
        .child(render_check_mark(tone))
        // Met requirements fade back so the ones blocking the merge stand out.
        .child(
            div()
                .debug_selector(move || format!("{id}-label"))
                .flex_none()
                .whitespace_nowrap()
                .text_sm()
                .text_color(if met {
                    color::text_muted()
                } else {
                    color::text_primary()
                })
                .child(label),
        )
        .child(
            div()
                .id("value")
                .debug_selector(move || format!("{id}-value"))
                .ml_auto()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(match tone {
                    Tone::Warning | Tone::Danger => tone_colors(tone).text,
                    _ => color::text_muted(),
                })
                .child(value.clone())
                .tooltip(move |window, cx| Tooltip::new(value.clone()).build(window, cx)),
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

#[cfg(test)]
mod tests {
    use harbor_domain::{MergeState, ReviewDecision};

    use super::{merge_blocker_summary, merge_readiness};
    use crate::test_fixtures::pull_request;

    #[test]
    fn clean_merge_state_still_requires_approval_and_resolved_conversations() {
        let mut pull_request = pull_request();
        pull_request.merge_state = Some(MergeState::Clean);
        pull_request.review_decision = None;
        pull_request.unresolved_threads = 5;

        assert_eq!(merge_readiness(&pull_request).0, "Blocked");
        assert_eq!(
            merge_blocker_summary(&pull_request).as_deref(),
            Some("Approval: Pending · Conversations: 5 open")
        );

        pull_request.review_decision = Some(ReviewDecision::Approved);
        assert_eq!(merge_readiness(&pull_request).0, "Blocked");
        assert_eq!(
            merge_blocker_summary(&pull_request).as_deref(),
            Some("Conversations: 5 open")
        );

        pull_request.unresolved_threads = 0;
        assert_eq!(merge_readiness(&pull_request).0, "Ready");
        assert_eq!(merge_blocker_summary(&pull_request), None);
    }
}
