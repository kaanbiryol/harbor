use crate::gpui_component::{
    ActiveTheme, Disableable, Icon, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    clipboard::Clipboard,
    menu::{DropdownMenu, PopupMenuItem},
    tooltip::Tooltip,
};
use std::time::Duration;

use gpui::{
    Anchor, AnyElement, ClipboardItem, Context, Div, IntoElement, SharedString, Stateful, Task,
    div, prelude::*, px,
};
use harbor_domain::short_commit_sha;
use harbor_domain::{
    MergeMethod, MergeQueueState, PullRequest, PullRequestState,
    pull_request_signals::{
        MergeActionPlan, MergeControl, PullRequestMergeQueueStatus, merge_action_plan,
        review_action_blocker,
    },
};

use crate::{
    actions::{
        MergePullRequestWithMergeCommit, OpenApproveCommentDialog, OpenPullRequestInBrowser,
        OpenRequestChangesCommentDialog, PanelTab, RebasePullRequest,
        ToggleMergeRequirementsBypass,
    },
    async_updates::{SessionUpdateExt, log_entity_update_error},
    icons::Octicon,
    people::{link_to_profile, render_avatar},
    pull_request_detail::{
        PullRequestAction, PullRequestActionKind, PullRequestDetailView,
        panels::merge_blocker_summary,
    },
    visual::{color, layout},
    widgets::{inline_code_text, palette_overlay::render_key_hint},
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn render_pull_request_details_header(
        &self,
        pr: &PullRequest,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let overview_loading =
            self.active_tab == PanelTab::Overview && !self.overview_state.is_ready();
        let header_content = div()
            .group(HEADER_HOVER_GROUP)
            .px_5()
            .pt_5()
            .pb_2()
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .when(pr.stack.is_some(), |row| row.flex_wrap())
                    .child(self.render_header_title(pr, cx))
                    .child(self.render_header_actions(pr, overview_loading, cx)),
            )
            .child(self.render_header_metadata(pr, cx))
            .when(!overview_loading, |element| {
                element.when_some(
                    self.selected.reviews.pending_review_cloned(),
                    |element, pending_review| {
                        element.child(self.render_pending_review_bar(pending_review, cx))
                    },
                )
            });

        div()
            .debug_selector(|| "pull-request-workspace-header".to_string())
            .flex_none()
            .border_b_1()
            .border_color(color::border())
            .bg(color::panel_background())
            .child(header_content)
            .child(self.render_panel_tabs(!overview_loading, cx))
    }

    fn render_header_title(&self, pr: &PullRequest, cx: &mut Context<Self>) -> impl IntoElement {
        let pull_request_url = pr.url.clone();
        let pull_request_link = pr.url.clone();
        let pull_request_number = pr.number;

        div()
            .flex_1()
            .min_w_0()
            .when(pr.stack.is_some(), |title| title.min_w(px(140.)))
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id(("pull-request-title-link", pr.number))
                    .min_w_0()
                    .flex_initial()
                    .truncate()
                    .text_size(layout::scaled(layout::PULL_REQUEST_TITLE_FONT_SIZE))
                    .font_semibold()
                    .text_color(color::text_primary())
                    .cursor_pointer()
                    .hover(|element| element.text_color(color::accent_hover()))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        cx.open_url(&pull_request_url);
                        view.set_status(format!("Opened PR #{pull_request_number} in browser"), cx);
                        cx.notify();
                    }))
                    .child(inline_code_text(&pr.title)),
            )
            .child(div().flex_none().child(render_copy_button(
                format!("copy-pr-link-{}", pr.number),
                "Copy pull request link",
                pull_request_link,
                "Copied PR link".to_string(),
                cx,
            )))
    }

    fn render_header_metadata(&self, pr: &PullRequest, cx: &mut Context<Self>) -> impl IntoElement {
        let head_sha = pr.head_sha.clone();
        let short_head_sha = short_commit_sha(&head_sha).to_string();
        let mono_font = cx.theme().mono_font_family.clone();

        let metadata = div()
            .debug_selector(|| "pull-request-header-metadata".to_string())
            .flex()
            .pt_2()
            .flex_wrap()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(link_to_profile(
                header_chip(div().id("pull-request-author-chip"))
                    .debug_selector(|| "pull-request-author-chip".to_string())
                    .pl_1()
                    .hover(|chip| {
                        chip.border_color(color::border_strong())
                            .text_color(color::text_primary())
                    })
                    .child(render_avatar(
                        &pr.author,
                        pr.author_avatar_url.as_deref(),
                        16.,
                    ))
                    .child(pr.author.clone()),
                &pr.author,
            ))
            .when(pr.stack.is_some(), |metadata| {
                metadata.child(self.render_stack_badge(pr, cx))
            })
            .child(
                self.render_copyable_chip(
                    HeaderCopyTarget::Branch,
                    pr.head_ref.clone(),
                    format!("Copied branch {}", pr.head_ref),
                    cx,
                )
                .debug_selector(|| "pull-request-branch-chip".to_string())
                .min_w_0()
                .max_w_full()
                .flex_shrink(1.)
                .font_family(mono_font.clone())
                .child(self.render_copy_chip_icon(HeaderCopyTarget::Branch))
                .child(render_branch_ref("pull-request-head-ref", &pr.head_ref, 18))
                .child(div().flex_none().text_color(color::text_muted()).child("→"))
                .child(
                    render_branch_ref("pull-request-base-ref", &pr.base_ref, 15)
                        .text_color(color::text_muted()),
                ),
            )
            .child(
                self.render_copyable_chip(
                    HeaderCopyTarget::Commit,
                    head_sha,
                    format!("Copied commit {short_head_sha}"),
                    cx,
                )
                .debug_selector(|| "pull-request-commit-chip".to_string())
                .font_family(mono_font)
                .child(self.render_copy_chip_icon(HeaderCopyTarget::Commit))
                .child(short_head_sha),
            );
        div().child(metadata).when_some(
            self.selected
                .detail
                .details_load
                .error()
                .map(str::to_string),
            |element, error| {
                element.child(
                    div()
                        .pt_2()
                        .text_xs()
                        .text_color(color::danger())
                        .child(error),
                )
            },
        )
    }

    fn render_header_actions(
        &self,
        pr: &PullRequest,
        overview_loading: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pull_request_action_running = self.action_runtime.pull_request_action_running();
        let review_action_running =
            self.action_runtime.pull_request_action_kind() == Some(PullRequestActionKind::Review);
        let review_action_blocker = review_action_blocker(pr);
        let review_action_disabled =
            overview_loading || pull_request_action_running || review_action_blocker.is_some();
        let approve_tooltip = review_action_blocker.unwrap_or_else(|| {
            if overview_loading {
                "Loading overview…".to_string()
            } else {
                "Approve pull request. Press A to open the approval dialog.".to_string()
            }
        });
        let merge_plan = pr.stack.is_none().then(|| {
            merge_action_plan(
                pr,
                self.selected.merge_bypass_enabled,
                pull_request_action_running,
            )
        });
        let merge_control = if pr.state == PullRequestState::Open && pr.is_draft {
            let metadata_available = !pr.node_id.is_empty();
            Button::new("mark-ready-for-review")
                .label("Ready for review")
                .small()
                .primary()
                .disabled(pull_request_action_running || !metadata_available)
                .loading(
                    self.action_runtime.pull_request_action_kind()
                        == Some(PullRequestActionKind::SetDraft),
                )
                .tooltip(if metadata_available {
                    "Mark this pull request as ready for review"
                } else {
                    "Waiting for pull request metadata from GitHub"
                })
                .on_click(cx.listener(|view, _, window, cx| {
                    view.run_pull_request_action(
                        PullRequestAction::SetDraft { is_draft: false },
                        window,
                        cx,
                    );
                }))
                .into_any_element()
        } else if let Some(plan) = &merge_plan {
            self.render_merge_control(pr, plan, overview_loading, cx)
        } else {
            self.render_stack_merge_control(overview_loading, cx)
        };
        let queue_removal = self.merge_queue_removal_item_builder(cx);
        let convert_to_draft = (pr.state == PullRequestState::Open && !pr.is_draft)
            .then(|| self.selected_pull_request_detail_key())
            .flatten();
        let draft_action_disabled = pull_request_action_running || pr.node_id.is_empty();
        let detail_view = cx.entity().downgrade();
        div()
            .debug_selector(|| "pull-request-header-actions".to_string())
            .flex_none()
            .max_w_full()
            .ml_auto()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_2()
            .child(
                Button::new("approve-pr-primary")
                    .label("Approve")
                    .child(
                        render_key_hint("A").debug_selector(|| "approve-pr-shortcut".to_string()),
                    )
                    .small()
                    .outline()
                    .tooltip(approve_tooltip)
                    .loading(review_action_running)
                    .disabled(review_action_disabled)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.run_pull_request_action(
                            PullRequestAction::Approve { body: None },
                            window,
                            cx,
                        );
                    })),
            )
            .child(merge_control)
            .child(
                Button::new("pull-request-more-actions")
                    .accessibility_label("More actions")
                    .icon(Octicon::KebabHorizontal)
                    .small()
                    .compact()
                    .ghost()
                    .tooltip("More actions")
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let mut menu = menu
                            .menu_with_disabled(
                                "Approve with comment…",
                                Box::new(OpenApproveCommentDialog),
                                review_action_disabled,
                            )
                            .menu_with_disabled(
                                "Request changes…",
                                Box::new(OpenRequestChangesCommentDialog),
                                review_action_disabled,
                            );

                        if let Some(plan) = &merge_plan {
                            let show_merge_methods =
                                plan.control == MergeControl::Merge && !plan.disabled;
                            if show_merge_methods || plan.show_bypass {
                                menu = menu.separator();
                            }
                            if show_merge_methods {
                                menu = menu
                                    .menu_with_disabled(
                                        MergeMethod::Merge.label(),
                                        Box::new(MergePullRequestWithMergeCommit),
                                        overview_loading,
                                    )
                                    .menu_with_disabled(
                                        MergeMethod::Rebase.label(),
                                        Box::new(RebasePullRequest),
                                        overview_loading,
                                    );
                            }
                            if plan.show_bypass {
                                menu = menu.menu_with_check_and_disabled(
                                    "Bypass merge requirements",
                                    plan.bypass_enabled,
                                    Box::new(ToggleMergeRequirementsBypass),
                                    overview_loading || pull_request_action_running,
                                );
                            }
                        }

                        if let Some(build_item) = &queue_removal {
                            menu = menu.separator().item(build_item());
                        }

                        if let Some(detail_key) = convert_to_draft.clone() {
                            let view = detail_view.clone();
                            menu = menu.separator().item(
                                PopupMenuItem::new("Convert to draft")
                                    .disabled(draft_action_disabled)
                                    .on_click(move |_, window, cx| {
                                        view.update_or_log(
                                            cx,
                                            "failed to convert pull request to draft",
                                            |view, cx| {
                                                if view.selected_pull_request_matches(&detail_key) {
                                                    view.run_pull_request_action(
                                                        PullRequestAction::SetDraft {
                                                            is_draft: true,
                                                        },
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            },
                                        );
                                    }),
                            );
                        }

                        menu.separator()
                            .menu("Open on GitHub", Box::new(OpenPullRequestInBrowser))
                    }),
            )
    }

    fn render_merge_control(
        &self,
        pr: &PullRequest,
        plan: &MergeActionPlan,
        overview_loading: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let MergeControl::QueueStatus(status) = plan.control {
            if status == PullRequestMergeQueueStatus::Queued {
                return self.render_queued_merge_control(status.description(), cx);
            }
            return render_merge_status(
                status.label(),
                Octicon::Clock,
                status.description().into(),
            )
            .into_any_element();
        }

        let action_running = self.action_runtime.pull_request_action_running();
        let blocked = plan.disabled && !action_running;
        if blocked {
            let status = match pr.state {
                PullRequestState::Merged => Some(("Merged", Octicon::Check)),
                PullRequestState::Closed => Some(("Closed", Octicon::X)),
                PullRequestState::Open
                    if pr.merge_capabilities.queue_state == MergeQueueState::Unknown
                        && !plan.bypass_enabled =>
                {
                    Some(("Checking merge status", Octicon::Clock))
                }
                PullRequestState::Open => None,
            };
            if let Some((label, icon)) = status {
                return render_merge_status(label, icon, plan.tooltip.clone().into())
                    .into_any_element();
            }
        }

        let merge_action_running =
            self.action_runtime.pull_request_action_kind() == Some(PullRequestActionKind::Merge);
        let (id, label, action) = if plan.control == MergeControl::MergeWhenReady {
            (
                "merge-pr-when-ready",
                "Merge when ready",
                PullRequestAction::MergeWhenReady,
            )
        } else {
            (
                "merge-pr-primary",
                if plan.bypass_enabled {
                    "Bypass and merge"
                } else {
                    MergeMethod::Squash.label()
                },
                PullRequestAction::Merge {
                    method: MergeMethod::Squash,
                    bypass_requirements: plan.bypass_enabled,
                },
            )
        };

        Button::new(id)
            .label(label)
            .small()
            .primary()
            // A blocked merge keeps its button so it stays findable; the tooltip names what
            // still blocks it, matching the sidebar checklist.
            .when(blocked, |button| button.icon(Octicon::Alert))
            .tooltip(if overview_loading {
                "Loading overview…".to_string()
            } else if blocked {
                merge_blocker_summary(pr).unwrap_or_else(|| plan.tooltip.clone())
            } else {
                plan.tooltip.clone()
            })
            .loading(merge_action_running)
            .disabled(overview_loading || plan.disabled)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.run_pull_request_action(action.clone(), window, cx);
            }))
            .into_any_element()
    }

    pub(super) fn render_queued_merge_control(
        &self,
        tooltip: &'static str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let label = PullRequestMergeQueueStatus::Queued.label();
        let Some(build_item) = self.merge_queue_removal_item_builder(cx) else {
            return render_merge_status(label, Octicon::Clock, tooltip.into()).into_any_element();
        };

        Button::new("pull-request-merge-queue")
            .debug_selector(|| "pull-request-merge-status".to_string())
            .label(label)
            .icon(Octicon::Clock)
            .dropdown_caret(true)
            .small()
            .outline()
            .tooltip(tooltip)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| menu.item(build_item()))
            .into_any_element()
    }

    fn merge_queue_removal_item_builder(
        &self,
        cx: &Context<Self>,
    ) -> Option<impl Fn() -> PopupMenuItem + use<>> {
        self.merge_queue_removal_target()?;
        let selected = self.selected_pull_request()?;
        let detail_key = self.selected_pull_request_detail_key()?;
        let label = if selected.stack.is_some() {
            "Remove stack from queue"
        } else {
            "Remove from queue"
        };
        let disabled = self.action_runtime.pull_request_action_running()
            || self.selected.detail.stack_load.is_loading();
        let view = cx.entity().downgrade();

        Some(move || {
            let detail_key = detail_key.clone();
            let view = view.clone();
            PopupMenuItem::new(label)
                .disabled(disabled)
                .on_click(move |_, _, cx| {
                    view.update_or_log(cx, "failed to remove from merge queue", |view, cx| {
                        if view.selected_pull_request_matches(&detail_key) {
                            view.remove_from_merge_queue(cx);
                        }
                    });
                })
        })
    }
}

pub(super) fn render_merge_status(
    label: &'static str,
    icon: Octicon,
    tooltip: SharedString,
) -> impl IntoElement {
    div()
        .id("pull-request-merge-status")
        .debug_selector(|| "pull-request-merge-status".to_string())
        .flex()
        .items_center()
        .gap_1p5()
        .px_1()
        .text_sm()
        .text_color(color::text_secondary())
        .child(Icon::new(icon).xsmall().text_color(color::text_muted()))
        .child(label)
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
}

/// Header chips that copy their value when clicked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HeaderCopyTarget {
    Branch,
    Commit,
}

impl HeaderCopyTarget {
    fn group(self) -> &'static str {
        match self {
            Self::Branch => "pull-request-branch-chip",
            Self::Commit => "pull-request-commit-chip",
        }
    }

    fn icon(self) -> Octicon {
        match self {
            Self::Branch => Octicon::GitBranch,
            Self::Commit => Octicon::GitCommit,
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Self::Branch => "Copy branch name",
            Self::Commit => "Copy commit SHA",
        }
    }
}

/// Which chip was just copied, so it can show a check until the reset timer clears it.
#[derive(Default)]
pub(crate) struct HeaderCopyFeedback {
    pub(crate) copied: Option<HeaderCopyTarget>,
    reset: Option<Task<()>>,
}

const COPY_FEEDBACK_DURATION: Duration = Duration::from_millis(1500);

impl PullRequestDetailView {
    fn render_copyable_chip(
        &self,
        target: HeaderCopyTarget,
        value: String,
        status: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let tooltip = target.tooltip();
        header_chip(div())
            .id(target.group())
            .group(target.group())
            .cursor_pointer()
            .hover(|chip| {
                chip.bg(color::row_hover())
                    .border_color(color::border_strong())
            })
            .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.copy_header_value(target, value.clone(), status.clone(), cx);
            }))
    }

    /// The chip's leading icon turns into a check once copied, so the chip never changes size.
    fn render_copy_chip_icon(&self, target: HeaderCopyTarget) -> impl IntoElement {
        let (icon, color) = if self.header_copy.copied == Some(target) {
            (Octicon::Check, color::success())
        } else {
            (target.icon(), color::accent())
        };
        Icon::new(icon).xsmall().flex_none().text_color(color)
    }

    fn copy_header_value(
        &mut self,
        target: HeaderCopyTarget,
        value: String,
        status: String,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.header_copy.copied = Some(target);
        self.header_copy.reset = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPY_FEEDBACK_DURATION).await;
            this.update_or_log(cx, "failed to clear copy feedback", |view, cx| {
                view.header_copy.copied = None;
                cx.notify();
            });
        }));
        self.set_status(status, cx);
    }
}

const HEADER_HOVER_GROUP: &str = "pull-request-details-header";

fn render_copy_button(
    id: String,
    tooltip: &'static str,
    clipboard_value: String,
    status: String,
    cx: &mut Context<PullRequestDetailView>,
) -> impl IntoElement {
    let view = cx.weak_entity();

    div()
        .opacity(0.)
        .group_hover(HEADER_HOVER_GROUP, |style| style.opacity(1.))
        .child(
            Clipboard::new(id)
                .tooltip(tooltip)
                .value(clipboard_value)
                .on_copied(move |_, _, cx| {
                    if let Err(error) = view.update(cx, |view, cx| {
                        view.set_status(status.clone(), cx);
                    }) {
                        log_entity_update_error("failed to update clipboard copy status", error);
                    }
                }),
        )
}

fn render_branch_ref(
    id: &'static str,
    branch: &str,
    max_chars: usize,
) -> impl IntoElement + Styled {
    let full_name: SharedString = branch.to_owned().into();
    div()
        .id(id)
        .min_w_0()
        .max_w(layout::scaled(max_chars as f32 * 9.))
        .truncate()
        .child(abbreviated_branch_ref(branch, max_chars))
        .tooltip(move |window, cx| Tooltip::new(full_name.clone()).build(window, cx))
}

fn abbreviated_branch_ref(branch: &str, max_chars: usize) -> String {
    if branch.chars().count() <= max_chars {
        return branch.to_owned();
    }

    let name = branch.rsplit_once('/').map_or(branch, |(_, name)| name);
    let length = name.chars().count();
    if length <= max_chars {
        return name.to_owned();
    }

    let available = max_chars.saturating_sub(1);
    let suffix = available / 2;
    name.chars()
        .take(available - suffix)
        .chain(['…'])
        .chain(name.chars().skip(length - suffix))
        .collect()
}

pub(super) fn header_chip<E: Styled>(element: E) -> E {
    element
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .h(layout::scaled(24.))
        .px_2p5()
        .rounded_full()
        .border_1()
        .border_color(color::border())
        .text_sm()
        .text_color(color::text_secondary())
}

#[cfg(test)]
mod tests {
    use super::abbreviated_branch_ref;

    #[test]
    fn branch_labels_keep_short_refs_and_both_ends_of_long_refs() {
        assert_eq!(abbreviated_branch_ref("main", 18), "main");
        assert_eq!(
            abbreviated_branch_ref("feat/küçük-ödeme", 12),
            "küçük-ödeme"
        );
        assert_eq!(abbreviated_branch_ref("feat/küçük-ödeme", 10), "küçük…deme");
    }
}
