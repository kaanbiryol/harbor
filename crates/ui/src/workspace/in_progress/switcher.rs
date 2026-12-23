use chrono::Utc;
use gpui::{
    AnyElement, Context, FocusHandle, IntoElement, ModifiersChangedEvent, ScrollHandle, Window,
    div, prelude::*, px,
};
use harbor_domain::{
    PullRequest, PullRequestRef,
    in_progress::{InProgressLabel, InProgressRow},
};

use crate::{
    actions::{
        ClosePanel, IN_PROGRESS_SWITCHER_CONTEXT, OpenHighlightedInProgress, RemoveInProgress,
        SwitchToNextInProgress, SwitchToPreviousInProgress, TogglePinInProgress,
    },
    gpui_component::{
        Icon, Sizable, StyledExt,
        button::{Button, ButtonVariants},
    },
    icons::Octicon,
    visual::{Tone, color},
    widgets::{
        inline_code_text,
        palette_overlay::{palette_panel, render_palette_hints, render_palette_overlay},
        render_status_pill,
    },
    workspace::{AppView, Overlay},
};

pub(crate) struct InProgressSwitcher {
    focus_handle: FocusHandle,
    highlighted: usize,
    /// Control is down since the shortcut opened or advanced the switcher, so letting go of it
    /// opens the highlighted pull request.
    held: bool,
    /// What had focus before, which cancelling returns to so that typing can go on.
    previous_focus: Option<FocusHandle>,
    /// Asked to be removed once although it has an unsent draft.
    discarding: Option<PullRequestRef>,
    scroll: ScrollHandle,
}

impl InProgressSwitcher {
    pub(crate) fn new(cx: &mut Context<AppView>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            highlighted: 0,
            held: false,
            previous_focus: None,
            discarding: None,
            scroll: ScrollHandle::new(),
        }
    }

    fn highlight(&mut self, index: usize) {
        self.highlighted = index;
        self.discarding = None;
        self.scroll.scroll_to_item(index);
    }
}

impl AppView {
    pub(in crate::workspace) fn switch_to_next_in_progress(
        &mut self,
        _: &SwitchToNextInProgress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_in_progress(1, window, cx);
    }

    pub(in crate::workspace) fn switch_to_previous_in_progress(
        &mut self,
        _: &SwitchToPreviousInProgress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_in_progress(-1, window, cx);
    }

    /// Opens the switcher, or moves its highlight when it is open.
    fn step_in_progress(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.github_auth_gate_visible() {
            return;
        }
        let was_open = self.is_overlay_open(Overlay::InProgress);
        self.sync_in_progress(cx);
        let count = self.account.in_progress.list.rows().len();
        if count == 0 {
            self.set_status("No pull requests in progress", cx);
            return;
        }
        // The open pull request is the first row, and flipping starts from it. Over a list the
        // first row is already another one.
        let from = if was_open {
            self.in_progress_switcher.highlighted as isize
        } else if self.is_pull_request_open() || delta < 0 {
            0
        } else {
            -1
        };
        if !was_open {
            self.in_progress_switcher.previous_focus = window.focused(cx);
            self.open_overlay(Overlay::InProgress, cx);
            window.focus(&self.in_progress_switcher.focus_handle, cx);
        }
        self.in_progress_switcher.held = window.modifiers().control;
        self.in_progress_switcher
            .highlight((from + delta).rem_euclid(count as isize) as usize);
        cx.notify();
    }

    fn highlighted_in_progress(&self) -> Option<PullRequest> {
        let rows = self.account.in_progress.list.rows();
        rows.get(self.in_progress_switcher.highlighted)
            .map(|row| row.pull_request.clone())
    }

    fn cancel_in_progress_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlay(Overlay::InProgress);
        let focus_handle = self
            .in_progress_switcher
            .previous_focus
            .take()
            .unwrap_or_else(|| self.focus_handle.clone());
        window.focus(&focus_handle, cx);
        cx.notify();
    }

    fn open_highlighted_in_progress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pull_request) = self.highlighted_in_progress() else {
            self.cancel_in_progress_switcher(window, cx);
            return;
        };
        if self.is_pull_request_open() && self.is_selected_pull_request(&pull_request) {
            self.cancel_in_progress_switcher(window, cx);
            return;
        }

        self.close_overlay(Overlay::InProgress);
        self.in_progress_switcher.previous_focus = None;
        window.focus(&self.focus_handle, cx);
        let place = self.detail.read(cx).place_label(&pull_request.reference());
        let status = format!("Resumed #{} at {place}", pull_request.number);
        self.switch_to_repository_of(&pull_request, cx);
        self.open_pull_request_value(pull_request, cx);
        self.set_status(status, cx);
    }

    fn toggle_highlighted_in_progress_pin(&mut self, cx: &mut Context<Self>) {
        let Some(pull_request) = self.highlighted_in_progress() else {
            return;
        };
        self.account
            .in_progress
            .list
            .toggle_pin(&pull_request, Utc::now());
        self.sync_in_progress(cx);
        self.keep_in_progress_highlight_on(&pull_request.reference());
        cx.notify();
    }

    fn remove_highlighted_in_progress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reference) = self
            .highlighted_in_progress()
            .map(|pull_request| pull_request.reference())
        else {
            return;
        };
        if self.detail.read(cx).has_unsent_draft(&reference, cx) {
            if self.in_progress_switcher.discarding.as_ref() != Some(&reference) {
                self.in_progress_switcher.discarding = Some(reference);
                cx.notify();
                return;
            }
            self.update_detail(cx, |detail, cx| detail.discard_drafts(&reference, cx));
        }

        self.in_progress_switcher.discarding = None;
        self.account.in_progress.list.remove(&reference);
        self.sync_in_progress(cx);
        if self.account.in_progress.list.rows().is_empty() {
            self.cancel_in_progress_switcher(window, cx);
        } else {
            self.keep_in_progress_highlight_on(&reference);
        }
        cx.notify();
    }

    /// Follows `pull_request` when its row moved, or stays in place when it left the list.
    fn keep_in_progress_highlight_on(&mut self, pull_request: &PullRequestRef) {
        let rows = self.account.in_progress.list.rows();
        let index = rows
            .iter()
            .position(|row| pull_request.refers_to(row.pull_request))
            .unwrap_or(self.in_progress_switcher.highlighted)
            .min(rows.len().saturating_sub(1));
        self.in_progress_switcher.highlight(index);
    }

    fn on_in_progress_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_progress_switcher.held && !event.modifiers.control {
            self.in_progress_switcher.held = false;
            self.open_highlighted_in_progress(window, cx);
        }
    }

    pub(in crate::workspace) fn render_in_progress_button(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let count = self.account.in_progress.list.entries().len();
        if count == 0 {
            return None;
        }
        Some(
            Button::new("in-progress")
                .accessibility_label("Pull requests in progress")
                .ghost()
                .small()
                .compact()
                .tooltip_with_action(
                    "Switch between pull requests in progress",
                    &SwitchToNextInProgress,
                    None,
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(color::text_secondary())
                        .child(Icon::new(Octicon::Stack).small())
                        .child(format!("{count} in progress")),
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.step_in_progress(1, window, cx);
                }))
                .into_any_element(),
        )
    }

    pub(in crate::workspace) fn render_in_progress_switcher(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity();
        let switcher = &self.in_progress_switcher;
        let rows = self
            .account
            .in_progress
            .list
            .rows()
            .into_iter()
            .enumerate()
            .map(|(index, row)| self.render_in_progress_row(index, row, cx))
            .collect::<Vec<_>>();
        let footer = if switcher.discarding.is_some() {
            render_palette_hints(&[("x", "again discards the unsent draft"), ("Esc", "Cancel")])
                .text_color(color::warning())
        } else {
            render_palette_hints(&[
                ("tab", "Next"),
                if switcher.held {
                    ("⌃", "Release to open")
                } else {
                    ("↵", "Open")
                },
                ("p", "Pin"),
                ("x", "Remove"),
                ("Esc", "Cancel"),
            ])
        };

        render_palette_overlay(
            move |window, cx| {
                view.update(cx, |view, cx| view.cancel_in_progress_switcher(window, cx));
            },
            palette_panel("in-progress-switcher")
                .key_context(IN_PROGRESS_SWITCHER_CONTEXT)
                .track_focus(&switcher.focus_handle)
                .on_modifiers_changed(cx.listener(Self::on_in_progress_modifiers_changed))
                .on_action(
                    cx.listener(|view, _: &OpenHighlightedInProgress, window, cx| {
                        view.open_highlighted_in_progress(window, cx);
                    }),
                )
                .on_action(cx.listener(|view, _: &TogglePinInProgress, _, cx| {
                    view.toggle_highlighted_in_progress_pin(cx);
                }))
                .on_action(cx.listener(|view, _: &RemoveInProgress, window, cx| {
                    view.remove_highlighted_in_progress(window, cx);
                }))
                .on_action(cx.listener(|view, _: &ClosePanel, window, cx| {
                    view.cancel_in_progress_switcher(window, cx);
                }))
                .child(
                    div()
                        .px_4()
                        .pt_3()
                        .pb_1p5()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child("In progress"),
                )
                .child(
                    div()
                        .id("in-progress-rows")
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .px_1()
                        .pb_1()
                        .overflow_y_scroll()
                        .track_scroll(&switcher.scroll)
                        .children(rows),
                )
                .child(footer),
        )
    }

    fn render_in_progress_row(
        &self,
        index: usize,
        row: InProgressRow<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pull_request = row.pull_request;
        let reference = pull_request.reference();
        let detail = self.detail.read(cx);
        let is_open = self.is_pull_request_open() && self.is_selected_pull_request(pull_request);
        let label = row
            .label(detail.has_unsent_draft(&reference, cx))
            .map(in_progress_label);
        let subtitle = format!(
            "{} #{} · {}",
            pull_request.repo.name,
            pull_request.number,
            detail.place_label(&reference)
        );

        div()
            .id(("in-progress-row", index))
            .debug_selector(move || format!("in-progress-row-{index}"))
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .when(index == self.in_progress_switcher.highlighted, |element| {
                element.bg(color::row_selected())
            })
            .hover(|element| element.bg(color::row_hover()))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.in_progress_switcher.highlight(index);
                view.open_highlighted_in_progress(window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_medium()
                            .text_color(color::text_primary())
                            .child(inline_code_text(&pull_request.title)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(subtitle),
                    ),
            )
            .when(is_open, |element| {
                element.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child("open now"),
                )
            })
            .when(row.is_pinned(), |element| {
                element.child(
                    Icon::new(Octicon::Pin)
                        .size(px(14.))
                        .flex_none()
                        .text_color(color::text_muted()),
                )
            })
            .children(label.map(|(text, tone)| render_status_pill(text, tone)))
            .into_any_element()
    }
}

fn in_progress_label(label: InProgressLabel) -> (String, Tone) {
    match label {
        InProgressLabel::ChecksFailed => ("Checks failed".to_string(), Tone::Danger),
        InProgressLabel::NewCommits => ("New commits".to_string(), Tone::Info),
        InProgressLabel::UnsentDraft => ("Unsent draft".to_string(), Tone::Warning),
        InProgressLabel::FilesViewed(files) => (
            format!("{}/{} files viewed", files.viewed, files.total),
            Tone::Neutral,
        ),
    }
}
