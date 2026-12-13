use crate::gpui_component::{
    Disableable, Icon, Sizable, StyledExt, ThemeStyled,
    button::{Button, ButtonVariants},
    list::ListItem,
    popover::Popover,
    spinner::Spinner,
    tooltip::Tooltip,
};
use crate::pull_request_detail::DetailOverlay;

use gpui::{
    AnyElement, Context, IntoElement, Rgba, ScrollStrategy, WeakEntity, div, prelude::*, px,
    uniform_list,
};
use harbor_domain::{
    MergeQueueState, PullRequest, PullRequestStack, PullRequestStackMembership, PullRequestState,
    StackMemberStatus, StackMergeBlocker, StackMergeOutcome, pull_request_signals::merge_blocker,
    stack_member_status,
};

use super::header::{header_chip, render_merge_status};
use crate::{
    async_updates::SessionUpdateExt,
    icons::Octicon,
    pull_request_detail::{PullRequestActionKind, PullRequestDetailView},
    visual::{color, layout},
    widgets::inline_code_text,
};

const STACK_ROW_HEIGHT: f32 = 38.;

impl PullRequestDetailView {
    pub(super) fn render_stack_merge_control(
        &self,
        overview_loading: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.stack_merge_outcome() {
            Some(StackMergeOutcome::Enqueued) => {
                return self.render_queued_merge_control(
                    "GitHub will merge this stack through the merge queue",
                    cx,
                );
            }
            Some(StackMergeOutcome::Merged) => {
                return render_merge_status(
                    "Merged",
                    Octicon::Check,
                    "This stack was merged".into(),
                )
                .into_any_element();
            }
            None => {}
        }

        let detail = &self.selected.detail;
        if !detail.stack_load.is_finished() {
            return render_merge_status(
                "Checking stack status…",
                Octicon::Clock,
                "Loading the stack's merge requirements from GitHub".into(),
            )
            .into_any_element();
        }
        let action_running = self.action_runtime.pull_request_action_running();
        let merge_running =
            self.action_runtime.pull_request_action_kind() == Some(PullRequestActionKind::Merge);
        let stack = detail.stack.as_deref();
        let blocker = stack.and_then(PullRequestStack::merge_blocker);
        let count = stack.map_or(0, PullRequestStack::open_count);
        let (action, action_tooltip) = if stack.is_some_and(PullRequestStack::uses_merge_queue) {
            ("Queue stack", "Add the stack to the merge queue")
        } else {
            (
                "Squash and merge stack",
                "Squash and merge the stack from the bottom up",
            )
        };
        let label = if count > 0 {
            let unit = if count == 1 { "PR" } else { "PRs" };
            format!("{action} ({count} {unit})")
        } else {
            "Merge stack".into()
        };
        let blocked = blocker.is_some() || detail.stack_load.error().is_some();
        let tooltip = if let Some(error) = detail.stack_load.error() {
            format!("Couldn't load the stack. Open the stack to retry. {error}")
        } else if overview_loading {
            "Loading overview…".into()
        } else {
            blocker.unwrap_or_else(|| action_tooltip.into())
        };
        Button::new("merge-pull-request-stack")
            .debug_selector(|| "merge-pull-request-stack".to_string())
            .label(label)
            .small()
            .primary()
            .when(blocked && !action_running, |button| {
                button.icon(Octicon::Alert)
            })
            .disabled(overview_loading || action_running || blocked)
            .loading(merge_running)
            .tooltip(tooltip)
            .on_click(cx.listener(|view, _, _, cx| view.run_stack_merge(cx)))
            .into_any_element()
    }

    pub(super) fn render_stack_badge(
        &self,
        pull_request: &PullRequest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(membership) = pull_request.stack.as_ref() else {
            return div().into_any_element();
        };
        let view = cx.entity().downgrade();
        Popover::new("pull-request-stack-popover")
            .appearance(false)
            .anchor(gpui::Anchor::TopLeft)
            .open(self.is_overlay_open(DetailOverlay::Stack))
            .on_open_change({
                let view = view.clone();
                move |open, _, cx| {
                    view.update_or_log(cx, "failed to open pull request stack", |view, cx| {
                        view.set_overlay_open(DetailOverlay::Stack, *open, cx);
                        if *open {
                            view.reveal_selected_stack_pull_request(ScrollStrategy::Center);
                            if view.selected.detail.stack.is_none() {
                                view.load_selected_pull_request_stack(cx);
                            }
                        }
                        cx.notify();
                    });
                }
            })
            .trigger(
                header_chip(Button::new("pull-request-stack-badge").ghost().small())
                    .debug_selector(|| "pull-request-stack-badge".to_string())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_sm()
                            .text_color(color::text_secondary())
                            .child(
                                Icon::new(Octicon::Stack)
                                    .xsmall()
                                    .text_color(color::accent()),
                            )
                            .child(format!("{} of {}", membership.position, membership.size))
                            .child(
                                Icon::new(Octicon::ChevronDown)
                                    .with_size(px(10.))
                                    .text_color(color::text_muted()),
                            ),
                    )
                    .accessibility_label(format!(
                        "Stack #{}, pull request {} of {}",
                        membership.number, membership.position, membership.size
                    ))
                    .tooltip(format!(
                        "Stack #{} · {} of {}",
                        membership.number, membership.position, membership.size
                    )),
            )
            .content(move |_, window, cx| {
                let viewport_size = window.viewport_size();
                view.update_or_log(cx, "failed to render pull request stack", |view, cx| {
                    view.render_stack_content(viewport_size, cx)
                })
                .unwrap_or_else(|| div().into_any_element())
            })
            .into_any_element()
    }

    fn render_stack_content(
        &self,
        viewport_size: gpui::Size<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(pull_request) = self.selected_pull_request() else {
            return div().into_any_element();
        };
        let Some(membership) = pull_request.stack.as_ref() else {
            return div().into_any_element();
        };
        let width = (viewport_size.width - px(24.)).clamp(px(0.), px(520.));
        let max_height = (viewport_size.height - px(210.)).clamp(px(76.), px(342.));
        let stack = self.selected.detail.stack.as_ref();
        let selected_number = pull_request.number;
        let position = stack.and_then(|stack| {
            stack
                .pull_requests
                .iter()
                .position(|member| member.number == selected_number)
                .map(|index| (index + 1, stack.pull_requests.len()))
        });
        let content = div()
            .debug_selector(|| "pull-request-stack-content".to_string())
            .w(width)
            .min_w_0()
            .flex()
            .flex_col()
            .popover_style(cx)
            .text_sm()
            .text_color(color::text_primary())
            .bg(color::elevated_background())
            .border_color(color::border_strong())
            .rounded_lg()
            .overflow_hidden()
            .child(self.render_stack_header(membership, position, cx));
        if let Some(error) = self.selected.detail.stack_load.error() {
            return content
                .child(
                    div()
                        .p_3()
                        .text_sm()
                        .text_color(color::danger())
                        .child(error.to_string()),
                )
                .child(
                    Button::new("retry-stack")
                        .label("Retry")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.load_selected_pull_request_stack(cx);
                            cx.notify();
                        })),
                )
                .into_any_element();
        }
        let Some(stack) = stack else {
            return content
                .child(
                    div()
                        .p_3()
                        .text_sm()
                        .text_color(color::text_muted())
                        .child("Loading stack…"),
                )
                .into_any_element();
        };
        let rows_stack = stack.clone();
        let row_count = stack.pull_requests.len();
        let view = cx.entity().downgrade();
        content
            .child(
                uniform_list("stack-pull-requests", row_count, move |range, _, _| {
                    range
                        .filter_map(|index| {
                            row_count
                                .checked_sub(index + 1)
                                .and_then(|index| rows_stack.pull_requests.get(index))
                                .map(|pull_request| (index, pull_request))
                        })
                        .map(|(index, pull_request)| {
                            render_stack_row(
                                pull_request,
                                pull_request.number == selected_number,
                                index > 0,
                                view.clone(),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .h(px(row_count as f32 * STACK_ROW_HEIGHT).min(max_height))
                .track_scroll(&self.selected.detail.stack_scroll)
                .w_full(),
            )
            .child(self.render_stack_footer(stack, cx))
            .into_any_element()
    }

    fn render_stack_header(
        &self,
        membership: &PullRequestStackMembership,
        position: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (current, total) = position.unwrap_or((membership.position, membership.size));
        div()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .border_b_1()
            .border_color(color::border())
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .truncate()
                            .font_medium()
                            .child(format!("Stack #{}", membership.number)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(format!("{current} of {total}")),
                    )
                    .when(
                        position.is_some() && self.selected.detail.stack_load.is_loading(),
                        |header| {
                            header.child(Spinner::new().xsmall().color(color::text_muted().into()))
                        },
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .children(
                        [
                            (
                                "stack-navigate-up",
                                "Open PR above",
                                "Open PR above (⇧ K)",
                                Octicon::ChevronUp,
                                true,
                                current < total,
                            ),
                            (
                                "stack-navigate-down",
                                "Open PR below",
                                "Open PR below (⇧ J)",
                                Octicon::ChevronDown,
                                false,
                                current > 1,
                            ),
                        ]
                        .map(
                            |(id, label, tooltip, icon, up, available)| {
                                Button::new(id)
                                    .accessibility_label(label)
                                    .tooltip(tooltip)
                                    .icon(icon)
                                    .xsmall()
                                    .compact()
                                    .ghost()
                                    .disabled(position.is_none() || !available)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.select_adjacent_stack_pull_request(up, cx)
                                    }))
                            },
                        ),
                    )
                    .child(
                        Button::new("close-pull-request-stack")
                            .accessibility_label("Close stack")
                            .icon(Octicon::X)
                            .xsmall()
                            .compact()
                            .ghost()
                            .tooltip("Close stack")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.close_overlay(DetailOverlay::Stack);
                                cx.notify();
                            })),
                    ),
            )
    }

    fn render_stack_footer(
        &self,
        stack: &PullRequestStack,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let blocker = if self.stack_merge_outcome().is_none() {
            stack.merge_blocker_details()
        } else {
            None
        };
        div()
            .border_t_1()
            .border_color(color::border())
            .when_some(blocker, |element, blocker| {
                element.child(self.render_stack_blocker(blocker, cx))
            })
            .child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(Octicon::GitBranch)
                            .xsmall()
                            .flex_none()
                            .text_color(color::text_muted()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child("Base"),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(color::text_secondary())
                            .child(stack.base_ref.clone()),
                    ),
            )
    }

    fn render_stack_blocker(
        &self,
        blocker: StackMergeBlocker<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(color::warning())
            .child(
                Icon::new(Octicon::Alert)
                    .xsmall()
                    .flex_none()
                    .text_color(color::warning()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(blocker.message.clone()),
            );
        let row = if let Some(pull_request) = blocker.pull_request {
            let number = pull_request.number;
            Button::new("stack-blocker")
                .w_full()
                .xsmall()
                .ghost()
                .accessibility_label(format!("{} · Open PR #{number}", blocker.message))
                .tooltip(blocker.message)
                .child(
                    label.child(
                        Icon::new(Octicon::ChevronRight)
                            .xsmall()
                            .flex_none()
                            .text_color(color::text_muted()),
                    ),
                )
                .on_click(cx.listener(move |view, _, _, cx| view.select_stack_member(number, cx)))
                .into_any_element()
        } else {
            label.px_2().py_1().into_any_element()
        };
        div().px_3().pt_2().child(row)
    }
}

fn stack_row_status(pull_request: &PullRequest) -> (&'static str, Octicon, Rgba) {
    let status = stack_member_status(pull_request);
    let (icon, tone) = match status {
        StackMemberStatus::Merged => (Octicon::Check, color::accent()),
        StackMemberStatus::Closed => (Octicon::X, color::text_muted()),
        StackMemberStatus::Queued => (Octicon::Clock, color::accent()),
        StackMemberStatus::MergeConflict => (Octicon::Alert, color::danger()),
        StackMemberStatus::Draft => (Octicon::GitPullRequestDraft, color::text_muted()),
        StackMemberStatus::BehindBase => (Octicon::Sync, color::warning()),
        StackMemberStatus::Ready => (Octicon::Check, color::text_muted()),
        StackMemberStatus::ChecksFailed => (Octicon::XCircle, color::danger()),
        StackMemberStatus::ChecksPending => (Octicon::Clock, color::warning()),
        StackMemberStatus::ChangesRequested | StackMemberStatus::OpenThreads => {
            (Octicon::CommentDiscussion, color::warning())
        }
        StackMemberStatus::ReviewRequired => (Octicon::Eye, color::warning()),
        StackMemberStatus::StatusPending => (Octicon::Clock, color::text_muted()),
        StackMemberStatus::Blocked => (Octicon::Alert, color::warning()),
    };
    (status.label(), icon, tone)
}

fn render_stack_row(
    pull_request: &PullRequest,
    selected: bool,
    has_above: bool,
    view: WeakEntity<PullRequestDetailView>,
) -> AnyElement {
    let (status, icon, tone) = stack_row_status(pull_request);
    let member_number = pull_request.number;
    let title_tooltip = format!("{}\n{}", pull_request.title, pull_request.head_ref);
    let status_tooltip = if pull_request.state != PullRequestState::Open {
        status.to_string()
    } else if pull_request.merge_capabilities.queue_state == MergeQueueState::Queued {
        "In the merge queue".to_string()
    } else {
        merge_blocker(pull_request).map_or_else(
            || status.to_string(),
            |blocker| blocker.message(pull_request.number),
        )
    };
    ListItem::new(("stack-pr", pull_request.number))
        .debug_selector(|| format!("stack-pr-row-{member_number}"))
        .accessibility_label(format!(
            "PR #{} · {} · {status}{}",
            member_number,
            pull_request.title,
            if selected {
                " · Current pull request"
            } else {
                ""
            }
        ))
        .confirmed(selected)
        .when(selected, |row| row.bg(color::row_selected_active()))
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .h(px(STACK_ROW_HEIGHT))
        .py_0()
        .px_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .w_full()
                .h(px(STACK_ROW_HEIGHT))
                .min_w_0()
                .overflow_hidden()
                .child(
                    div()
                        .w(px(16.))
                        .h_full()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .w(px(1.))
                                .flex_1()
                                .when(has_above, |element| element.bg(color::border_strong())),
                        )
                        .child(Icon::new(icon).xsmall().flex_none().text_color(tone))
                        .child(div().w(px(1.)).flex_1().bg(color::border_strong())),
                )
                .child(
                    div()
                        .debug_selector(|| format!("stack-pr-number-{member_number}"))
                        .min_w(layout::scaled(44.))
                        .flex_none()
                        .whitespace_nowrap()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(format!("#{member_number}")),
                )
                .child(
                    div()
                        .id("stack-pr-title")
                        .debug_selector(|| format!("stack-pr-title-{member_number}"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .when(selected, |element| element.font_medium())
                        .tooltip(move |window, cx| {
                            Tooltip::new(title_tooltip.clone()).build(window, cx)
                        })
                        .child(inline_code_text(&pull_request.title)),
                )
                .child(
                    div()
                        .id("stack-pr-status")
                        .debug_selector(|| format!("stack-pr-status-{member_number}"))
                        .flex_none()
                        .max_w(px(112.))
                        .text_align(gpui::TextAlign::Right)
                        .truncate()
                        .text_xs()
                        .text_color(tone)
                        .tooltip(move |window, cx| {
                            Tooltip::new(status_tooltip.clone()).build(window, cx)
                        })
                        .child(status),
                ),
        )
        .on_click(move |_, _, cx| {
            view.update_or_log(cx, "failed to select stack pull request", |view, cx| {
                view.select_stack_member(member_number, cx);
            });
        })
        .into_any_element()
}
