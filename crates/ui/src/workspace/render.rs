use crate::gpui_component::{Root, WindowExt, notification::Notification};
use crate::workspace::Overlay;
use gpui::{
    App, Context, FocusHandle, Focusable, IntoElement, KeyContext, Render, StyleRefinement, Window,
    div, prelude::*,
};

use crate::actions::*;
use crate::visual::{color, font, layout};
use crate::{
    pull_request_detail::PullRequestDetailView,
    workspace::{AppView, MainView},
};

const REPOSITORY_SIDEBAR_WIDTH: f32 = 200.;
const REPOSITORY_RAIL_WIDTH: f32 = 48.;

mod auth_gate;
mod error_log;
mod github_auth;
pub(crate) mod header;
mod in_progress_switcher;
mod inbox;
mod rate_limits;
mod region;
mod repository_actions;
mod settings;
mod status_bar;
#[cfg(test)]
mod tests;

pub(crate) use region::WorkspaceRegions;

struct ErrorToast;

impl Focusable for AppView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_dock_badge(cx);
        if !self.sync_runtime.did_focus() {
            if self.is_overlay_open(Overlay::RepositorySwitcher) {
                self.repository_state
                    .repository_search_input
                    .update(cx, |input, cx| input.focus(window, cx));
            } else {
                window.focus(&self.focus_handle, cx);
            }
            self.sync_runtime.mark_focused_once();
        }

        if !self.pending_error_toasts.is_empty() {
            let messages = std::mem::take(&mut self.pending_error_toasts);
            if window.root::<Root>().flatten().is_some() {
                // Pushing updates the Root entity, which must not happen mid-draw.
                window.defer(cx, move |window, cx| {
                    for message in messages {
                        window.push_notification(
                            Notification::error(message.clone()).id1::<ErrorToast>(message),
                            cx,
                        );
                    }
                });
            }
        }

        let regions = self
            .regions
            .get_or_insert_with(|| WorkspaceRegions::new(cx));
        let inbox_sidebar = regions.inbox_sidebar.clone();
        let inbox_header = regions.inbox_header.clone();
        let inbox_rows = regions.inbox_rows.clone();
        let for_you_rows = regions.for_you_rows.clone();
        let workflows = regions.workflows.clone();
        let workflow_runs = regions.workflow_runs.clone();

        let show_auth_gate = self.github_auth_gate_visible();
        let content = if show_auth_gate {
            self.render_github_auth_gate(cx).into_any_element()
        } else if !self.is_pull_request_open() {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(
                    inbox_sidebar.cached(
                        StyleRefinement::default()
                            .w(layout::scaled(if self.inbox_ui.sidebar_collapsed {
                                REPOSITORY_RAIL_WIDTH
                            } else {
                                REPOSITORY_SIDEBAR_WIDTH
                            }))
                            .flex_none()
                            .h_full(),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .child(match self.main_view {
                            MainView::ForYou => {
                                self.render_for_you(for_you_rows, cx).into_any_element()
                            }
                            MainView::PullRequests => self
                                .render_inbox(inbox_header, inbox_rows, cx)
                                .into_any_element(),
                            MainView::Actions => self
                                .render_repository_actions(workflows, workflow_runs)
                                .into_any_element(),
                        }),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(self.detail.clone())
                .into_any_element()
        };

        let mut key_context = KeyContext::default();
        key_context.add(KEY_CONTEXT);
        if !show_auth_gate
            && self.is_pull_request_open()
            && self.detail.read(cx).active_tab() == PanelTab::Diff
        {
            key_context.add(DIFF_PANEL_CONTEXT);
        }
        if self.is_main_view_open(MainView::Actions) {
            key_context.add(REPOSITORY_ACTIONS_CONTEXT);
        }
        if self.is_main_view_open(MainView::ForYou) {
            key_context.add(FOR_YOU_CONTEXT);
        }

        let element = div()
            .key_context(key_context)
            .track_focus(&self.focus_handle(cx))
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::open_selected_pull_request))
            .on_action(cx.listener(Self::confirm_merge_pull_request))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::select_stack_down)))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::select_stack_up)))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::cycle_panel_tab)))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::select_overview_panel,
            )))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::select_diff_panel)))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::select_commits_panel,
            )))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::select_checks_panel,
            )))
            .on_action(cx.listener(Self::select_actions))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::select_logs_panel)))
            .on_action(cx.listener(Self::toggle_pull_request_inbox))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::toggle_repository_switcher))
            .on_action(cx.listener(Self::open_pull_request_search))
            .on_action(cx.listener(Self::open_command_palette))
            .on_action(cx.listener(Self::switch_to_next_in_progress))
            .on_action(cx.listener(Self::switch_to_previous_in_progress))
            .on_action(cx.listener(Self::navigate_back))
            .on_action(cx.listener(Self::navigate_forward))
            .on_action(cx.listener(Self::close_panel))
            .on_action(cx.listener(Self::refresh_view))
            .on_action(cx.listener(Self::checkout_pr))
            .on_action(cx.listener(Self::open_in_browser))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::approve_pr)))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::request_changes)))
            .on_action(cx.listener(Self::open_approve_comment_dialog))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::open_request_changes_comment_dialog,
            )))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::merge_pr)))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::merge_pr_with_merge_commit,
            )))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::rebase_pr)))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::toggle_merge_requirements_bypass,
            )))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::filter_current_list,
            )))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::select_next_file)))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::select_previous_file,
            )))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::select_next_hunk)))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::select_previous_hunk,
            )))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::copy_active_file_path,
            )))
            .on_action(cx.listener(forward_to_detail(
                PullRequestDetailView::open_active_file_on_github,
            )))
            .on_action(cx.listener(forward_to_detail(PullRequestDetailView::open_markdown_link)))
            .on_action(cx.listener(Self::choose_local_checkout))
            .on_action(cx.listener(Self::sign_in_to_github))
            .on_action(cx.listener(Self::use_github_cli))
            .on_action(cx.listener(Self::sign_out_of_github))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::close_settings))
            .on_action(cx.listener(Self::switch_github_auth_to_oauth))
            .on_action(cx.listener(Self::switch_github_auth_to_gh_cli))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(color::app_background())
            .text_color(color::text_primary())
            .font_family(font::UI)
            .child(self.render_title_bar(window, cx))
            .child(content)
            .when(!show_auth_gate, |element| {
                element.child(self.render_status_bar(cx))
            })
            .when(
                !show_auth_gate && self.is_overlay_open(Overlay::PullRequestSearch),
                |element| element.child(self.render_pull_request_search_palette(cx)),
            )
            .when(self.is_overlay_open(Overlay::CommandPalette), |element| {
                element.child(self.render_command_palette(cx))
            })
            .when(self.is_overlay_open(Overlay::InProgress), |element| {
                element.child(self.render_in_progress_switcher(cx))
            });
        #[cfg(feature = "profiler")]
        let element = element.child(gpui_fps::fps_monitor(window, cx));
        element
    }
}

/// Detail actions dispatch to the workspace, which holds focus, and run on the detail view.
fn forward_to_detail<A: gpui::Action>(
    handler: fn(&mut PullRequestDetailView, &A, &mut Window, &mut Context<PullRequestDetailView>),
) -> impl Fn(&mut AppView, &A, &mut Window, &mut Context<AppView>) {
    move |view, action, window, cx| {
        view.update_detail(cx, |detail, cx| handler(detail, action, window, cx));
    }
}
