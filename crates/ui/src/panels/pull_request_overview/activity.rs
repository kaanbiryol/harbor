use crate::gpui_component::{ActiveTheme, input::Textarea};
use gpui::{AnyElement, Context, Entity, IntoElement, ListOffset, div, prelude::*, px};
use harbor_domain::{PullRequest, ReviewThread};

use crate::{
    panels::{
        ReviewDiffPreview, ReviewSuggestionContext, render_key_hint,
        render_review_markdown_body_with_context, render_review_markdown_state,
        review_markdown_body, review_markdown_has_suggestion, review_thread_diff_preview,
    },
    visual::color,
    workspace::{AppView, OverviewMarkdownState, ReviewRuntimeState},
};

use super::{model::*, timeline::*};
use crate::panels::people::render_avatar;
use crate::panels::render_inline_error;

impl AppView {
    pub(super) fn ensure_overview_markdown_state(
        &mut self,
        key: String,
        body: &str,
        cx: &mut Context<Self>,
    ) -> Entity<crate::gpui_component::text::TextViewState> {
        // Keyed on the raw body so unchanged comments skip markdown normalization on every render.
        if let Some(entry) = self.overview_state.markdown_state_mut(&key) {
            if entry.source != body {
                body.clone_into(&mut entry.source);
                let markdown = review_markdown_body(body);
                entry
                    .state
                    .update(cx, |state, cx| state.set_text(&markdown, cx));
            }
            return entry.state.clone();
        }

        let markdown = review_markdown_body(body);
        let state =
            cx.new(|cx| crate::gpui_component::text::TextViewState::markdown(&markdown, cx));
        self.overview_state.insert_markdown_state(
            key,
            OverviewMarkdownState {
                source: body.to_string(),
                state: state.clone(),
            },
        );
        state
    }

    pub(super) fn render_overview_markdown(
        &mut self,
        key: String,
        body: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_overview_markdown_with_context(key, body, None, cx)
    }

    fn render_overview_markdown_with_context(
        &mut self,
        key: String,
        body: &str,
        suggestion_context: Option<&ReviewSuggestionContext>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if review_markdown_has_suggestion(body) {
            return render_review_markdown_body_with_context(key, body, suggestion_context);
        }

        let state = self.ensure_overview_markdown_state(key, body, cx);
        render_review_markdown_state(&state).into_any_element()
    }

    pub(super) fn toggle_overview_thread_expansion(
        &mut self,
        thread_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self
            .review_state
            .review_threads()
            .iter()
            .find(|thread| thread.id == thread_id)
        else {
            return;
        };
        let expanded = overview_thread_expanded(
            thread.state,
            self.overview_state.thread_expansion_override(thread_id),
        );
        self.overview_state
            .set_thread_expansion_override(thread_id.to_string(), !expanded);
        self.remeasure_overview_thread_item(thread_id);
        cx.notify();
    }

    pub(crate) fn set_overview_unresolved_threads_only(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        self.overview_state.set_unresolved_threads_only(enabled);
        if enabled
            && let Some(header_index) = self
                .overview_state
                .list_item_keys
                .iter()
                .position(|key| *key == OverviewPanelItem::ActivityHeader.key())
        {
            self.overview_state.list_state.scroll_to(ListOffset {
                item_ix: header_index,
                offset_in_item: px(0.0),
            });
        }
        cx.notify();
    }

    pub(crate) fn remeasure_overview_thread_item(&self, thread_id: &str) {
        let panel_items = overview_panel_items(
            self.overview_description_items(),
            self.selected.detail.commits(),
            self.review_state.pull_request_reviews(),
            self.review_state.pull_request_comments(),
            self.review_state.review_threads(),
            self.review_state.reviews_error(),
            self.overview_state.unresolved_threads_only(),
        );
        let Some(index) = overview_thread_item_index(&panel_items, thread_id) else {
            return;
        };

        self.overview_state
            .list_state
            .remeasure_items(index..index + 1);
    }

    pub(crate) fn remeasure_overview_thread_item_for_comment(&self, comment_id: &str) {
        let Some(thread_id) = self
            .review_state
            .review_threads()
            .iter()
            .find(|thread| {
                thread
                    .comments
                    .iter()
                    .any(|comment| comment.id == comment_id)
            })
            .map(|thread| thread.id.as_str())
        else {
            return;
        };

        self.remeasure_overview_thread_item(thread_id);
    }

    pub(crate) fn update_overview_review_data<R>(
        &mut self,
        update: impl FnOnce(&mut ReviewRuntimeState) -> R,
    ) -> R {
        let previous_reviews = self.review_state.pull_request_reviews().to_vec();
        let previous_comments = self.review_state.pull_request_comments().to_vec();
        let previous_threads = self.review_state.review_threads().to_vec();
        let result = update(&mut self.review_state);
        let panel_items = overview_panel_items(
            self.overview_description_items(),
            self.selected.detail.commits(),
            self.review_state.pull_request_reviews(),
            self.review_state.pull_request_comments(),
            self.review_state.review_threads(),
            self.review_state.reviews_error(),
            self.overview_state.unresolved_threads_only(),
        );
        let panel_item_keys = panel_items.iter().map(OverviewPanelItem::key).collect();
        sync_overview_list_items(
            &self.overview_state.list_state,
            &mut self.overview_state.list_item_keys,
            panel_item_keys,
        );

        for (index, item) in panel_items.iter().enumerate() {
            let changed = match item {
                OverviewPanelItem::DescriptionHeader
                | OverviewPanelItem::DescriptionBlock { .. }
                | OverviewPanelItem::DescriptionEmpty
                | OverviewPanelItem::DescriptionEditor
                | OverviewPanelItem::ActivityHeader => false,
                OverviewPanelItem::Commit { .. } => false,
                OverviewPanelItem::Comment { id } => {
                    previous_comments.iter().find(|comment| comment.id == *id)
                        != self
                            .review_state
                            .pull_request_comments()
                            .iter()
                            .find(|comment| comment.id == *id)
                }
                OverviewPanelItem::Review { id } => {
                    previous_reviews.iter().find(|review| review.id == *id)
                        != self
                            .review_state
                            .pull_request_reviews()
                            .iter()
                            .find(|review| review.id == *id)
                }
                OverviewPanelItem::Thread { id } => {
                    previous_threads.iter().find(|thread| thread.id == *id)
                        != self
                            .review_state
                            .review_threads()
                            .iter()
                            .find(|thread| thread.id == *id)
                }
                OverviewPanelItem::Message(_)
                | OverviewPanelItem::Composer
                | OverviewPanelItem::Opened => false,
            };
            if changed {
                self.overview_state
                    .list_state
                    .remeasure_items(index..index + 1);
            }
        }

        result
    }

    pub(super) fn render_overview_thread_event(
        &mut self,
        thread: &ReviewThread,
        index: usize,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let reply_input = self
            .review_state
            .review_composer_state
            .thread_reply_input
            .clone();
        let reply_body_empty = reply_input.read(cx).value().trim().is_empty();

        let reaction_action = self.review_state.review_reaction_action().cloned();
        let reaction_error = self.review_state.review_reaction_error().cloned();
        let active_comment_edit = self
            .review_state
            .review_composer_state
            .active_comment_edit()
            .map(str::to_string);
        let comment_edit_input = self
            .review_state
            .review_composer_state
            .comment_edit_input
            .clone();
        let edit_body_empty = comment_edit_input.read(cx).value().trim().is_empty();
        let is_submitting_edit = self.review_state.is_submitting_review_comment_edit();
        let edit_error = self.review_state.review_comment_edit_error().cloned();
        let action_comment_id = self
            .review_state
            .review_comment_action_comment_id()
            .map(str::to_string);
        let action_error = self.review_state.review_comment_action_error().cloned();
        let view_entity = cx.entity().clone();
        // Collapsed threads show only a summary, so skip the diff search and markdown work
        // that scrolling past them would otherwise repeat every frame.
        let diff_preview = expanded
            .then(|| {
                review_thread_diff_preview(
                    thread,
                    self.selected.detail.files(),
                    self.selected.detail.diffs(),
                )
            })
            .flatten();
        let suggestion_context = diff_preview
            .as_ref()
            .and_then(ReviewDiffPreview::suggestion_context)
            .cloned();
        let visible_comments = if expanded {
            thread.comments.as_slice()
        } else {
            &[]
        };
        let comments = visible_comments
            .iter()
            .enumerate()
            .map(|(comment_index, comment)| {
                let markdown = self.render_overview_markdown_with_context(
                    format!("overview-thread-comment-body-{}", comment.id),
                    &comment.body,
                    suggestion_context.as_ref(),
                    cx,
                );
                render_overview_thread_comment(OverviewThreadCommentRenderState {
                    comment,
                    index: comment_index,
                    thread_id: &thread.id,
                    markdown,
                    reaction_action: reaction_action.as_ref(),
                    reaction_error: reaction_error.as_ref(),
                    active_comment_edit: active_comment_edit.as_deref(),
                    comment_edit_input: comment_edit_input.clone(),
                    edit_body_empty,
                    is_submitting_edit,
                    edit_error: edit_error.as_ref(),
                    action_comment_id: action_comment_id.as_deref(),
                    action_error: action_error.as_ref(),
                    view_entity: view_entity.clone(),
                })
            })
            .collect();

        render_overview_thread(OverviewThreadRenderState {
            thread,
            index,
            expanded,
            active_review_thread_reply: self
                .review_state
                .review_composer_state
                .active_thread_reply(),
            reply_input,
            reply_body_empty,
            is_submitting_reply: self.review_state.is_submitting_review_thread_reply(),
            reply_error: self.review_state.review_thread_reply_error(),
            action_thread_id: self.review_state.review_thread_action_thread_id(),
            action_error: self.review_state.review_thread_action_error(),
            diff_preview,
            mono_font_family: cx.theme().mono_font_family.clone(),
            comments,
            view_entity,
        })
    }

    pub(super) fn render_overview_comment_composer(
        &self,
        pr: &PullRequest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = self.overview_comment_input.clone();
        let input_empty = input.read(cx).value().trim().is_empty();
        let action_running = self.action_runtime.pull_request_action_kind()
            == Some(crate::actions::PullRequestActionKind::Comment);
        let action_error = self
            .action_runtime
            .pull_request_action_error()
            .map(str::to_string);
        let commenter = self.account.login.as_deref().unwrap_or(pr.author.as_str());

        // The avatar lines up with the one-line box and stays there as the box grows.
        render_timeline_row_with_node_offset(
            render_avatar(commenter, None, COMPOSER_AVATAR_SIZE),
            div()
                .debug_selector(|| "pull-request-overview-comment-composer".to_string())
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .debug_selector(|| "pull-request-overview-comment-input".to_string())
                        .min_h(px(COMPOSER_MIN_HEIGHT))
                        .flex()
                        .items_center()
                        .rounded_lg()
                        .border_1()
                        .border_color(color::border())
                        .bg(color::input_background())
                        .px_1()
                        .child(
                            div().flex_1().min_w_0().child(
                                Textarea::new(&input)
                                    .w_full()
                                    .appearance(false)
                                    .bordered(false),
                            ),
                        )
                        .child(
                            div()
                                .id("submit-overview-comment")
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap_1()
                                .mr_2()
                                .text_xs()
                                .text_color(color::text_muted())
                                .when(input_empty || action_running, |hint| hint.opacity(0.5))
                                .when(!input_empty && !action_running, |hint| {
                                    hint.cursor_pointer().on_click(cx.listener(
                                        |view, _, window, cx| {
                                            view.submit_overview_comment(window, cx);
                                        },
                                    ))
                                })
                                .when(action_running, |hint| hint.child("Sending…"))
                                .when(!action_running, |hint| {
                                    hint.child(render_key_hint("⌘")).child(render_key_hint("↵"))
                                }),
                        ),
                )
                .when_some(action_error, |element, error| {
                    element.child(render_inline_error(error))
                })
                .into_any_element(),
            true,
            (COMPOSER_MIN_HEIGHT - COMPOSER_AVATAR_SIZE) / 2.0,
        )
    }
}

const COMPOSER_MIN_HEIGHT: f32 = 44.0;
const COMPOSER_AVATAR_SIZE: f32 = 20.0;
