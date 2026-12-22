use crate::gpui_component::{
    ActiveTheme, Icon, Sizable, StyledExt,
    menu::{ContextMenuExt, PopupMenuItem},
    tooltip::Tooltip,
};
use gpui::{
    AnyElement, App, Context, Div, IntoElement, Length, Role, SharedString, Stateful, WeakEntity,
    div, prelude::*, px,
};
use harbor_domain::{
    PullRequest, PullRequestState, ReviewDecision,
    pull_request_signals::{
        PullRequestInboxGroup, PullRequestMergeQueueStatus, PullRequestRowSignal,
        pull_request_merge_queue_status, pull_request_row_signal,
    },
};

use crate::{
    async_updates::{SessionUpdateExt, log_entity_update_error},
    date_time::month_day_label,
    icons::Octicon,
    labels::count_label,
    people::render_avatar,
    visual::{Tone, color, layout, opacity, tone_colors},
    widgets::{inline_code_text, render_check_indicator, render_status_indicator},
    workspace::{AppView, PullRequestInboxMode},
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

fn pull_request_status_pill(pr: &PullRequest) -> Option<(&'static str, Tone)> {
    match pr.state {
        PullRequestState::Open => None,
        PullRequestState::Closed => Some(("Closed", Tone::Neutral)),
        PullRequestState::Merged => Some(("Merged", Tone::Success)),
    }
}

fn render_unresolved_threads(count: usize) -> impl IntoElement {
    let tooltip = SharedString::from(count_label(
        count,
        "unresolved thread",
        "unresolved threads",
    ));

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
        PullRequestInboxGroup::NeedsYourReview | PullRequestInboxGroup::CommentsToAddress => {
            color::warning()
        }
        PullRequestInboxGroup::NeedsAttention | PullRequestInboxGroup::FailingChecks => {
            color::danger()
        }
        PullRequestInboxGroup::ReadyToMerge => color::success(),
        PullRequestInboxGroup::YourPullRequests
        | PullRequestInboxGroup::Mentions
        | PullRequestInboxGroup::Assigned
        | PullRequestInboxGroup::InReview
        | PullRequestInboxGroup::Merged => color::accent(),
        PullRequestInboxGroup::EverythingElse
        | PullRequestInboxGroup::TeamMentions
        | PullRequestInboxGroup::Drafts
        | PullRequestInboxGroup::Closed => color::text_muted(),
    }
}

/// The inbox view that lists only this All open section.
fn group_inbox_mode(group: PullRequestInboxGroup) -> Option<PullRequestInboxMode> {
    match group {
        PullRequestInboxGroup::NeedsYourReview => Some(PullRequestInboxMode::NeedsReview),
        PullRequestInboxGroup::YourPullRequests => Some(PullRequestInboxMode::Authored),
        _ => None,
    }
}

pub(super) fn render_pull_request_group_row(
    group: PullRequestInboxGroup,
    count: usize,
    view: Option<&WeakEntity<AppView>>,
) -> AnyElement {
    let row = div()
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
        );

    let (Some(view), Some(mode)) = (view, group_inbox_mode(group)) else {
        return row.into_any_element();
    };
    let view = view.clone();
    row.id(("inbox-section", group as usize))
        .cursor_pointer()
        .hover(|style| style.bg(color::row_hover()))
        .tooltip(|window, cx| Tooltip::new("Show only these").build(window, cx))
        .on_click(move |_, _, cx| {
            if let Err(error) = view.update(cx, |view, cx| {
                view.select_pull_request_inbox_mode(mode, cx);
            }) {
                log_entity_update_error("failed to open the inbox section", error);
            }
        })
        .into_any_element()
}

pub(super) struct PullRequestRowDetails {
    /// Where the pull request comes from: its branch, or its repository in a list across
    /// repositories.
    pub(super) source: String,
    /// Why the viewer was notified about it.
    pub(super) notification: Option<&'static str>,
    pub(super) time_label: Option<String>,
    /// Lines the rows up.
    pub(super) time_width: Length,
}

/// A list row without its content and behavior.
pub(super) fn inbox_row(index: usize, selected: bool) -> Stateful<Div> {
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
}

pub(super) fn render_row_number(number: Option<u64>, cx: &App) -> Div {
    div()
        .flex_none()
        .min_w(layout::scaled(44.))
        .whitespace_nowrap()
        .text_xs()
        .text_color(color::text_muted())
        .font_family(cx.theme().mono_font_family.clone())
        .children(number.map(|number| format!("#{number}")))
}

pub(super) fn render_row_source(source: String, cx: &App) -> Div {
    div()
        .flex_none()
        .max_w(px(220.))
        .truncate()
        .px_2()
        .rounded_full()
        .border_1()
        .border_color(color::border())
        // The outline alone blends into the hovered and selected row colors.
        .bg(color::panel_background())
        .text_xs()
        .text_color(color::text_muted())
        .font_family(cx.theme().mono_font_family.clone())
        .child(source)
}

pub(super) fn render_row_time(label: Option<String>, width: Length) -> Div {
    div()
        .flex_none()
        .w(width)
        .flex()
        .justify_end()
        .whitespace_nowrap()
        .text_xs()
        .text_color(color::text_muted())
        .children(label)
}

/// A pull request row without its behavior.
pub(super) fn pull_request_row(
    index: usize,
    pr: &PullRequest,
    details: PullRequestRowDetails,
    selected: bool,
    cx: &mut Context<AppView>,
) -> Stateful<Div> {
    let signal = pull_request_row_signal(pr);
    let queued_status = PullRequestMergeQueueStatus::Queued;
    let queued = pull_request_merge_queue_status(pr) == Some(queued_status);
    let is_draft = pr.is_draft;
    let is_open_draft = pr.state == PullRequestState::Open && is_draft;
    let approved = pr.state == PullRequestState::Open
        && !is_draft
        && !queued
        && pr.review_decision == Some(ReviewDecision::Approved);
    let state_icon = if queued {
        Octicon::Clock
    } else if is_open_draft {
        Octicon::GitPullRequestDraft
    } else {
        Octicon::GitPullRequest
    };
    let check_indicator = pr.checks_summary.outcome();
    let unresolved_threads = (pr.state == PullRequestState::Open && pr.unresolved_threads > 0)
        .then_some(pr.unresolved_threads);

    inbox_row(index, selected)
        .child(
            render_row_number(Some(pr.number), cx)
                .debug_selector(|| format!("pr-number-{}", pr.number)),
        )
        .child(
            div()
                .id("pr-state")
                .flex_none()
                .flex()
                .when(queued, |element| {
                    element
                        .debug_selector(|| format!("pr-queued-{}", pr.number))
                        .role(Role::Image)
                        .aria_label(queued_status.label())
                        .tooltip(move |window, cx| {
                            Tooltip::new(queued_status.label()).build(window, cx)
                        })
                })
                .when(is_open_draft && !queued, |element| {
                    element.tooltip(|window, cx| Tooltip::new("Draft").build(window, cx))
                })
                .child(Icon::new(state_icon).xsmall().text_color(if queued {
                    color::warning()
                } else {
                    pull_request_state_color(pr)
                })),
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
                .child(inline_code_text(&pr.title)),
        )
        .when_some(details.notification, |element, label| {
            element.child(
                div()
                    .debug_selector(|| format!("pr-notification-{}", pr.number))
                    .flex_none()
                    .text_xs()
                    .text_color(color::accent())
                    .child(label),
            )
        })
        .when_some(pull_request_status_pill(pr), |element, (label, tone)| {
            element.child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(tone_colors(tone).text)
                    .child(label),
            )
        })
        .when(approved, |element| {
            element.child(render_status_indicator(
                "pr-approved",
                Octicon::CheckCircle,
                Tone::Success,
                "Approved",
            ))
        })
        .when_some(signal, |element, signal| {
            element.child(render_row_signal(signal))
        })
        .child(render_row_source(details.source, cx))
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
        .child(render_row_time(details.time_label, details.time_width))
}

pub(super) fn render_pull_request_row(
    index: usize,
    pr: &PullRequest,
    selected: bool,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let view = cx.weak_entity();

    let date_label = pr.created_at.or(pr.updated_at).map(month_day_label);

    pull_request_row(
        index,
        pr,
        PullRequestRowDetails {
            source: pr.head_ref.clone(),
            notification: None,
            time_label: date_label,
            time_width: px(48.).into(),
        },
        selected,
        cx,
    )
    .on_click(cx.listener(move |view, _, _, cx| {
        view.open_pull_request(index, cx);
    }))
    .context_menu(move |menu, _, _| {
        let context = "failed to run pull request context menu item";
        let open_view = view.clone();
        let link_view = view.clone();
        let branch_view = view.clone();
        let checkout_view = view.clone();
        menu.item(
            PopupMenuItem::new("Open in Browser").on_click(move |_, _, cx| {
                open_view
                    .update_or_log(cx, context, |view, cx| view.open_pull_request_at(index, cx));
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

    fn pull_request_with(state: PullRequestState) -> PullRequest {
        let mut pull_request = crate::test_fixtures::pull_request();
        pull_request.state = state;
        pull_request
    }

    #[test]
    fn open_pull_request_rows_do_not_show_state_pill() {
        let mut pull_request = pull_request_with(PullRequestState::Open);
        assert_eq!(pull_request_status_pill(&pull_request), None);
        pull_request.review_decision = Some(ReviewDecision::Approved);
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
