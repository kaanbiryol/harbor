use std::{
    cell::{Cell, OnceCell},
    rc::Rc,
    time::Duration,
};

use chrono::Utc;
use gpui::{
    AnyElement, App, Context, Div, Entity, FocusHandle, Focusable, IntoElement,
    ModifiersChangedEvent, ScrollHandle, Subscription, Task, Window, div, prelude::*, px,
};
use harbor_domain::{
    PullRequest, PullRequestRef,
    in_progress::{InProgressPullRequest, PanelTab},
};

use crate::{
    actions::{
        ClosePanel, IN_PROGRESS_SWITCHER_CONTEXT, OpenHighlightedInProgress, OpenInProgressRow,
        RemoveInProgress, SwitchToNextInProgress, SwitchToPreviousInProgress, TogglePinInProgress,
    },
    async_updates::SessionUpdateExt,
    gpui_component::{
        Icon, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    icons::Octicon,
    visual::{Tone, color},
    widgets::{
        inline_code_text,
        palette_overlay::{palette_layer, palette_panel, render_palette_hints},
        render_check_indicator, render_status_indicator,
    },
    workspace::{AppView, Overlay},
};

/// How long control-tab may be held to count as a tap.
pub(in crate::workspace) const TAP_LIMIT: Duration = Duration::from_millis(250);
const ROW_GROUP: &str = "in-progress-row";

pub(crate) struct InProgressSwitcher {
    search_input: Entity<InputState>,
    highlighted: usize,
    /// What had focus before, which cancelling returns to so that typing can go on.
    previous_focus: Option<FocusHandle>,
    /// Asked to be removed once although it has an unsent draft.
    discarding: Option<PullRequestRef>,
    scroll: ScrollHandle,
    tap: Option<Tap>,
}

/// Control-tab was pressed, and letting go of control soon makes it a tap.
struct Tap {
    delta: isize,
    _reveal: Task<()>,
}

impl InProgressSwitcher {
    pub(crate) fn new(search_input: Entity<InputState>) -> Self {
        Self {
            search_input,
            highlighted: 0,
            previous_focus: None,
            discarding: None,
            scroll: ScrollHandle::new(),
            tap: None,
        }
    }

    /// The input restarts its caret's blinking on every key press it is focused for, which would
    /// make the caret flash while the arrow keys move between rows. Interceptors run in the order
    /// they were added, so these two take the focus away for just that check. Typing and moving
    /// the caret restart the blinking on their own.
    pub(in crate::workspace) fn new_search_input(
        window: &mut Window,
        cx: &mut Context<AppView>,
    ) -> (Entity<InputState>, [Subscription; 2]) {
        let input_focus = Rc::new(OnceCell::<FocusHandle>::new());
        let is_taken = Rc::new(Cell::new(false));
        let take_focus = cx.intercept_keystrokes({
            let input_focus = input_focus.clone();
            let is_taken = is_taken.clone();
            move |_, window, cx| {
                if input_focus
                    .get()
                    .is_some_and(|focus| focus.is_focused(window))
                {
                    is_taken.set(true);
                    window.blur(cx);
                }
            }
        });
        let search_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("Search pull requests in progress…"));
        let focus_handle = input_focus
            .get_or_init(|| search_input.focus_handle(cx))
            .clone();
        let return_focus = cx.intercept_keystrokes(move |_, window, cx| {
            if is_taken.take() {
                window.focus(&focus_handle, cx);
            }
        });
        (search_input, [take_focus, return_focus])
    }

    #[cfg(test)]
    pub(in crate::workspace) fn search_input_for_test(&self) -> &Entity<InputState> {
        &self.search_input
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

    /// Moves the highlight of the open switcher. Otherwise a tap flips to another pull request,
    /// and holding control shows the switcher, which then stays open.
    fn step_in_progress(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.github_auth_gate_visible() {
            return;
        }
        if let Some(tap) = self.in_progress_switcher.tap.take() {
            self.show_in_progress_switcher(tap.delta, window, cx);
        }
        if self.is_overlay_open(Overlay::InProgress) {
            let count = self.in_progress_rows(cx).len();
            if count > 0 {
                let index = self.in_progress_switcher.highlighted as isize + delta;
                self.in_progress_switcher
                    .highlight(index.rem_euclid(count as isize) as usize);
                cx.notify();
            }
            return;
        }
        // The title bar button and the menus have nothing to let go of.
        if !window.modifiers().control {
            self.show_in_progress_switcher(delta, window, cx);
            return;
        }
        let reveal = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(TAP_LIMIT).await;
            this.update_in_or_log(
                cx,
                "failed to show the pull requests in progress",
                |view, window, cx| {
                    if let Some(tap) = view.in_progress_switcher.tap.take() {
                        view.show_in_progress_switcher(tap.delta, window, cx);
                    }
                },
            );
        });
        self.in_progress_switcher.tap = Some(Tap {
            delta,
            _reveal: reveal,
        });
    }

    pub(in crate::workspace) fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !event.modifiers.control
            && let Some(tap) = self.in_progress_switcher.tap.take()
            && self.highlight_in_progress_step(tap.delta, window, cx)
        {
            self.open_highlighted_in_progress(window, cx);
        }
    }

    fn show_in_progress_switcher(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.highlight_in_progress_step(delta, window, cx) {
            self.open_overlay(Overlay::InProgress, cx);
            self.in_progress_switcher
                .search_input
                .update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
    }

    /// Highlights the pull request that is `delta` rows away from the open one. Returns whether
    /// there is any.
    fn highlight_in_progress_step(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.sync_in_progress(cx);
        self.in_progress_switcher
            .search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let rows = self.in_progress_rows(cx);
        let count = rows.len();
        let starts_at_open = rows
            .first()
            .is_some_and(|row| self.is_open_in_progress_row(row));
        if count == 0 {
            self.set_status("No pull requests in progress", cx);
            return false;
        }
        // Without the open pull request on the list, the first row is already another one.
        let from = if starts_at_open || delta < 0 { 0 } else { -1 };
        self.in_progress_switcher.previous_focus = window.focused(cx);
        self.in_progress_switcher
            .highlight((from + delta).rem_euclid(count as isize) as usize);
        true
    }

    fn in_progress_rows(&self, cx: &App) -> Vec<&InProgressPullRequest> {
        let query = self.in_progress_switcher.search_input.read(cx).value();
        let entries = self.account.in_progress.list.entries();
        entries.iter().filter(|row| row.matches(&query)).collect()
    }

    /// Highlights the best match to switch to, which the open pull request is not.
    pub(in crate::workspace) fn on_in_progress_search_event(
        &mut self,
        _: Entity<InputState>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            let index = self
                .in_progress_rows(cx)
                .iter()
                .position(|row| !self.is_open_in_progress_row(row))
                .unwrap_or(0);
            self.in_progress_switcher.highlight(index);
            cx.notify();
        }
    }

    fn is_open_in_progress_row(&self, row: &InProgressPullRequest) -> bool {
        self.is_pull_request_open() && self.is_selected_pull_request(&row.pull_request)
    }

    fn highlighted_in_progress(&self, cx: &App) -> Option<PullRequest> {
        self.in_progress_rows(cx)
            .get(self.in_progress_switcher.highlighted)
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
        let Some(pull_request) = self.highlighted_in_progress(cx) else {
            // Without any row there is nothing to stay open for, unlike a search without matches.
            if self.account.in_progress.list.entries().is_empty() {
                self.cancel_in_progress_switcher(window, cx);
            }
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
        let Some(pull_request) = self.highlighted_in_progress(cx) else {
            return;
        };
        self.account
            .in_progress
            .list
            .toggle_pin(&pull_request.reference(), Utc::now());
        self.sync_in_progress(cx);
        self.keep_in_progress_highlight_on(&pull_request.reference(), cx);
        cx.notify();
    }

    fn remove_highlighted_in_progress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reference) = self
            .highlighted_in_progress(cx)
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
        if self.account.in_progress.list.entries().is_empty() {
            self.cancel_in_progress_switcher(window, cx);
        } else {
            self.keep_in_progress_highlight_on(&reference, cx);
        }
        cx.notify();
    }

    /// Follows `pull_request` when its row moved, or stays in place when it left the list.
    fn keep_in_progress_highlight_on(&mut self, pull_request: &PullRequestRef, cx: &App) {
        let rows = self.in_progress_rows(cx);
        let index = rows
            .iter()
            .position(|row| pull_request.refers_to(&row.pull_request))
            .unwrap_or(self.in_progress_switcher.highlighted)
            .min(rows.len().saturating_sub(1));
        self.in_progress_switcher.highlight(index);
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
                        .child(count.to_string()),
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
        let switcher = &self.in_progress_switcher;
        let rows = self
            .in_progress_rows(cx)
            .into_iter()
            .enumerate()
            .map(|(index, row)| self.render_in_progress_row(index, row, cx))
            .collect::<Vec<_>>();
        let footer = if switcher.discarding.is_some() {
            render_palette_hints(&[
                ("⌃X", "or click × again to discard the unsent draft"),
                ("Esc", "Cancel"),
            ])
            .text_color(color::warning())
        } else {
            render_palette_hints(&[
                ("↑↓", "Move"),
                ("↵", "Open"),
                ("⌃1-9", "Open by number"),
                ("⌃P", "Pin"),
                ("⌃X", "Remove"),
                ("Esc", "Cancel"),
            ])
        };

        palette_layer(
            // Dimming the window on every switch would look like a flicker.
            gpui::transparent_black().into(),
            cx.listener(|view, _, window, cx| view.cancel_in_progress_switcher(window, cx)),
            palette_panel("in-progress-switcher")
                .key_context(IN_PROGRESS_SWITCHER_CONTEXT)
                .on_action(
                    cx.listener(|view, _: &OpenHighlightedInProgress, window, cx| {
                        view.open_highlighted_in_progress(window, cx);
                    }),
                )
                .on_action(cx.listener(|view, action: &OpenInProgressRow, window, cx| {
                    if action.index < view.in_progress_rows(cx).len() {
                        view.in_progress_switcher.highlight(action.index);
                        view.open_highlighted_in_progress(window, cx);
                    }
                }))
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
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .h(px(48.))
                        .flex_none()
                        .border_b_1()
                        .border_color(color::border())
                        .child(
                            Icon::new(Octicon::Search)
                                .small()
                                .text_color(color::text_muted()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&switcher.search_input).appearance(false)),
                        ),
                )
                .child(
                    div()
                        .id("in-progress-rows")
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .p_1()
                        .overflow_y_scroll()
                        .track_scroll(&switcher.scroll)
                        .when(rows.is_empty(), |element| {
                            element.child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .text_color(color::text_muted())
                                    .child("No matching pull requests in progress"),
                            )
                        })
                        .children(rows),
                )
                .child(footer),
        )
    }

    fn render_in_progress_row(
        &self,
        index: usize,
        row: &InProgressPullRequest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pull_request = &row.pull_request;
        let reference = pull_request.reference();
        let detail = self.detail.read(cx);
        let (number_color, title_color) = if self.is_open_in_progress_row(row) {
            (color::accent(), color::accent())
        } else {
            (color::text_muted(), color::text_primary())
        };
        let has_draft = detail.has_unsent_draft(&reference, cx);
        let is_highlighted = index == self.in_progress_switcher.highlighted;
        let is_discarding = self.in_progress_switcher.discarding.as_ref() == Some(&reference);
        let remove_label = if is_discarding {
            "Discard the draft and remove"
        } else {
            "Remove from list"
        };
        let mut subtitle = format!("{} #{}", pull_request.repo.name, pull_request.number);
        let place = detail.place_label(&reference);
        if place != PanelTab::default().label() {
            subtitle = format!("{subtitle} · {place}");
        }

        div()
            .id(("in-progress-row", index))
            .group(ROW_GROUP)
            .debug_selector(move || format!("in-progress-row-{index}"))
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .when(is_highlighted, |element| element.bg(color::row_selected()))
            .hover(|element| element.bg(color::row_hover()))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.in_progress_switcher.highlight(index);
                view.open_highlighted_in_progress(window, cx);
            }))
            .child(
                div()
                    .flex_none()
                    .w(px(8.))
                    .text_xs()
                    .text_color(number_color)
                    .when(index < 9, |element| element.child(format!("{}", index + 1))),
            )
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
                            .text_color(title_color)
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
            .child(render_in_progress_signals(row, has_draft))
            .when(row.pinned, |element| {
                element.child(
                    Button::new(("in-progress-unpin", index))
                        .accessibility_label("Unpin")
                        .debug_selector(move || format!("in-progress-unpin-{index}"))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(Octicon::Pin).text_color(color::accent()))
                        .tooltip("Unpin")
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            view.target_in_progress_row(index, window, cx);
                            view.toggle_highlighted_in_progress_pin(cx);
                        })),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(20.))
                    .children(pull_request.checks_summary.outcome().map(|outcome| {
                        centered()
                            .when(is_discarding, |element| element.opacity(0.))
                            .group_hover(ROW_GROUP, |style| style.opacity(0.))
                            .child(render_check_indicator(outcome))
                    }))
                    .child(
                        centered()
                            .when(!is_discarding, |element| element.opacity(0.))
                            .group_hover(ROW_GROUP, |style| style.opacity(1.))
                            .child(
                                Button::new(("in-progress-remove", index))
                                    .accessibility_label(remove_label)
                                    .debug_selector(move || format!("in-progress-remove-{index}"))
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(Octicon::X).when(is_discarding, |icon| {
                                        icon.text_color(color::warning())
                                    }))
                                    .tooltip(remove_label)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        cx.stop_propagation();
                                        view.target_in_progress_row(index, window, cx);
                                        view.remove_highlighted_in_progress(window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Points the keyboard's commands at a row whose button was clicked, and gives the search
    /// field back the focus that the click took.
    fn target_in_progress_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Highlighting forgets a removal that waits for its second click.
        if self.in_progress_switcher.highlighted != index {
            self.in_progress_switcher.highlight(index);
        }
        self.in_progress_switcher
            .search_input
            .update(cx, |input, cx| input.focus(window, cx));
    }
}

fn centered() -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
}

/// Icons like the ones of an inbox row, whose tooltips spell them out.
fn render_in_progress_signals(row: &InProgressPullRequest, has_draft: bool) -> Div {
    let files = row.viewed_files;
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .when(files.viewed > 0, |element| {
            let tooltip = format!("{} of {} files viewed", files.viewed, files.total);
            element.child(
                div()
                    .id("in-progress-files")
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child(Icon::new(Octicon::File).xsmall())
                    .child(format!("{}/{}", files.viewed, files.total))
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)),
            )
        })
        .when(has_draft, |element| {
            element.child(render_status_indicator(
                "in-progress-draft",
                Octicon::Pencil,
                Tone::Warning,
                "Unsent draft",
            ))
        })
        .when(row.has_new_commits(), |element| {
            element.child(render_status_indicator(
                "in-progress-commits",
                Octicon::GitCommit,
                Tone::Info,
                "New commits",
            ))
        })
}
