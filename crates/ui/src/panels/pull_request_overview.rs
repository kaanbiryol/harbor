use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    skeleton::Skeleton,
    spinner::Spinner,
};
use std::{sync::Arc, time::Duration};

use gpui::{AnyElement, Context, IntoElement, div, list, prelude::*, px};
use harbor_domain::{PullRequest, ReviewThreadState};

use crate::{
    icons::Octicon,
    panels::{count_label, render_empty_state},
    visual::{Tone, color, layout, tone_colors},
    workspace::{AppView, PullRequestDetailCacheKey},
};

const OVERVIEW_SIDEBAR_WIDTH: f32 = 320.0;
const OVERVIEW_REVEAL_DELAY: Duration = Duration::from_secs(1);

mod activity;
mod description;
mod events;
mod metadata_picker;
mod model;
mod readiness;
mod sidebar;
mod timeline;

use events::*;
pub(crate) use model::OverviewPanelItemsCache;
use model::*;
#[cfg(test)]
use readiness::{merge_readiness, pull_request_readiness};
use timeline::*;

impl AppView {
    fn overview_description_items(&self) -> OverviewDescriptionItems {
        if self.selected.description_editing {
            return OverviewDescriptionItems::Editor;
        }

        match self.overview_state.description_block_count() {
            0 => OverviewDescriptionItems::Empty,
            block_count => OverviewDescriptionItems::Blocks(block_count),
        }
    }

    /// Large pull requests can take many seconds to load every review thread, so once the
    /// description is ready the overview stops waiting and shows what has arrived. Small pull
    /// requests usually finish first and still appear all at once.
    fn schedule_overview_reveal(
        &mut self,
        detail_key: PullRequestDetailCacheKey,
        cx: &mut Context<Self>,
    ) {
        if self.overview_state.reveal_task.is_some() {
            return;
        }
        self.overview_state.reveal_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OVERVIEW_REVEAL_DELAY).await;
            if let Err(error) = this.update(cx, |view, cx| {
                if view.selected_pull_request_matches(&detail_key) {
                    view.overview_state.mark_ready();
                    cx.notify();
                }
            }) {
                tracing::debug!(%error, "overview reveal fired after the workspace closed");
            }
        }));
    }

    fn overview_panel_items_cached(
        &mut self,
    ) -> (Arc<[OverviewPanelItem]>, usize, OverviewPanelData) {
        let inputs = OverviewPanelItemsInputs {
            description: self.overview_description_items(),
            data: OverviewPanelData {
                commits: self.selected.detail.shared_commits(),
                reviews: self.review_state.shared_pull_request_reviews(),
                comments: self.review_state.shared_pull_request_comments(),
                threads: self.review_state.shared_review_threads(),
            },
            error: self
                .review_state
                .reviews_error()
                .or_else(|| self.selected.detail.commits_load.error())
                .map(str::to_string),
            unresolved_threads_only: self.overview_state.unresolved_threads_only(),
        };
        if let Some(cache) = self.overview_state.panel_items.as_ref()
            && cache.inputs.matches(&inputs)
        {
            return (
                cache.items.clone(),
                cache.unresolved_thread_count,
                inputs.data,
            );
        }

        let items: Arc<[OverviewPanelItem]> = overview_panel_items(
            inputs.description,
            &inputs.data.commits,
            &inputs.data.reviews,
            &inputs.data.comments,
            &inputs.data.threads,
            inputs.error.as_deref(),
            inputs.unresolved_threads_only,
        )
        .into();
        sync_overview_list_items(
            &self.overview_state.list_state,
            &mut self.overview_state.list_item_keys,
            items.iter().map(OverviewPanelItem::key).collect(),
        );
        let unresolved_thread_count = inputs
            .data
            .threads
            .iter()
            .filter(|thread| thread.state == ReviewThreadState::Unresolved)
            .count();
        let data = inputs.data.clone();
        self.overview_state.panel_items = Some(OverviewPanelItemsCache {
            inputs,
            items: items.clone(),
            unresolved_thread_count,
        });
        (items, unresolved_thread_count, data)
    }

    fn render_overview_without_selection(&self) -> AnyElement {
        if self.pull_request_workspace_loading() {
            let message = if self.pull_request_inbox.load.is_loading() {
                "Loading pull requests…"
            } else {
                "Opening workspace…"
            };
            return div()
                .debug_selector(|| "pull-request-workspace-loading".to_string())
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Spinner::new().large())
                .child(
                    div()
                        .text_sm()
                        .text_color(color::text_secondary())
                        .child(message),
                )
                .into_any_element();
        }

        let has_repository = self.repository_state.has_configured_repo();
        let (icon, title, description) = if !has_repository {
            (
                Octicon::FileDirectory,
                "No repository selected",
                "Choose a repository from the title bar to load its pull requests.",
            )
        } else if let Some(error) = self.pull_request_inbox.load.error() {
            (Octicon::Alert, "Could not load pull requests", error)
        } else if self.pull_request_inbox.pull_requests.is_empty() {
            (
                Octicon::GitPullRequest,
                self.pull_request_inbox.mode().empty_message(),
                "Refresh to check again, or choose another repository from the title bar.",
            )
        } else {
            (
                Octicon::GitPullRequest,
                "No pull request selected",
                "Select a pull request from the list to view its overview, changes, reviews, and checks.",
            )
        };

        render_empty_state(icon, title, description)
            .debug_selector(|| "pull-request-empty-state".to_string())
            .into_any_element()
    }

    fn advance_overview_readiness(
        &mut self,
        pr: &PullRequest,
        detail_key: PullRequestDetailCacheKey,
        cx: &mut Context<Self>,
    ) {
        let initial_data_finished = self.selected.detail.details_ready()
            && self.selected.detail.commits_load.is_finished()
            && self.review_state.reviews_finished();
        self.overview_state
            .prepare_pull_request(detail_key.clone(), initial_data_finished);
        let metadata_ready = self.overview_state.is_ready() || self.selected.detail.details_ready();
        if metadata_ready && !self.overview_state.description_ready() {
            self.prepare_pull_request_description(pr, detail_key.clone(), cx);
        }
        let initial_load_finished =
            initial_data_finished && self.overview_state.description_ready();
        if !self.overview_state.is_ready() {
            if initial_load_finished {
                self.overview_state.mark_ready();
            } else if self.overview_state.description_ready() {
                self.schedule_overview_reveal(detail_key, cx);
            }
        }
    }

    pub(crate) fn render_pull_request_overview_panel(
        &mut self,
        pr: Option<&PullRequest>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(pr) = pr else {
            return self.render_overview_without_selection();
        };
        let Some(detail_key) = self.selected_pull_request_detail_key() else {
            return render_overview_activity_loading();
        };
        self.advance_overview_readiness(pr, detail_key, cx);
        let overview_ready = self.overview_state.is_ready();
        let activity_loading =
            self.review_state.reviews_loading() || self.selected.detail.commits_load.is_loading();
        let (panel_items, unresolved_thread_count, data) = self.overview_panel_items_cached();
        let activity_body = if overview_ready {
            list(
                self.overview_state.list_state.clone(),
                cx.processor(move |view, index: usize, _window, cx| {
                    let Some(item) = panel_items.get(index) else {
                        return div().into_any_element();
                    };

                    match item {
                        OverviewPanelItem::DescriptionHeader => view.render_description_header(cx),
                        OverviewPanelItem::DescriptionBlock { index: block_index } => {
                            let is_last =
                                *block_index + 1 == view.overview_state.description_block_count();
                            view.render_description_block(*block_index, is_last, cx)
                        }
                        OverviewPanelItem::DescriptionEmpty => view.render_empty_description(),
                        OverviewPanelItem::DescriptionEditor => view.render_description_editor(cx),
                        // A list row measures its root without margins, so the header's
                        // top margin needs a wrapper.
                        OverviewPanelItem::ActivityHeader => div()
                            .child(render_overview_activity_header(
                                activity_loading,
                                format!(
                                    "{} · {}",
                                    count_label(data.commits.len(), "commit", "commits"),
                                    count_label(
                                        data.comments.len() + data.threads.len(),
                                        "comment",
                                        "comments"
                                    ),
                                ),
                                unresolved_thread_count,
                                view.overview_state.unresolved_threads_only(),
                                cx,
                            ))
                            .into_any_element(),
                        OverviewPanelItem::Commit { sha } => data
                            .commits
                            .iter()
                            .find(|commit| commit.sha == *sha)
                            .map(|commit| render_overview_commit_event(commit, index, cx))
                            .unwrap_or_else(|| div().into_any_element()),
                        OverviewPanelItem::Comment { id } => data
                            .comments
                            .iter()
                            .find(|comment| comment.id == *id)
                            .map(|comment| {
                                let markdown = view.render_overview_markdown(
                                    format!("overview-comment-body-{}", comment.id),
                                    &comment.body,
                                    cx,
                                );
                                render_overview_comment_event(comment, index, markdown)
                            })
                            .unwrap_or_else(|| div().into_any_element()),
                        OverviewPanelItem::Review { id } => data
                            .reviews
                            .iter()
                            .find(|review| review.id == *id)
                            .map(|review| {
                                let markdown = review
                                    .body
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|body| !body.is_empty())
                                    .map(|body| {
                                        view.render_overview_markdown(
                                            format!("overview-review-body-{}", review.id),
                                            body,
                                            cx,
                                        )
                                    });
                                render_overview_review_event(review, index, markdown)
                            })
                            .unwrap_or_else(|| div().into_any_element()),
                        OverviewPanelItem::Thread { id } => data
                            .threads
                            .iter()
                            .find(|thread| thread.id == *id)
                            .map(|thread| {
                                let expanded = overview_thread_expanded(
                                    thread.state,
                                    view.overview_state.thread_expansion_override(&thread.id),
                                );
                                view.render_overview_thread_event(thread, index, expanded, cx)
                            })
                            .unwrap_or_else(|| div().into_any_element()),
                        OverviewPanelItem::Message(message) => render_timeline_message(message),
                        OverviewPanelItem::Composer => view
                            .selected_pull_request()
                            .cloned()
                            .map(|pr| {
                                div()
                                    .child(view.render_overview_comment_composer(&pr, cx))
                                    .children(render_overview_checks_event(&pr))
                                    .into_any_element()
                            })
                            .unwrap_or_else(|| div().into_any_element()),
                        OverviewPanelItem::Opened => view
                            .selected_pull_request()
                            .and_then(render_overview_opened_event)
                            .unwrap_or_else(|| div().into_any_element()),
                    }
                }),
            )
            .size_full()
            .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_none()
                        .mb_3()
                        .child(render_overview_skeleton_card(
                            "pull-request-overview-description-loading",
                            56.0,
                        )),
                )
                .child(render_overview_activity_loading())
                .into_any_element()
        };
        div()
            .debug_selector(|| "pull-request-overview-panel".to_string())
            .image_cache(gpui::retain_all("pull-request-overview-avatar-cache"))
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .min_h_0()
                    .flex()
                    .items_stretch()
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .debug_selector(|| "pull-request-overview-timeline".to_string())
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .pl_5()
                            .pr_8()
                            .pt_4()
                            .child(
                                div()
                                    .debug_selector(|| "pull-request-overview-activity".to_string())
                                    .size_full()
                                    .child(activity_body),
                            ),
                    )
                    .child(self.render_overview_sidebar(pr, cx)),
            )
            .into_any_element()
    }

    fn render_overview_sidebar(&self, pr: &PullRequest, cx: &mut Context<Self>) -> AnyElement {
        // Metadata is enough for the sidebar, so it need not wait for the activity.
        if self.overview_state.is_ready() || self.selected.detail.details_ready() {
            div()
                .id("pull-request-overview-sidebar-scroll")
                .debug_selector(|| "pull-request-overview-sidebar".to_string())
                .w(layout::scaled(OVERVIEW_SIDEBAR_WIDTH))
                .h_full()
                .min_h_0()
                .flex_none()
                .px_5()
                .py_5()
                .bg(color::content_background())
                .border_l_1()
                .border_color(color::border())
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .child(self.render_merge_readiness_card(pr, cx))
                .child(self.render_pull_request_properties(pr, cx))
                .into_any_element()
        } else {
            render_overview_sidebar_loading()
        }
    }
}

fn render_overview_sidebar_loading() -> AnyElement {
    div()
        .debug_selector(|| "pull-request-overview-sidebar-loading".to_string())
        .w(layout::scaled(OVERVIEW_SIDEBAR_WIDTH))
        .h_full()
        .min_h_0()
        .flex_none()
        .p_5()
        .bg(color::content_background())
        .border_l_1()
        .border_color(color::border())
        .flex()
        .flex_col()
        .gap_3()
        .overflow_hidden()
        .child(render_overview_skeleton_card(
            "pull-request-overview-status-loading",
            210.0,
        ))
        .child(render_overview_skeleton_card(
            "pull-request-overview-people-loading",
            88.0,
        ))
        .child(render_overview_skeleton_card(
            "pull-request-overview-labels-loading",
            44.0,
        ))
        .into_any_element()
}

fn render_overview_skeleton_card(selector: &'static str, body_height: f32) -> AnyElement {
    div()
        .debug_selector(move || selector.to_string())
        .w_full()
        .rounded_sm()
        .border_1()
        .border_color(color::border())
        .bg(color::content_background())
        .p_3()
        .flex()
        .flex_col()
        .gap_3()
        .child(Skeleton::new().w_1_3().h(px(14.0)).rounded_sm())
        .child(
            Skeleton::new()
                .secondary()
                .w_full()
                .h(px(body_height))
                .rounded_sm(),
        )
        .into_any_element()
}

fn render_overview_activity_loading() -> AnyElement {
    div()
        .debug_selector(|| "pull-request-overview-activity-loading".to_string())
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap_2()
        .child(render_overview_activity_skeleton_row(
            "pull-request-overview-activity-loading-row-1",
            false,
        ))
        .child(render_overview_activity_skeleton_row(
            "pull-request-overview-activity-loading-row-2",
            true,
        ))
        .into_any_element()
}

fn render_overview_activity_skeleton_row(selector: &'static str, compact: bool) -> AnyElement {
    let body = Skeleton::new().secondary().h(px(10.0)).rounded_sm();
    let body = if compact { body.w_1_2() } else { body.w_2_3() };

    div()
        .debug_selector(move || selector.to_string())
        .w_full()
        .h(px(52.0))
        .rounded_sm()
        .border_1()
        .border_color(color::border_subtle())
        .bg(color::content_background())
        .p_3()
        .flex()
        .items_center()
        .gap_3()
        .child(Skeleton::new().size(px(24.0)).rounded_full())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(Skeleton::new().w_1_3().h(px(10.0)).rounded_sm())
                .child(body),
        )
        .into_any_element()
}

fn render_overview_activity_header(
    loading: bool,
    summary: String,
    unresolved_thread_count: usize,
    unresolved_threads_only: bool,
    cx: &mut Context<AppView>,
) -> impl IntoElement {
    let colors = tone_colors(Tone::Neutral);

    div()
        .debug_selector(|| "pull-request-overview-activity-header".to_string())
        .w_full()
        .mt_6()
        .pt_5()
        .pb_3()
        .border_t_1()
        .border_color(color::border())
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(color::text_primary())
                        .child("Activity"),
                )
                .when(unresolved_thread_count > 0, |element| {
                    element.child(
                        div()
                            .id("overview-unresolved-filter")
                            .debug_selector(|| "overview-unresolved-filter".to_string())
                            .flex_none()
                            .rounded_md()
                            .when(unresolved_threads_only, |element| {
                                element.bg(color::row_selected())
                            })
                            .px_1p5()
                            .py_0p5()
                            .text_xs()
                            .text_color(if unresolved_threads_only {
                                color::text_primary()
                            } else {
                                colors.text
                            })
                            .cursor_pointer()
                            .hover(move |style| {
                                style.bg(if unresolved_threads_only {
                                    color::row_selected_active()
                                } else {
                                    color::row_hover()
                                })
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.set_overview_unresolved_threads_only(
                                    !unresolved_threads_only,
                                    cx,
                                );
                            }))
                            .child(format!("{unresolved_thread_count} unresolved")),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .text_color(color::text_muted())
                .when(loading, |element| element.child(Spinner::new().small()))
                .child(summary),
        )
}

#[cfg(test)]
mod tests;
