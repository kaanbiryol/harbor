use gpui::{AnyElement, IntoElement, div, prelude::*, px};
use harbor_domain::ReviewComment;

use crate::{
    people::{render_author_link, render_avatar},
    pull_request_detail::panels::{
        ReviewCommentContentState, render_review_comment_content,
        review::thread_chrome::ReviewCommentListRenderState,
        review_markdown::{ReviewSuggestionContext, render_review_markdown_body_with_context},
    },
    visual::color,
};

pub(super) struct ReviewCommentRenderState<'a> {
    pub(super) comment: &'a ReviewComment,
    pub(super) thread_id: &'a str,
    pub(super) is_reply: bool,
    pub(super) show_thread_rail: bool,
    pub(super) thread_resolved: bool,
    pub(super) suggestion_context: Option<&'a ReviewSuggestionContext>,
    pub(super) comments: &'a ReviewCommentListRenderState<'a>,
}

pub(super) fn render_review_comment_inline(state: ReviewCommentRenderState<'_>) -> AnyElement {
    let ReviewCommentRenderState {
        comment,
        thread_id,
        is_reply,
        show_thread_rail,
        thread_resolved,
        suggestion_context,
        comments,
    } = state;
    let author_color = if thread_resolved {
        color::text_muted()
    } else {
        color::text_primary()
    };
    let thread_rail_color = if thread_resolved {
        color::border_subtle()
    } else {
        color::border()
    };

    div()
        .pt_2()
        .when(is_reply, |element| element.mt_1())
        .flex()
        .gap_2()
        .child(render_review_comment_gutter(
            comment,
            show_thread_rail,
            thread_rail_color,
        ))
        .child(render_review_comment_content(ReviewCommentContentState {
            comment,
            thread_id,
            author: render_author_link(
                format!("review-comment-author-link-{}", comment.id),
                comment.author.clone(),
                author_color,
            )
            .into_any_element(),
            body: render_review_markdown_body_with_context(
                format!("review-comment-body-{}", comment.id),
                &comment.body,
                suggestion_context,
            )
            .into_any_element(),
            dimmed: thread_resolved,
            comments,
        }))
        .into_any_element()
}

fn render_review_comment_gutter(
    comment: &ReviewComment,
    show_thread_rail: bool,
    rail_color: gpui::Rgba,
) -> impl IntoElement {
    div()
        .relative()
        .min_h(px(28.0))
        .w(px(20.0))
        .flex_none()
        .child(div().mt(px(1.0)).flex_none().child(render_avatar(
            &comment.author,
            comment.author_avatar_url.as_deref(),
            20.0,
        )))
        .when(show_thread_rail, |element| {
            element.child(
                div()
                    .absolute()
                    .top(px(24.0))
                    .bottom(px(-8.0))
                    .left(px(9.0))
                    .w(px(2.0))
                    .bg(rail_color),
            )
        })
}
