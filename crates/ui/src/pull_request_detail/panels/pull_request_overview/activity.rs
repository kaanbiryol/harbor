use crate::gpui_component::input::Textarea;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};
use harbor_domain::{PullRequest, ReviewThread};

use crate::{
    palette::render_key_hint,
    pull_request_detail::{
        PullRequestDetailView,
        panels::{
            ReviewDiffPreview, ReviewRowFrameState, ReviewSuggestionContext,
            render_review_markdown_body_with_context, render_review_markdown_state,
            review::thread_chrome::ReviewCommentListRenderState, review_markdown_has_suggestion,
            review_thread_diff_preview,
        },
    },
    visual::color,
};

use super::{thread::*, timeline::*};
use crate::people::render_avatar;

impl PullRequestDetailView {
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
            .selected
            .reviews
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

    pub(super) fn render_overview_thread_event(
        &mut self,
        thread: &ReviewThread,
        index: usize,
        expanded: bool,
        row_frame: &ReviewRowFrameState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
            .and_then(ReviewDiffPreview::suggestion_context);
        let visible_comments = if expanded {
            thread.comments.as_slice()
        } else {
            &[]
        };
        let markdowns = visible_comments
            .iter()
            .map(|comment| {
                self.render_overview_markdown_with_context(
                    format!("overview-thread-comment-body-{}", comment.id),
                    &comment.body,
                    suggestion_context,
                    cx,
                )
            })
            .collect::<Vec<_>>();

        let review_state = &self.review_state;
        let composer = &review_state.review_composer_state;
        let comment_list = ReviewCommentListRenderState {
            active_review_comment_edit: composer.active_comment_edit(),
            review_comment_edit_input: composer.comment_edit_input.clone(),
            edit_body_empty: row_frame.review_comment_edit_body_empty,
            is_submitting_edit: review_state.is_submitting_review_comment_edit(),
            edit_error: review_state.review_comment_edit_error(),
            action_comment_id: review_state.review_comment_action_comment_id(),
            reaction_action: review_state.review_reaction_action(),
            view_entity: view_entity.clone(),
        };
        let comments = visible_comments
            .iter()
            .zip(markdowns)
            .enumerate()
            .map(|(comment_index, (comment, markdown))| {
                render_overview_thread_comment(OverviewThreadCommentRenderState {
                    comment,
                    index: comment_index,
                    thread_id: &thread.id,
                    markdown,
                    comments: &comment_list,
                })
            })
            .collect();

        render_overview_thread(OverviewThreadRenderState {
            thread,
            index,
            expanded,
            active_review_thread_reply: composer.active_thread_reply(),
            reply_input: composer.thread_reply_input.clone(),
            reply_body_empty: row_frame.review_thread_reply_body_empty,
            is_submitting_reply: review_state.is_submitting_review_thread_reply(),
            reply_error: review_state.review_thread_reply_error(),
            action_thread_id: review_state.review_thread_action_thread_id(),
            diff_preview,
            mono_font_family: row_frame.mono_font_family.clone(),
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
        let commenter = self.context.login.as_deref().unwrap_or(pr.author.as_str());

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
                .into_any_element(),
            true,
            (COMPOSER_MIN_HEIGHT - COMPOSER_AVATAR_SIZE) / 2.0,
        )
    }
}

const COMPOSER_MIN_HEIGHT: f32 = 44.0;
const COMPOSER_AVATAR_SIZE: f32 = 20.0;
