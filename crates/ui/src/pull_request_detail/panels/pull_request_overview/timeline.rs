use crate::gpui_component::{Icon, Sizable};
use gpui::{AnyElement, IntoElement, div, prelude::*, px};
use harbor_domain::PullRequestReviewState;

use crate::{
    icons::Octicon,
    visual::{Tone, color, tone_colors},
};

use crate::pull_request_detail::overview_model::OverviewTimelineMessage;

pub(super) fn overview_review_state(
    state: PullRequestReviewState,
) -> (&'static str, &'static str, Octicon, Tone) {
    match state {
        PullRequestReviewState::Pending => {
            ("started a review", "Pending", Octicon::Clock, Tone::Warning)
        }
        PullRequestReviewState::Commented => {
            ("reviewed changes", "Commented", Octicon::Eye, Tone::Info)
        }
        PullRequestReviewState::Approved => (
            "approved changes",
            "Approved",
            Octicon::Check,
            Tone::Success,
        ),
        PullRequestReviewState::ChangesRequested => (
            "requested changes",
            "Changes requested",
            Octicon::X,
            Tone::Danger,
        ),
        PullRequestReviewState::Dismissed => (
            "had a review dismissed",
            "Dismissed",
            Octicon::Skip,
            Tone::Neutral,
        ),
    }
}

pub(super) fn render_timeline_message(message: &OverviewTimelineMessage) -> AnyElement {
    let (node, label, text_color) = match message {
        OverviewTimelineMessage::Empty => (
            Icon::new(Octicon::CommentDiscussion)
                .xsmall()
                .text_color(color::text_muted())
                .into_any_element(),
            "No comments or reviews yet".to_string(),
            color::text_muted(),
        ),
        OverviewTimelineMessage::Error(error) => (
            Icon::new(Octicon::Alert)
                .xsmall()
                .text_color(color::danger())
                .into_any_element(),
            error.clone(),
            color::danger(),
        ),
    };

    render_timeline_row(
        div()
            .size(px(24.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(color::border())
            .bg(color::panel_background())
            .child(node)
            .into_any_element(),
        div()
            .w_full()
            .min_h(px(24.0))
            .flex()
            .items_center()
            .text_xs()
            .text_color(text_color)
            .child(label)
            .into_any_element(),
        true,
    )
}

pub(super) fn render_timeline_row(
    node: AnyElement,
    content: AnyElement,
    show_tail: bool,
) -> AnyElement {
    render_timeline_row_with_node_offset(node, content, show_tail, 0.0)
}

pub(super) fn render_timeline_row_with_node_offset(
    node: AnyElement,
    content: AnyElement,
    show_tail: bool,
    node_top: f32,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_stretch()
        .child(
            div()
                .relative()
                .w(px(36.0))
                .flex_none()
                .flex()
                .justify_center()
                .when(show_tail, |element| {
                    element.child(
                        div()
                            .absolute()
                            .top(px(12.0 + node_top))
                            .bottom(px(-12.0))
                            .left(px(17.5))
                            .w(px(1.0))
                            .bg(color::border_strong()),
                    )
                })
                .child(div().pt(px(node_top)).child(node)),
        )
        .child(div().w_full().min_w_0().flex_1().pb_3().child(content))
        .into_any_element()
}

pub(super) fn render_timeline_icon(icon: Octicon, tone: Tone) -> AnyElement {
    let colors = tone_colors(tone);

    div()
        .size(px(24.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(color::border())
        .bg(colors.background)
        .child(Icon::new(icon).xsmall().text_color(colors.text))
        .into_any_element()
}
