use crate::gpui_component::{Icon, StyledExt};
use gpui::{AnyElement, Context, div, prelude::*, px};
use harbor_domain::{
    PullRequest, PullRequestComment, PullRequestCommit, PullRequestReview, short_commit_sha,
};

use crate::{
    icons::Octicon,
    labels::count_label,
    people::{render_avatar, render_profile_name, render_time_metadata},
    pull_request_detail::PullRequestDetailView,
    visual::{Tone, color, font, tone_colors},
    widgets::render_status_indicator,
};

pub(super) fn render_overview_commit_event(
    commit: &PullRequestCommit,
    index: usize,
    cx: &mut Context<PullRequestDetailView>,
) -> AnyElement {
    let subject = commit.subject().to_string();
    let short_sha = short_commit_sha(&commit.sha).to_string();
    let sha = commit.sha.clone();

    render_timeline_row(
        render_small_node(
            div()
                .size(px(6.0))
                .rounded_full()
                .border_1()
                .border_color(color::text_muted()),
            color::elevated_background(),
        ),
        div()
            .debug_selector({
                let sha = commit.sha.clone();
                move || format!("overview-commit-{sha}")
            })
            .id(("overview-commit", index))
            .group("overview-commit-row")
            .w_full()
            .min_w_0()
            .h(px(20.0))
            .flex()
            .items_center()
            .gap_1p5()
            .text_sm()
            .text_color(color::text_muted())
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.select_commit(sha.clone(), cx);
            }))
            .child(div().flex_none().child("Pushed"))
            .child(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .truncate()
                    .text_color(color::text_secondary())
                    .child(subject),
            )
            .child(
                div()
                    .flex_none()
                    .px_1()
                    .rounded_xs()
                    .text_xs()
                    .font_family(font::MONO)
                    .group_hover("overview-commit-row", |style| {
                        style.text_color(color::accent()).bg(color::row_hover())
                    })
                    .child(short_sha),
            )
            .when_some(commit.authored_at, |element, authored_at| {
                element.child("·").child(
                    render_time_metadata(
                        format!("overview-commit-time-{}", commit.sha),
                        authored_at,
                        None,
                        color::text_muted(),
                    )
                    .text_sm(),
                )
            })
            .into_any_element(),
        true,
    )
}

pub(super) fn render_overview_opened_event(pr: &PullRequest) -> Option<AnyElement> {
    let created_at = pr.created_at?;
    Some(render_timeline_row(
        render_avatar(&pr.author, pr.author_avatar_url.as_deref(), 20.0),
        div()
            .h(px(20.0))
            .flex()
            .items_center()
            .gap_1p5()
            .text_sm()
            .text_color(color::text_muted())
            .child(
                render_profile_name(format!("overview-opened-author-{}", pr.number), &pr.author)
                    .font_medium(),
            )
            .child("opened this pull request")
            .child("·")
            .child(
                render_time_metadata(
                    format!("overview-opened-time-{}", pr.number),
                    created_at,
                    None,
                    color::text_muted(),
                )
                .text_sm(),
            )
            .into_any_element(),
        false,
    ))
}

pub(super) fn render_overview_checks_event(pr: &PullRequest) -> Option<AnyElement> {
    let checks = pr.checks_summary;
    let (label, tone, icon) = if checks.failed > 0 {
        (
            format!("{} failed", count_label(checks.failed, "check", "checks")),
            Tone::Danger,
            Octicon::X,
        )
    } else if checks.pending > 0 {
        (
            format!("{} running", count_label(checks.pending, "check", "checks")),
            Tone::Warning,
            Octicon::Clock,
        )
    } else if checks.passed > 0 {
        (
            format!(
                "All {} passed",
                count_label(checks.passed, "check", "checks")
            ),
            Tone::Success,
            Octicon::Check,
        )
    } else {
        return None;
    };
    let colors = tone_colors(tone);

    Some(render_timeline_row(
        render_small_node(
            Icon::new(icon).size(px(11.0)).text_color(colors.text),
            colors.background,
        ),
        div()
            .h(px(20.0))
            .flex()
            .items_center()
            .gap_1p5()
            .text_sm()
            .text_color(color::text_muted())
            .child(label)
            // Check results carry no time, so the commit they ran on dates the row instead.
            .child("on")
            .child(
                div()
                    .text_xs()
                    .font_family(font::MONO)
                    .child(short_commit_sha(&pr.head_sha).to_string()),
            )
            .into_any_element(),
        true,
    ))
}

fn render_small_node(child: impl IntoElement, background: gpui::Rgba) -> AnyElement {
    div()
        .size(px(20.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(background)
        .child(child)
        .into_any_element()
}

use super::timeline::{overview_review_state, render_timeline_icon, render_timeline_row};

pub(super) fn render_overview_comment_event(
    comment: &PullRequestComment,
    index: usize,
    markdown: AnyElement,
) -> AnyElement {
    render_timeline_row(
        render_avatar(&comment.author, comment.author_avatar_url.as_deref(), 24.0),
        div()
            .id(("overview-comment", index))
            .w_full()
            .min_w_0()
            .rounded_md()
            .border_1()
            .border_color(color::border())
            .bg(color::content_background())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(color::border_subtle())
                    .text_xs()
                    .child(
                        render_profile_name(
                            format!("overview-comment-author-{}", comment.id),
                            &comment.author,
                        )
                        .font_semibold(),
                    )
                    .child(div().text_color(color::text_muted()).child("commented"))
                    .child(render_time_metadata(
                        format!("overview-comment-time-{}", comment.id),
                        comment.created_at,
                        comment.updated_at,
                        color::text_muted(),
                    )),
            )
            .child(
                div()
                    .px_3()
                    .py_3()
                    .text_sm()
                    .text_color(color::text_secondary())
                    .child(markdown),
            )
            .into_any_element(),
        true,
    )
}

pub(super) fn render_overview_review_event(
    review: &PullRequestReview,
    index: usize,
    markdown: Option<AnyElement>,
) -> AnyElement {
    let selector = format!("overview-review-{}", review.id);
    let (action, status, icon, tone) = overview_review_state(review.state);
    let colors = tone_colors(tone);

    render_timeline_row(
        render_timeline_icon(Octicon::Eye, tone),
        div()
            .debug_selector(move || selector.clone())
            .id(("overview-review", index))
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .min_h(px(24.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .child(
                                render_profile_name(
                                    format!("overview-review-author-{}", review.id),
                                    &review.author,
                                )
                                .font_semibold(),
                            )
                            .child(div().text_color(color::text_secondary()).child(action))
                            .map(|element| match review.submitted_at {
                                Some(submitted_at) => element.child(render_time_metadata(
                                    format!("overview-review-time-{}", review.id),
                                    submitted_at,
                                    None,
                                    color::text_muted(),
                                )),
                                None => element.child(
                                    div()
                                        .text_xs()
                                        .text_color(color::text_muted())
                                        .child("not submitted"),
                                ),
                            }),
                    )
                    .child(render_status_indicator(
                        "overview-review-state",
                        icon,
                        tone,
                        status,
                    )),
            )
            .when_some(markdown, |element, markdown| {
                element.child(
                    div()
                        .rounded_md()
                        .border_1()
                        .border_color(color::border())
                        .bg(colors.background)
                        .px_3()
                        .py_2()
                        .text_sm()
                        .text_color(color::text_secondary())
                        .child(markdown),
                )
            })
            .into_any_element(),
        true,
    )
}
