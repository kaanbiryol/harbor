use crate::gpui_component::{
    Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    input::Textarea,
};
use gpui::{Context, IntoElement, div, prelude::*};
use harbor_domain::SubmitPullRequestReviewEvent;

use crate::{
    pull_request_detail::{PendingReviewSession, PullRequestDetailView},
    visual::color,
};

fn pending_review_comment_count_label(comment_count: usize) -> String {
    match comment_count {
        0 => "pending comments".to_string(),
        1 => "1 pending comment".to_string(),
        count => format!("{count} pending comments"),
    }
}

impl PullRequestDetailView {
    pub(super) fn render_pending_review_bar(
        &self,
        pending_review: PendingReviewSession,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let body_input = self
            .review_state
            .review_composer_state
            .pending_review_body_input
            .clone();
        let submitting = self.review_state.is_submitting_pending_review();
        let body_empty = self
            .review_state
            .review_composer_state
            .pending_review_body_input
            .read(cx)
            .value()
            .trim()
            .is_empty();
        let comment_submit_disabled =
            submitting || (pending_review.comment_count == 0 && body_empty);

        div().pt_3().child(
            div()
                .border_1()
                .border_color(color::border_strong())
                .bg(color::row_selected_subtle())
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .child(
                            div()
                                .font_medium()
                                .text_color(color::text_primary())
                                .child("pending review"),
                        )
                        .child(div().text_color(color::accent()).child(
                            pending_review_comment_count_label(pending_review.comment_count),
                        )),
                )
                .child(
                    div().pt_2().child(
                        Textarea::new(&body_input)
                            .w_full()
                            .appearance(false)
                            .bordered(true),
                    ),
                )
                .child(
                    div()
                        .pt_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("submit-pending-approve")
                                .label("Approve")
                                .small()
                                .primary()
                                .loading(submitting)
                                .disabled(submitting)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.submit_pending_pull_request_review(
                                        SubmitPullRequestReviewEvent::Approve,
                                        None,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("submit-pending-comment")
                                .label("Comment")
                                .small()
                                .outline()
                                .tooltip("Submit as a pull request comment")
                                .loading(submitting)
                                .disabled(comment_submit_disabled)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.submit_pending_pull_request_review(
                                        SubmitPullRequestReviewEvent::Comment,
                                        None,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("submit-pending-request-changes")
                                .label("Request changes")
                                .small()
                                .outline()
                                .tooltip("Submit review and request changes")
                                .loading(submitting)
                                .disabled(submitting)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.submit_pending_pull_request_review(
                                        SubmitPullRequestReviewEvent::RequestChanges,
                                        None,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
                .when_some(
                    self.review_state.pending_review_error().map(str::to_string),
                    |element, error| {
                        element.child(
                            div()
                                .pt_2()
                                .text_xs()
                                .text_color(color::danger())
                                .child(error),
                        )
                    },
                ),
        )
    }
}
