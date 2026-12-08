use crate::gpui_component::{
    ActiveTheme, Disableable, Icon, Sizable, StyledExt,
    button::{Button, ButtonVariants, DropdownButton},
    clipboard::Clipboard,
    menu::DropdownMenu,
    spinner::Spinner,
};
use gpui::{Anchor, Context, Div, IntoElement, div, prelude::*, px};
use harbor_domain::short_commit_sha;
use harbor_domain::{
    MergeMethod, PullRequest,
    pull_request_signals::{
        MergeActionPlan, MergeBypassPlacement, MergeControl, merge_action_plan, merge_readiness,
    },
};

use crate::{
    actions::{
        MergePullRequest, MergePullRequestWithMergeCommit, OpenApproveCommentDialog,
        OpenPullRequestInBrowser, OpenRequestChangesCommentDialog, PanelTab, PullRequestAction,
        PullRequestActionKind, RebasePullRequest, ToggleMergeRequirementsBypass,
    },
    icons::Octicon,
    panels::{
        PullRequestMergeQueueStatus, people::render_avatar, render_key_hint, review_action_blocker,
    },
    visual::{color, layout},
    workspace::{AppView, log_entity_update_error},
};

impl AppView {
    pub(super) fn render_pull_request_details_header(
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
                    .child(self.render_header_title(pr, cx))
                    .when(overview_loading, |element| {
                        element.child(
                            div()
                                .debug_selector(|| "pull-request-overview-loading".to_string())
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .text_color(color::text_secondary())
                                .child(Spinner::new().small())
                                .child("Loading overview…"),
                        )
                    })
                    .when(!overview_loading, |element| {
                        element.child(self.render_header_actions(pr, cx))
                    }),
            )
            .when(!overview_loading, |element| {
                element.when_some(
                    self.review_state.pending_review_cloned(),
                    |element, pending_review| {
                        element.child(self.render_pending_review_bar(pending_review, cx))
                    },
                )
            })
            .when_some(
                self.action_runtime
                    .pull_request_action_error()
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
            );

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
            .child(
                header_chip()
                    .pl_1()
                    .child(render_avatar(
                        &pr.author,
                        pr.author_avatar_url.as_deref(),
                        16.,
                    ))
                    .child(pr.author.clone()),
            )
            .when(pr.stack.is_some(), |metadata| {
                metadata.child(self.render_stack_badge(pr, cx))
            })
            .child(
                header_chip()
                    .min_w_0()
                    .font_family(mono_font.clone())
                    .child(
                        Icon::new(Octicon::GitBranch)
                            .xsmall()
                            .text_color(color::accent()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(320.))
                            .truncate()
                            .child(pr.head_ref.clone()),
                    )
                    .child(div().text_color(color::text_muted()).child("→"))
                    .child(div().flex_none().child(pr.base_ref.clone())),
            )
            .child(
                header_chip()
                    .font_family(mono_font)
                    .child(short_head_sha.clone()),
            )
            .child(render_copy_button(
                format!("copy-pr-sha-{}", pr.number),
                "Copy commit SHA",
                head_sha,
                format!("Copied commit {short_head_sha}"),
                cx,
            ));

        div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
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
                                view.status =
                                    format!("Opened PR #{pull_request_number} in browser");
                                cx.notify();
                            }))
                            .child(pr.title.clone()),
                    )
                    .child(div().flex_none().child(render_copy_button(
                        format!("copy-pr-link-{}", pr.number),
                        "Copy pull request link",
                        pull_request_link,
                        "Copied PR link".to_string(),
                        cx,
                    ))),
            )
            .child(metadata)
            .when_some(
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

    fn render_header_actions(&self, pr: &PullRequest, cx: &mut Context<Self>) -> impl IntoElement {
        let pull_request_action_running = self.action_runtime.pull_request_action_running();
        let review_action_running =
            self.action_runtime.pull_request_action_kind() == Some(PullRequestActionKind::Review);
        let review_action_blocker = review_action_blocker(pr);
        let review_action_disabled = pull_request_action_running || review_action_blocker.is_some();
        let approve_tooltip =
            review_action_blocker.unwrap_or_else(|| "Approve pull request".to_string());
        let draft_action_label = if pr.is_draft {
            "Mark ready for review"
        } else {
            "Convert to draft"
        };

        div()
            .debug_selector(|| "pull-request-header-actions".to_string())
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_2()
            .child({
                let dropdown = DropdownButton::new("review-pr")
                    .button(
                        Button::new("approve-pr-primary")
                            .accessibility_label("Approve")
                            .child(button_label_with_key("Approve", "A"))
                            .small()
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
                    .small()
                    .disabled(review_action_disabled)
                    .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                        menu.menu_with_disabled(
                            "Approve with comment...",
                            Box::new(OpenApproveCommentDialog),
                            review_action_disabled,
                        )
                        .menu_with_disabled(
                            "Request changes...",
                            Box::new(OpenRequestChangesCommentDialog),
                            review_action_disabled,
                        )
                    });

                dropdown.outline()
            })
            .when(pr.stack.is_none(), |actions| {
                actions.child(self.render_merge_controls(pr, cx))
            })
            .child(
                Button::new("pull-request-more-actions")
                    .accessibility_label("More actions")
                    .icon(Octicon::KebabHorizontal)
                    .small()
                    .ghost()
                    .tooltip("More actions")
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        menu.menu(draft_action_label, Box::new(OpenPullRequestInBrowser))
                            .menu("Close pull request", Box::new(OpenPullRequestInBrowser))
                    }),
            )
    }

    fn render_merge_controls(&self, pr: &PullRequest, cx: &mut Context<Self>) -> impl IntoElement {
        let pull_request_action_running = self.action_runtime.pull_request_action_running();
        let merge_action_running =
            self.action_runtime.pull_request_action_kind() == Some(PullRequestActionKind::Merge);
        let MergeActionPlan {
            bypass_enabled,
            control: merge_control,
            disabled: merge_action_disabled,
            tooltip: merge_tooltip,
            bypass_placement,
        } = merge_action_plan(
            pr,
            self.selected.merge_bypass_enabled,
            pull_request_action_running,
        );
        let bypass_in_merge_menu = bypass_placement == Some(MergeBypassPlacement::MergeMenu);
        // A faded button alone does not say why merging is blocked; the full reason stays in
        // its tooltip.
        let blocked_reason = (merge_action_disabled && !pull_request_action_running)
            .then(|| merge_readiness(pr).description());
        let show_merge_bypass_options = bypass_placement == Some(MergeBypassPlacement::Separate);

        let merge_control = match merge_control {
            MergeControl::QueueStatus(queue_status) => {
                render_merge_queue_status(queue_status).into_any_element()
            }
            MergeControl::MergeWhenReady => {
                let button = Button::new("merge-pr-when-ready")
                    .label("Merge when ready")
                    .small()
                    .tooltip(merge_tooltip.clone())
                    .loading(merge_action_running)
                    .disabled(merge_action_disabled)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.run_pull_request_action(PullRequestAction::MergeWhenReady, window, cx);
                    }));
                if bypass_in_merge_menu {
                    DropdownButton::new("merge-pr-when-ready")
                        .button(button)
                        .small()
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            menu.menu_with_check_and_disabled(
                                "Bypass merge requirements",
                                bypass_enabled,
                                Box::new(ToggleMergeRequirementsBypass),
                                pull_request_action_running,
                            )
                        })
                        .success()
                        .into_any_element()
                } else if merge_action_disabled {
                    button.outline().into_any_element()
                } else {
                    button.success().into_any_element()
                }
            }
            MergeControl::Merge => {
                let button = Button::new("merge-pr-primary")
                    .accessibility_label(merge_method_button_label(MergeMethod::Squash))
                    .child(button_label_with_key(
                        merge_method_button_label(MergeMethod::Squash),
                        "M",
                    ))
                    .small()
                    .tooltip(merge_tooltip)
                    .loading(merge_action_running)
                    .disabled(merge_action_disabled)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.run_pull_request_action(
                            PullRequestAction::Merge {
                                method: MergeMethod::Squash,
                                bypass_requirements: bypass_enabled,
                            },
                            window,
                            cx,
                        );
                    }));
                // The method menu has nothing usable while merging is blocked.
                if merge_action_disabled {
                    button.outline().into_any_element()
                } else {
                    DropdownButton::new("merge-pr")
                        .button(button)
                        .small()
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            let menu = menu
                                .menu_with_check_and_disabled(
                                    MergeMethod::Merge.label(),
                                    false,
                                    Box::new(MergePullRequestWithMergeCommit),
                                    merge_action_disabled,
                                )
                                .menu_with_check_and_disabled(
                                    MergeMethod::Squash.label(),
                                    true,
                                    Box::new(MergePullRequest),
                                    merge_action_disabled,
                                )
                                .menu_with_check_and_disabled(
                                    MergeMethod::Rebase.label(),
                                    false,
                                    Box::new(RebasePullRequest),
                                    merge_action_disabled,
                                );

                            if bypass_in_merge_menu {
                                menu.separator().menu_with_check_and_disabled(
                                    "Bypass merge requirements",
                                    bypass_enabled,
                                    Box::new(ToggleMergeRequirementsBypass),
                                    pull_request_action_running,
                                )
                            } else {
                                menu
                            }
                        })
                        .success()
                        .into_any_element()
                }
            }
        };

        div()
            .flex()
            .items_center()
            .gap_1()
            .children(blocked_reason.map(|reason| {
                div()
                    .mr_1()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child(reason)
            }))
            .child(merge_control)
            .when(show_merge_bypass_options, |controls| {
                controls.child(render_merge_bypass_options(
                    bypass_enabled,
                    pull_request_action_running,
                ))
            })
    }
}

fn render_merge_queue_status(status: PullRequestMergeQueueStatus) -> impl IntoElement {
    let icon = match status {
        PullRequestMergeQueueStatus::Waiting => Octicon::Clock,
        PullRequestMergeQueueStatus::Queued => Octicon::GitPullRequest,
    };
    Button::new("pull-request-merge-queue-status")
        .label("Queued")
        .icon(icon)
        .small()
        .warning()
        .outline()
        .tooltip(status.description())
}

fn render_merge_bypass_options(bypass_enabled: bool, action_running: bool) -> impl IntoElement {
    Button::new("pull-request-merge-options-trigger")
        .accessibility_label("Merge options")
        .icon(Octicon::KebabHorizontal)
        .xsmall()
        .compact()
        .ghost()
        .tooltip("Merge options")
        .disabled(action_running)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            menu.menu_with_check_and_disabled(
                "Bypass merge requirements",
                bypass_enabled,
                Box::new(ToggleMergeRequirementsBypass),
                action_running,
            )
        })
}

fn merge_method_button_label(method: MergeMethod) -> &'static str {
    match method {
        MergeMethod::Merge => "Merge",
        MergeMethod::Squash => "Squash and merge",
        MergeMethod::Rebase => "Rebase and merge",
    }
}

fn button_label_with_key(label: &'static str, key: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(label)
        .child(render_key_hint(key))
}

const HEADER_HOVER_GROUP: &str = "pull-request-details-header";

fn render_copy_button(
    id: String,
    tooltip: &'static str,
    clipboard_value: String,
    status: String,
    cx: &mut Context<AppView>,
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

fn header_chip() -> Div {
    div()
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
