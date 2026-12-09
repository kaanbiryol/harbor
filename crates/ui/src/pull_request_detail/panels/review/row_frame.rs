use crate::gpui_component::{ActiveTheme, input::TextareaState};
use gpui::{App, Entity, SharedString};

use crate::pull_request_detail::PullRequestDetailView;

/// Values that are identical for every review row in a frame, computed once per render
/// instead of once per row because reading the textarea values walks their buffers.
#[derive(Clone)]
pub(crate) struct ReviewRowFrameState {
    pub(crate) review_comment_body_empty: bool,
    pub(crate) review_thread_reply_body_empty: bool,
    pub(crate) review_comment_edit_body_empty: bool,
    pub(crate) mono_font_family: SharedString,
}

impl ReviewRowFrameState {
    pub(crate) fn new(view: &PullRequestDetailView, cx: &App) -> Self {
        let composer = &view.review_state.review_composer_state;
        let is_empty = |input: &Entity<TextareaState>| input.read(cx).value().trim().is_empty();
        Self {
            review_comment_body_empty: is_empty(&composer.comment_input),
            review_thread_reply_body_empty: is_empty(&composer.thread_reply_input),
            review_comment_edit_body_empty: is_empty(&composer.comment_edit_input),
            mono_font_family: cx.theme().mono_font_family.clone(),
        }
    }
}
