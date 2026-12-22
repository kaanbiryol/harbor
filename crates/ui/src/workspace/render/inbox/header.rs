use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
};
use gpui::{Context, IntoElement, div, prelude::*, px};
use harbor_domain::preferences::{InboxLayout, InboxSection};

use crate::{
    actions::OpenPullRequestSearch,
    icons::Octicon,
    visual::{color, layout},
    workspace::{AppView, PullRequestInboxCacheKey, PullRequestInboxMode, inbox::inbox_mode_label},
};

use super::section_options::{
    SectionChange, SectionOption, SectionOptions, move_section, render_section_options,
};

impl AppView {
    pub(super) fn pull_request_inbox_label(&self, mode: PullRequestInboxMode) -> &'static str {
        if mode == PullRequestInboxMode::Open && self.pull_request_inbox_has_hidden_sections() {
            "Inbox"
        } else {
            inbox_mode_label(mode)
        }
    }

    pub(super) fn pull_request_inbox_mode_count(
        &self,
        mode: PullRequestInboxMode,
    ) -> Option<usize> {
        let repository = self.repository_state.configured_repo()?;
        let key = PullRequestInboxCacheKey::new(repository.clone(), mode);

        if mode == self.pull_request_inbox.mode() {
            if self.has_active_pull_request_filters()
                || self.pull_request_inbox.pagination().has_open_sections()
            {
                return self.pull_request_inbox.total_count();
            }
            return self
                .account
                .inbox_cache
                .stored_count(&key)
                .or_else(|| self.pull_request_inbox.total_count())
                .or_else(|| {
                    (!self.pull_request_inbox.has_next_page())
                        .then_some(self.pull_request_inbox.rows().len())
                });
        }

        self.account.inbox_cache.snapshot_count(&key)
    }

    pub(in crate::workspace::render) fn render_pull_request_inbox_header(
        &self,
        current_mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .pl_5()
            .pr_3()
            .when(!self.has_active_pull_request_filters(), |element| {
                element.border_b_1().border_color(color::border())
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(self.render_inbox_view_chips(current_mode, cx))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("open-inbox-search")
                                    .accessibility_label("Search pull requests")
                                    .icon(Octicon::Search)
                                    .tooltip("Search pull requests (⌘P)")
                                    .ghost()
                                    .small()
                                    .compact()
                                    .disabled(self.current_repository().is_none())
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.open_pull_request_search(
                                            &OpenPullRequestSearch,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(self.render_pull_request_filters(cx))
                            .when(current_mode == PullRequestInboxMode::Open, |element| {
                                element.child(self.render_inbox_display_options(cx))
                            }),
                    ),
            )
    }

    /// The views offered as chips. Review requests and the viewer's own pull requests are
    /// All open sections, opened from their section headers, so they only get a chip while open.
    fn inbox_view_chip_modes(
        &self,
        current_mode: PullRequestInboxMode,
    ) -> impl Iterator<Item = PullRequestInboxMode> {
        PullRequestInboxMode::ALL.into_iter().filter(move |&mode| {
            mode == current_mode
                || !matches!(
                    mode,
                    PullRequestInboxMode::NeedsReview | PullRequestInboxMode::Authored
                )
        })
    }

    fn render_inbox_view_chips(
        &self,
        current_mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("pull-request-views")
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .overflow_x_scroll()
            .children(self.inbox_view_chip_modes(current_mode).map(|mode| {
                let selected = mode == current_mode;
                let label = if mode == PullRequestInboxMode::Open {
                    self.pull_request_inbox_label(mode)
                } else {
                    inbox_mode_label(mode)
                };
                div()
                    .id(("pull-request-view", mode as usize))
                    .flex_none()
                    .h(layout::scaled(24.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .rounded(px(12.))
                    .text_sm()
                    .cursor_pointer()
                    .text_color(if selected {
                        color::text_primary()
                    } else {
                        color::text_secondary()
                    })
                    .when(selected, |element| {
                        element.font_medium().bg(color::row_selected())
                    })
                    .hover(|style| style.bg(color::row_hover()))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.select_pull_request_inbox_mode(mode, cx);
                    }))
                    .child(label)
                    .children(self.pull_request_inbox_mode_count(mode).map(|count| {
                        div()
                            .font_normal()
                            .text_color(color::text_muted())
                            .child(count.to_string())
                    }))
            }))
    }

    fn render_inbox_display_options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let options_view = view.clone();

        render_section_options(
            "Inbox",
            self.preferences.loading || !self.repository_state.has_configured_repo(),
            move |cx| {
                let workspace = options_view.read(cx);
                let layout = workspace.pull_request_inbox_layout();
                SectionOptions {
                    sections: layout
                        .order
                        .map(|section| SectionOption {
                            group: section.group(),
                            visible: layout.sections.shows(section),
                        })
                        .to_vec(),
                    customized: layout != InboxLayout::default(),
                    error: workspace.preferences.error.clone(),
                }
            },
            move |change, cx| {
                view.update(cx, |view, cx| {
                    view.update_pull_request_inbox_layout(
                        |layout| match change {
                            SectionChange::Move { moved, target } => {
                                move_section(
                                    &mut layout.order,
                                    |section| section.group(),
                                    moved,
                                    target,
                                );
                            }
                            SectionChange::SetVisible(group, visible) => {
                                if let Some(section) = InboxSection::ALL
                                    .into_iter()
                                    .find(|section| section.group() == group)
                                {
                                    layout.sections.set(section, visible);
                                }
                            }
                            SectionChange::Reset => *layout = InboxLayout::default(),
                        },
                        cx,
                    );
                });
            },
        )
    }
}
