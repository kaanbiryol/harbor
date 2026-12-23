use crate::gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::Textarea,
};
use gpui::{Context, IntoElement, div, prelude::*};
use harbor_domain::SubmitPullRequestReviewEvent;

use crate::{
    labels::count_label,
    pull_request_detail::{PendingReviewSession, PullRequestDetailView},
    visual::color,
    widgets::{
        palette_overlay::render_submit_key_hint, render_composer_frame, render_inline_error,
    },
};

fn pending_review_label(comment_count: usize) -> String {
    match comment_count {
        0 => "Pending review".to_string(),
        count => format!(
            "Pending review · {}",
            count_label(count, "comment", "comments")
        ),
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

        let submit_button = |id: &'static str, label: &'static str, event, disabled| {
            Button::new(id)
                .label(label)
                .small()
                .loading(submitting)
                .disabled(disabled)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.submit_pending_pull_request_review(event, None, window, cx);
                }))
        };

        div().pt_3().child(
            render_composer_frame()
                .child(
                    Textarea::new(&body_input)
                        .w_full()
                        .appearance(false)
                        .bordered(false),
                )
                .when_some(
                    self.review_state.pending_review_error().map(str::to_string),
                    |element, error| element.child(render_inline_error(error).px_2p5().pb_2()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .pl_2p5()
                        .pr_1()
                        .pb_1p5()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(color::text_muted())
                                .child(pending_review_label(pending_review.comment_count)),
                        )
                        .child(
                            submit_button(
                                "submit-pending-comment",
                                "Comment",
                                SubmitPullRequestReviewEvent::Comment,
                                comment_submit_disabled,
                            )
                            .child(render_submit_key_hint())
                            .ghost()
                            .tooltip("Submit as a pull request comment"),
                        )
                        .child(
                            submit_button(
                                "submit-pending-request-changes",
                                "Request changes",
                                SubmitPullRequestReviewEvent::RequestChanges,
                                submitting,
                            )
                            .ghost()
                            .tooltip("Submit review and request changes"),
                        )
                        .child(
                            submit_button(
                                "submit-pending-approve",
                                "Approve",
                                SubmitPullRequestReviewEvent::Approve,
                                submitting,
                            )
                            .outline(),
                        ),
                ),
        )
    }
}
