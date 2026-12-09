use crate::gpui_component::{
    ActiveTheme, Icon, Sizable, StyledExt,
    menu::{ContextMenuExt, PopupMenuItem},
    tooltip::Tooltip,
};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};
use harbor_domain::{
    ChecksSummary, PullRequest, PullRequestState, ReviewDecision,
    pull_request_signals::{PullRequestInboxGroup, PullRequestRowSignal, pull_request_row_signal},
};

use crate::{
    date_time::month_day_label,
    icons::Octicon,
    panels::people::render_avatar,
    visual::{Tone, color, layout, opacity, tone_colors},
    workspace::{AppView, async_updates::AppViewAsyncUpdateExt},
};

fn render_row_signal(signal: PullRequestRowSignal) -> impl IntoElement {
    let (icon, tone, tooltip) = match signal {
        PullRequestRowSignal::MergeConflict => (Octicon::Alert, Tone::Danger, "Merge conflict"),
        PullRequestRowSignal::ChangesRequested => (
            Octicon::CommentDiscussion,
            Tone::Danger,
            "Changes requested",
        ),
        PullRequestRowSignal::ReviewNeeded => (Octicon::Eye, Tone::Warning, "Review required"),
    };

    render_status_indicator("pr-row-signal", icon, tone, tooltip)
}

fn render_status_indicator(
    id: &'static str,
    icon: Octicon,
    tone: Tone,
    tooltip: &'static str,
) -> impl IntoElement {
    let text_color = tone_colors(tone).text;

    div()
        .id(id)
        .flex_none()
        .h(px(16.))
        .w(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(text_color)
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .child(Icon::new(icon).xsmall().text_color(text_color))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace::render) enum PullRequestCheckIndicator {
    Failed,
    Pending,
    Passed,
}

pub(in crate::workspace::render) fn pull_request_check_indicator(
    summary: ChecksSummary,
) -> Option<PullRequestCheckIndicator> {
    if summary.failed > 0 {
        Some(PullRequestCheckIndicator::Failed)
    } else if summary.pending > 0 {
        Some(PullRequestCheckIndicator::Pending)
    } else if summary.total > 0 {
        Some(PullRequestCheckIndicator::Passed)
    } else {
        None
    }
}

pub(in crate::workspace::render) fn render_check_indicator(
    indicator: PullRequestCheckIndicator,
) -> impl IntoElement {
    let (icon, tone, tooltip) = match indicator {
        PullRequestCheckIndicator::Failed => (Octicon::XCircle, Tone::Danger, "CI failed"),
        PullRequestCheckIndicator::Pending => (Octicon::Clock, Tone::Warning, "CI pending"),
        PullRequestCheckIndicator::Passed => (Octicon::Check, Tone::Neutral, "CI passed"),
    };

    render_status_indicator("pr-ci-status", icon, tone, tooltip)
}

fn pull_request_status_pill(pr: &PullRequest) -> Option<(&'static str, Tone)> {
    match pr.state {
        PullRequestState::Open
            if !pr.is_draft && pr.review_decision == Some(ReviewDecision::Approved) =>
        {
            Some(("Approved", Tone::Success))
        }
        PullRequestState::Open => None,
        PullRequestState::Closed => Some(("Closed", Tone::Neutral)),
        PullRequestState::Merged => Some(("Merged", Tone::Success)),
    }
}

fn render_unresolved_threads(count: usize) -> impl IntoElement {
    let tooltip: SharedString = if count == 1 {
        "1 unresolved thread".into()
    } else {
        format!("{count} unresolved threads").into()
    };

    div()
        .id("pr-unresolved-threads")
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .text_color(color::text_muted())
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .child(Icon::new(Octicon::CommentDiscussion).xsmall())
        .child(count.to_string())
}

fn pull_request_state_color(pr: &PullRequest) -> gpui::Rgba {
    match pr.state {
        PullRequestState::Open if pr.is_draft => color::text_muted(),
        PullRequestState::Open => color::success(),
        PullRequestState::Merged => color::accent(),
        PullRequestState::Closed => color::danger(),
    }
}

fn pull_request_group_color(group: PullRequestInboxGroup) -> gpui::Rgba {
    match group {
        PullRequestInboxGroup::NeedsYourReview => color::warning(),
        PullRequestInboxGroup::NeedsAttention | PullRequestInboxGroup::FailingChecks => {
            color::danger()
        }
        PullRequestInboxGroup::ReadyToMerge => color::success(),
        PullRequestInboxGroup::YourPullRequests
        | PullRequestInboxGroup::InReview
        | PullRequestInboxGroup::Merged => color::accent(),
        PullRequestInboxGroup::EverythingElse
        | PullRequestInboxGroup::Drafts
        | PullRequestInboxGroup::Closed => color::text_muted(),
    }
}

pub(super) fn render_pull_request_group_row(
    group: PullRequestInboxGroup,
    count: usize,
) -> AnyElement {
    div()
        .h(layout::scaled(layout::PULL_REQUEST_ROW_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .px_5()
        .bg(color::elevated_background())
        .border_b_1()
        .border_color(color::border_subtle())
        .child(
            div()
                .size(px(8.))
                .rounded_full()
                .bg(pull_request_group_color(group)),
        )
        .child(
            div()
                .text_sm()
                .font_medium()
                .text_color(color::text_primary())
                .child(group.label()),
        )
        .child(
            div()
                .text_sm()
                .text_color(color::text_muted())
                .child(count.to_string()),
        )
        .into_any_element()
}

pub(super) fn render_pull_request_row(
    index: usize,
    pr: &PullRequest,
    selected: bool,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let signal = pull_request_row_signal(pr);
    let is_draft = pr.is_draft;
    let is_open_draft = pr.state == PullRequestState::Open && is_draft;
    let state_icon = if is_open_draft {
        Octicon::GitPullRequestDraft
    } else {
        Octicon::GitPullRequest
    };
    let check_indicator = pull_request_check_indicator(pr.checks_summary);
    let unresolved_threads = (pr.state == PullRequestState::Open && pr.unresolved_threads > 0)
        .then_some(pr.unresolved_threads);
    let date_label = pr
        .created_at
        .as_ref()
        .or(pr.updated_at.as_ref())
        .map(|time| month_day_label(*time));
    let view = cx.weak_entity();

    div()
        .id(("pr-row", index))
        .h(layout::scaled(layout::PULL_REQUEST_ROW_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_3()
        .px_5()
        .overflow_hidden()
        .text_sm()
        .border_b_1()
        .border_color(color::border_subtle())
        .when(selected, |element| element.bg(color::row_selected_active()))
        .hover(move |style| {
            if selected {
                style
            } else {
                style.bg(color::row_hover())
            }
        })
        .on_click(cx.listener(move |view, _, _, cx| {
            view.open_pull_request(index, cx);
        }))
        .child(
            div()
                .flex_none()
                .w(px(44.))
                .text_xs()
                .text_color(color::text_muted())
                .font_family(cx.theme().mono_font_family.clone())
                .child(format!("#{}", pr.number)),
        )
        .child(
            div()
                .id("pr-state")
                .flex_none()
                .flex()
                .when(is_open_draft, |element| {
                    element.tooltip(|window, cx| Tooltip::new("Draft").build(window, cx))
                })
                .child(
                    Icon::new(state_icon)
                        .xsmall()
                        .text_color(pull_request_state_color(pr)),
                ),
        )
        .when_some(pr.stack.as_ref(), |element, membership| {
            let position = format!("{}/{}", membership.position, membership.size);
            let tooltip: SharedString = format!(
                "Stack #{} · {} of {}",
                membership.number, membership.position, membership.size
            )
            .into();
            element.child(
                div()
                    .id("pr-stack-membership")
                    .debug_selector(|| format!("pr-stack-membership-{}", pr.number))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child(Icon::new(Octicon::Stack).xsmall())
                    .child(position)
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)),
            )
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(color::text_primary())
                .when(is_draft, |element| {
                    element.opacity(opacity::DEEMPHASIZED_ITEM)
                })
                .child(pr.title.clone()),
        )
        .when_some(pull_request_status_pill(pr), |element, (label, tone)| {
            element.child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(tone_colors(tone).text)
                    .child(label),
            )
        })
        .when_some(signal, |element, signal| {
            element.child(render_row_signal(signal))
        })
        .child(
            div()
                .flex_none()
                .max_w(px(220.))
                .truncate()
                .px_2()
                .rounded_full()
                .border_1()
                .border_color(color::border())
                .text_xs()
                .text_color(color::text_muted())
                .font_family(cx.theme().mono_font_family.clone())
                .child(pr.head_ref.clone()),
        )
        .child(
            div()
                .flex_none()
                .w(px(36.))
                .when_some(unresolved_threads, |element, count| {
                    element.child(render_unresolved_threads(count))
                }),
        )
        .child(
            div()
                .flex_none()
                .w(px(16.))
                .when_some(check_indicator, |element, indicator| {
                    element.child(render_check_indicator(indicator))
                }),
        )
        .child(render_avatar(
            &pr.author,
            pr.author_avatar_url.as_deref(),
            20.,
        ))
        .child(
            div()
                .flex_none()
                .w(px(48.))
                .flex()
                .justify_end()
                .text_xs()
                .text_color(color::text_muted())
                .children(date_label),
        )
        .context_menu(move |menu, _, _| {
            let context = "failed to run pull request context menu item";
            let open_view = view.clone();
            let link_view = view.clone();
            let branch_view = view.clone();
            let checkout_view = view.clone();
            menu.item(
                PopupMenuItem::new("Open in Browser").on_click(move |_, _, cx| {
                    open_view.update_or_log(cx, context, |view, cx| {
                        view.open_pull_request_at(index, cx)
                    });
                }),
            )
            .item(PopupMenuItem::new("Copy Link").on_click(move |_, _, cx| {
                link_view.update_or_log(cx, context, |view, cx| {
                    view.copy_pull_request_link_at(index, cx)
                });
            }))
            .item(
                PopupMenuItem::new("Copy Branch Name").on_click(move |_, _, cx| {
                    branch_view.update_or_log(cx, context, |view, cx| {
                        view.copy_pull_request_branch_at(index, cx)
                    });
                }),
            )
            .separator()
            .item(
                PopupMenuItem::new("Check Out Locally").on_click(move |_, window, cx| {
                    checkout_view.update_or_log(cx, context, |view, cx| {
                        view.checkout_pull_request_at(index, window, cx)
                    });
                }),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_indicator_prioritizes_failure_then_pending_without_inventing_missing_status() {
        for (summary, expected) in [
            (ChecksSummary::default(), None),
            (
                ChecksSummary {
                    total: 1,
                    passed: 1,
                    ..Default::default()
                },
                Some(PullRequestCheckIndicator::Passed),
            ),
            (
                ChecksSummary {
                    total: 2,
                    passed: 1,
                    pending: 1,
                    ..Default::default()
                },
                Some(PullRequestCheckIndicator::Pending),
            ),
            (
                ChecksSummary {
                    total: 3,
                    passed: 1,
                    pending: 1,
                    failed: 1,
                    ..Default::default()
                },
                Some(PullRequestCheckIndicator::Failed),
            ),
        ] {
            assert_eq!(pull_request_check_indicator(summary), expected);
        }
    }

    fn pull_request_with(state: PullRequestState) -> PullRequest {
        let mut pull_request = crate::test_fixtures::pull_request();
        pull_request.state = state;
        pull_request
    }

    #[test]
    fn open_pull_request_rows_do_not_show_state_pill() {
        assert_eq!(
            pull_request_status_pill(&pull_request_with(PullRequestState::Open)),
            None
        );
    }

    #[test]
    fn open_pull_request_rows_show_approval_only_when_ready_for_review() {
        let mut pull_request = pull_request_with(PullRequestState::Open);
        pull_request.review_decision = Some(ReviewDecision::Approved);
        assert_eq!(
            pull_request_status_pill(&pull_request),
            Some(("Approved", Tone::Success))
        );

        pull_request.is_draft = true;
        assert_eq!(pull_request_status_pill(&pull_request), None);
    }

    #[test]
    fn closed_pull_request_rows_show_closed_state_pill() {
        assert_eq!(
            pull_request_status_pill(&pull_request_with(PullRequestState::Closed)),
            Some(("Closed", Tone::Neutral))
        );
    }

    #[test]
    fn merged_pull_request_rows_show_merged_state_pill() {
        assert_eq!(
            pull_request_status_pill(&pull_request_with(PullRequestState::Merged)),
            Some(("Merged", Tone::Success))
        );
    }
}
