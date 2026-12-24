use crate::gpui_component::input::{InputEvent, TextareaState};
use gpui::{Context, Entity, Window};
use harbor_domain::{
    ReviewCommentRange, ReviewLineSelection, ReviewLineTarget, SubmitPullRequestReviewEvent,
};

use crate::{
    actions::PanelTab,
    pull_request_detail::{PullRequestDetailView, ReviewCommentSubmission},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReviewComposer {
    pub(crate) anchor: ReviewLineTarget,
    pub(crate) range: ReviewCommentRange,
}

pub(crate) fn review_composer_from_selection(
    anchor: &ReviewLineTarget,
    current: &ReviewLineTarget,
) -> Result<ReviewComposer, String> {
    let range = review_range_from_targets(anchor, current)?;
    let anchor = if anchor.line_index >= current.line_index {
        anchor.clone()
    } else {
        current.clone()
    };

    Ok(ReviewComposer { anchor, range })
}

pub(crate) fn review_range_from_targets(
    anchor: &ReviewLineTarget,
    current: &ReviewLineTarget,
) -> Result<ReviewCommentRange, String> {
    if anchor.hunk_index != current.hunk_index {
        return Err("Review comments can only span one contiguous diff section".to_string());
    }

    if anchor.range.path != current.range.path {
        return Err("Review comments can only span one file".to_string());
    }

    if anchor.range.side != current.range.side {
        return Err("Review comments can only span one diff side".to_string());
    }

    let (start, end) = if anchor.line_index <= current.line_index {
        (anchor, current)
    } else {
        (current, anchor)
    };
    let mut range = end.range.clone();

    if start.line_index != end.line_index {
        range.start_line = Some(start.range.line);
        range.start_side = Some(start.range.side);
    } else {
        range.start_line = None;
        range.start_side = None;
    }

    Ok(range)
}

pub(crate) struct ReviewComposerState {
    mode: ReviewComposerMode,
    pub(crate) comment_input: Entity<TextareaState>,
    pub(crate) thread_reply_input: Entity<TextareaState>,
    pub(crate) comment_edit_input: Entity<TextareaState>,
    pub(crate) pending_review_body_input: Entity<TextareaState>,
    /// A line comment whose diff was replaced under it, or that made way for another composer,
    /// with the head its lines belong to. Its text stays in `comment_input` until the composer
    /// reopens there or other lines are picked.
    detached_line_comment: Option<(ReviewLineSelection, String)>,
    /// The thread of a reply that made way for another composer. Its text stays in
    /// `thread_reply_input`.
    detached_thread_reply: Option<String>,
    /// The comment whose edit made way for another composer. Its text stays in
    /// `comment_edit_input`.
    detached_comment_edit: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ReviewComposerMode {
    Idle,
    Selecting {
        line_selection: ReviewLineSelection,
    },
    Inline {
        composer: ReviewComposer,
        line_selection: ReviewLineSelection,
        /// The head whose diff the lines belong to.
        head_sha: String,
    },
    ThreadReply {
        thread_id: String,
    },
    CommentEdit {
        comment_id: String,
    },
}

impl ReviewComposerState {
    pub(crate) fn new(
        comment_input: Entity<TextareaState>,
        thread_reply_input: Entity<TextareaState>,
        comment_edit_input: Entity<TextareaState>,
        pending_review_body_input: Entity<TextareaState>,
    ) -> Self {
        Self {
            mode: ReviewComposerMode::Idle,
            comment_input,
            thread_reply_input,
            comment_edit_input,
            pending_review_body_input,
            detached_line_comment: None,
            detached_thread_reply: None,
            detached_comment_edit: None,
        }
    }

    pub(crate) fn start_line_selection(&mut self, target: ReviewLineTarget) {
        self.set_aside();
        self.mode = ReviewComposerMode::Selecting {
            line_selection: ReviewLineSelection {
                anchor: target.clone(),
                current: target,
            },
        };
    }

    /// Returns whether that changed the selected lines.
    pub(crate) fn extend_line_selection(&mut self, target: ReviewLineTarget) -> bool {
        match &mut self.mode {
            ReviewComposerMode::Selecting { line_selection }
                if line_selection.current != target =>
            {
                line_selection.current = target;
                true
            }
            _ => false,
        }
    }

    /// Ends the line drag, if there is one.
    pub(crate) fn take_line_selection(&mut self) -> Option<ReviewLineSelection> {
        let ReviewComposerMode::Selecting { line_selection } = &self.mode else {
            return None;
        };
        let line_selection = line_selection.clone();
        self.mode = ReviewComposerMode::Idle;
        Some(line_selection)
    }

    pub(crate) fn open_inline(
        &mut self,
        composer: ReviewComposer,
        line_selection: ReviewLineSelection,
        head_sha: String,
    ) {
        self.mode = ReviewComposerMode::Inline {
            composer,
            line_selection,
            head_sha,
        };
    }

    pub(crate) fn open_thread_reply(&mut self, thread_id: String) {
        self.set_aside();
        self.detached_thread_reply = None;
        self.mode = ReviewComposerMode::ThreadReply { thread_id };
    }

    pub(crate) fn open_comment_edit(&mut self, comment_id: String) {
        self.set_aside();
        self.detached_comment_edit = None;
        self.mode = ReviewComposerMode::CommentEdit { comment_id };
    }

    /// Detaches the comment, reply or edit being written, so another composer can open without losing
    /// its text.
    fn set_aside(&mut self) {
        self.clear_line_anchored();
        match std::mem::replace(&mut self.mode, ReviewComposerMode::Idle) {
            ReviewComposerMode::ThreadReply { thread_id } => {
                self.detached_thread_reply = Some(thread_id);
            }
            ReviewComposerMode::CommentEdit { comment_id } => {
                self.detached_comment_edit = Some(comment_id);
            }
            ReviewComposerMode::Idle
            | ReviewComposerMode::Selecting { .. }
            | ReviewComposerMode::Inline { .. } => {}
        }
    }

    pub(crate) fn clear(&mut self) {
        self.mode = ReviewComposerMode::Idle;
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.mode == ReviewComposerMode::Idle
    }

    /// Closes a line selection or inline comment, whose lines belong to the diff they were
    /// picked in. The comment is only detached, so its text is not lost. A thread reply or
    /// comment edit names its thread or comment, so it stays.
    pub(crate) fn clear_line_anchored(&mut self) {
        match std::mem::replace(&mut self.mode, ReviewComposerMode::Idle) {
            ReviewComposerMode::Inline {
                line_selection,
                head_sha,
                ..
            } => self.detached_line_comment = Some((line_selection, head_sha)),
            ReviewComposerMode::Selecting { .. } => {}
            other => self.mode = other,
        }
    }

    /// The lines and head of the line comment being written, detached or not.
    pub(crate) fn line_comment_anchor(&self) -> Option<(&ReviewLineSelection, &str)> {
        match &self.mode {
            ReviewComposerMode::Inline {
                line_selection,
                head_sha,
                ..
            } => Some((line_selection, head_sha)),
            _ => self
                .detached_line_comment
                .as_ref()
                .map(|(line_selection, head_sha)| (line_selection, head_sha.as_str())),
        }
    }

    pub(crate) fn set_detached_line_comment(
        &mut self,
        detached: Option<(ReviewLineSelection, String)>,
    ) {
        self.detached_line_comment = detached;
    }

    pub(crate) fn take_detached_line_comment(&mut self) -> Option<(ReviewLineSelection, String)> {
        self.detached_line_comment.take()
    }

    /// The thread of the reply being written, detached or not.
    pub(crate) fn thread_reply_anchor(&self) -> Option<&str> {
        self.active_thread_reply()
            .or(self.detached_thread_reply.as_deref())
    }

    pub(crate) fn set_detached_thread_reply(&mut self, thread_id: String) {
        self.detached_thread_reply = Some(thread_id);
    }

    pub(crate) fn take_detached_thread_reply(&mut self) -> Option<String> {
        self.detached_thread_reply.take()
    }

    /// The comment being edited, detached or not.
    pub(crate) fn comment_edit_anchor(&self) -> Option<&str> {
        self.active_comment_edit()
            .or(self.detached_comment_edit.as_deref())
    }

    pub(crate) fn take_detached_comment_edit(&mut self) -> Option<String> {
        self.detached_comment_edit.take()
    }

    pub(crate) fn inline_composer(&self) -> Option<&ReviewComposer> {
        match &self.mode {
            ReviewComposerMode::Inline { composer, .. } => Some(composer),
            ReviewComposerMode::Idle
            | ReviewComposerMode::Selecting { .. }
            | ReviewComposerMode::ThreadReply { .. }
            | ReviewComposerMode::CommentEdit { .. } => None,
        }
    }

    pub(crate) fn line_selection(&self) -> Option<&ReviewLineSelection> {
        match &self.mode {
            ReviewComposerMode::Selecting { line_selection }
            | ReviewComposerMode::Inline { line_selection, .. } => Some(line_selection),
            ReviewComposerMode::Idle
            | ReviewComposerMode::ThreadReply { .. }
            | ReviewComposerMode::CommentEdit { .. } => None,
        }
    }

    pub(crate) fn active_thread_reply(&self) -> Option<&str> {
        match &self.mode {
            ReviewComposerMode::ThreadReply { thread_id } => Some(thread_id.as_str()),
            ReviewComposerMode::Idle
            | ReviewComposerMode::Selecting { .. }
            | ReviewComposerMode::Inline { .. }
            | ReviewComposerMode::CommentEdit { .. } => None,
        }
    }

    pub(crate) fn active_comment_edit(&self) -> Option<&str> {
        match &self.mode {
            ReviewComposerMode::CommentEdit { comment_id } => Some(comment_id.as_str()),
            ReviewComposerMode::Idle
            | ReviewComposerMode::Selecting { .. }
            | ReviewComposerMode::Inline { .. }
            | ReviewComposerMode::ThreadReply { .. } => None,
        }
    }

    /// Ends the edit of a comment, detached or not. Returns whether it was open.
    pub(crate) fn finish_comment_edit(&mut self, comment_id: &str) -> bool {
        self.detached_comment_edit.take_if(|id| id == comment_id);
        let is_open = self.active_comment_edit() == Some(comment_id);
        if is_open {
            self.clear();
        }
        is_open
    }
}

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn start_review_line_selection(
        &mut self,
        target: ReviewLineTarget,
        cx: &mut Context<Self>,
    ) {
        // Comments anchor to the pull request's head, and a commit's line numbers differ.
        if self.showing_commit_diff() {
            self.set_status("Show all changes to comment on a line".to_string(), cx);
            return;
        }
        self.review_state
            .review_composer_state
            .start_line_selection(target);
        self.review_state.clear_review_comment_error();
        self.active_tab = PanelTab::Diff;
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn extend_review_line_selection(
        &mut self,
        target: ReviewLineTarget,
        cx: &mut Context<Self>,
    ) {
        if self
            .review_state
            .review_composer_state
            .extend_line_selection(target)
        {
            cx.notify();
        }
    }

    pub(in crate::pull_request_detail) fn finish_review_line_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selection) = self
            .review_state
            .review_composer_state
            .take_line_selection()
        else {
            return;
        };

        match review_composer_from_selection(&selection.anchor, &selection.current) {
            Ok(composer) => {
                let head_sha = self
                    .selected_pull_request()
                    .map(|pull_request| pull_request.head_sha.clone())
                    .unwrap_or_default();
                let state = &mut self.review_state.review_composer_state;
                let detached = state.take_detached_line_comment();
                state.comment_input.update(cx, |input, cx| {
                    if detached.is_none() {
                        input.set_value("", window, cx);
                    }
                    input.focus(window, cx);
                });
                state.open_inline(composer, selection, head_sha);
                self.review_state.clear_review_comment_error();
            }
            Err(message) => {
                self.review_state.review_composer_state.clear();
                self.reject_review_comment(message, cx);
                self.reopen_detached_composer(cx);
            }
        }

        self.sync_diff_list_items(cx);
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn cancel_review_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.review_state.clear_composer();
        self.review_state
            .review_composer_state
            .comment_input
            .update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
        self.reopen_detached_composer(cx);
        self.sync_diff_list_items(cx);
        cx.notify();
    }

    pub(in crate::pull_request_detail) fn on_review_input_event(
        &mut self,
        input: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter {
                secondary: true, ..
            } => self.submit_review_input(input, window, cx),
            _ => {}
        }
    }

    fn submit_review_input(
        &mut self,
        input: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = &self.review_state.review_composer_state;
        if *input == composer.comment_input {
            let submission = if self.selected.reviews.has_pending_review() {
                ReviewCommentSubmission::AddToReview
            } else {
                ReviewCommentSubmission::StartReview
            };
            self.submit_review_comment(submission, cx);
        } else if *input == composer.thread_reply_input {
            if let Some(thread_id) = composer.active_thread_reply().map(str::to_string) {
                self.submit_review_thread_reply(thread_id, cx);
            }
        } else if *input == composer.comment_edit_input {
            if let Some(comment_id) = composer.active_comment_edit().map(str::to_string) {
                self.submit_review_comment_edit(comment_id, cx);
            }
        } else if *input == composer.pending_review_body_input {
            // Approving is hard to take back, so the shortcut only ever comments.
            self.submit_pending_pull_request_review(
                SubmitPullRequestReviewEvent::Comment,
                None,
                window,
                cx,
            );
        }
    }

    pub(in crate::pull_request_detail) fn on_review_action_comment_input_event(
        &mut self,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter {
                secondary: true, ..
            } => self.submit_review_action_comment_dialog(window, cx),
            _ => {}
        }
    }

    pub(in crate::pull_request_detail) fn on_overview_comment_input_event(
        &mut self,
        input: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            event,
            InputEvent::PressEnter {
                secondary: true,
                ..
            }
        ) {
            self.submit_overview_comment(window, cx);
        } else {
            self.on_review_input_event(input, event, window, cx);
        }
    }

    pub(in crate::pull_request_detail) fn on_description_input_event(
        &mut self,
        input: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            event,
            InputEvent::PressEnter {
                secondary: true,
                ..
            }
        ) {
            self.save_pull_request_description(window, cx);
        } else {
            self.on_review_input_event(input, event, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use harbor_domain::ReviewSide;

    use super::*;

    #[test]
    fn review_composer_modes_are_mutually_exclusive() {
        let target = ReviewLineTarget {
            hunk_index: 0,
            line_index: 1,
            range: ReviewCommentRange {
                path: "src/lib.rs".to_string(),
                line: 10,
                side: ReviewSide::Right,
                start_line: None,
                start_side: None,
            },
        };
        let selection = ReviewLineSelection {
            anchor: target.clone(),
            current: target.clone(),
        };
        let composer = ReviewComposer {
            anchor: target,
            range: selection.current.range.clone(),
        };

        let modes = [
            ReviewComposerMode::Idle,
            ReviewComposerMode::Selecting {
                line_selection: selection.clone(),
            },
            ReviewComposerMode::Inline {
                composer,
                line_selection: selection,
                head_sha: "abc123".to_string(),
            },
            ReviewComposerMode::ThreadReply {
                thread_id: "thread-1".to_string(),
            },
            ReviewComposerMode::CommentEdit {
                comment_id: "comment-1".to_string(),
            },
        ];

        for mode in modes {
            let active_count = [
                matches!(mode, ReviewComposerMode::Selecting { .. }),
                matches!(mode, ReviewComposerMode::Inline { .. }),
                matches!(mode, ReviewComposerMode::ThreadReply { .. }),
                matches!(mode, ReviewComposerMode::CommentEdit { .. }),
            ]
            .into_iter()
            .filter(|active| *active)
            .count();
            assert!(active_count <= 1);
        }
    }
}
