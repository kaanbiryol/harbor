//! What the view keeps of each pull request that is not on screen, so returning to one resumes
//! where the reader left it: the tab and the rows it was scrolled to, and unsent drafts.
//!
//! The open pull request's drafts live in the inputs and its place in the lists. Both are
//! parked here when another pull request takes the screen.

use std::collections::HashMap;

use gpui::{App, Context, Entity, ListOffset, ListState, ScrollStrategy, Window, px};
use harbor_domain::{
    PullRequest, PullRequestRef,
    in_progress::{
        CommentEditDraft, DescriptionDraft, DiffLinePlace, DiffPlace, LineCommentDraft, ListPlace,
        PanelTab, PullRequestDrafts, PullRequestResume, ReadingPlace, ThreadReplyDraft,
        ViewedFiles,
    },
};

use super::{
    DescriptionEdit, PullRequestDetailView,
    panels::{DiffListItem, diff_file_item_index, review_line_target_for_line},
    reviews::review_composer_from_selection,
};
use crate::gpui_component::input::TextareaState;

#[derive(Default)]
pub(super) struct ResumeState {
    parked: HashMap<PullRequestRef, PullRequestResume>,
    /// The inputs still hold the previous pull request's text. Changing it needs the window, so
    /// it happens just after the pull request changes.
    drafts_pending: bool,
    /// Where to scroll once the rows are there.
    pending_diff: Option<DiffPlace>,
    pending_list: Option<(PanelTab, ListPlace)>,
}

impl PullRequestDetailView {
    /// What resuming `pull_request` needs, whether or not it is the open one.
    pub(crate) fn resume_of(&self, pull_request: &PullRequestRef, cx: &App) -> PullRequestResume {
        let parked = self.resume.parked.get(pull_request);
        if !self.is_open_pull_request(pull_request) {
            return parked.cloned().unwrap_or_default();
        }
        PullRequestResume {
            place: self.reading_place(),
            drafts: if self.resume.drafts_pending {
                parked
                    .map(|parked| parked.drafts.clone())
                    .unwrap_or_default()
            } else {
                self.drafts_in_inputs(cx)
            },
        }
    }

    pub(crate) fn has_unsent_draft(&self, pull_request: &PullRequestRef, cx: &App) -> bool {
        if self.is_open_pull_request(pull_request) && !self.resume.drafts_pending {
            return !self.drafts_in_inputs(cx).is_empty();
        }
        self.resume
            .parked
            .get(pull_request)
            .is_some_and(|parked| !parked.drafts.is_empty())
    }

    /// Such as "Diff, report.rs:52".
    pub(crate) fn place_label(&self, pull_request: &PullRequestRef) -> String {
        if self.is_open_pull_request(pull_request) {
            return self.reading_place().label();
        }
        self.resume.parked.get(pull_request).map_or_else(
            || ReadingPlace::default().label(),
            |parked| parked.place.label(),
        )
    }

    /// `None` while the pull request's own files are not loaded.
    pub(crate) fn viewed_files(&self) -> Option<ViewedFiles> {
        let total = self.selected.detail.files().len();
        (total > 0 && !self.showing_commit_diff()).then(|| ViewedFiles {
            viewed: self.reviewed_file_paths().len(),
            total,
        })
    }

    /// Takes what an earlier run of the app stored. Whatever was typed since is newer.
    pub(crate) fn restore_resumes(
        &mut self,
        stored: impl IntoIterator<Item = (PullRequestRef, PullRequestResume)>,
        cx: &mut Context<Self>,
    ) {
        for (pull_request, resume) in stored {
            if self.is_open_pull_request(&pull_request) {
                if !self.has_unsent_draft(&pull_request, cx) {
                    self.resume.parked.insert(pull_request, resume);
                    self.load_parked_drafts(cx);
                }
            } else {
                self.resume.parked.entry(pull_request).or_insert(resume);
            }
        }
    }

    pub(crate) fn discard_drafts(&mut self, pull_request: &PullRequestRef, cx: &mut Context<Self>) {
        if let Some(parked) = self.resume.parked.get_mut(pull_request) {
            parked.drafts = PullRequestDrafts::default();
        }
        if self.is_open_pull_request(pull_request) {
            self.load_parked_drafts(cx);
        }
    }

    /// Puts away the open pull request's drafts and place. Call it before the view takes
    /// another pull request, and `resume_open_pull_request` after.
    pub(super) fn park_open_pull_request(&mut self, cx: &App) {
        let Some(pull_request) = self.selected_pull_request().map(PullRequest::reference) else {
            return;
        };
        let resume = self.resume_of(&pull_request, cx);
        self.resume.parked.insert(pull_request, resume);
    }

    pub(super) fn resume_open_pull_request(&mut self, cx: &mut Context<Self>) {
        let place = self
            .selected_pull_request()
            .and_then(|open| self.resume.parked.get(&open.reference()))
            .map(|parked| parked.place.clone())
            .unwrap_or_default();
        self.active_tab = place.tab;
        self.resume.pending_diff = place.diff;
        self.resume.pending_list = place.list.map(|list| (place.tab, list));
        self.load_parked_drafts(cx);
    }

    pub(super) fn forget_resumes(&mut self, cx: &mut Context<Self>) {
        self.resume = ResumeState::default();
        self.load_parked_drafts(cx);
    }

    /// Edits the drafts of a pull request that is not the open one.
    pub(super) fn update_parked_drafts(
        &mut self,
        pull_request: &PullRequestRef,
        update: impl FnOnce(&mut PullRequestDrafts),
    ) {
        if let Some(parked) = self.resume.parked.get_mut(pull_request) {
            update(&mut parked.drafts);
        }
    }

    /// Returns a comment or reply that failed to post to its pull request. Where another
    /// composer is open it waits for that one to close, unless newer text took its input.
    pub(super) fn return_composer_draft(
        &mut self,
        pull_request: &PullRequestRef,
        put_back: impl FnOnce(&mut PullRequestDrafts),
        cx: &mut Context<Self>,
    ) {
        let open = self.is_open_pull_request(pull_request);
        if open && !self.resume.drafts_pending && !self.review_state.review_composer_state.is_idle()
        {
            let mut returned = PullRequestDrafts::default();
            put_back(&mut returned);
            self.defer_in_window(cx, |view, window, cx| {
                view.detach_returned_drafts(returned, window, cx);
            });
            return;
        }
        let mut resume = self.resume_of(pull_request, cx);
        put_back(&mut resume.drafts);
        self.resume.parked.insert(pull_request.clone(), resume);
        if open {
            self.load_parked_drafts(cx);
        }
    }

    fn detach_returned_drafts(
        &mut self,
        returned: PullRequestDrafts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = &mut self.review_state.review_composer_state;
        if let Some(draft) = returned.line_comment
            && composer.line_comment_anchor().is_none()
        {
            composer.set_detached_line_comment(Some((draft.selection, draft.head_sha)));
            composer
                .comment_input
                .update(cx, |input, cx| input.set_value(draft.body, window, cx));
        }
        if let Some(draft) = returned.thread_reply
            && composer.thread_reply_anchor().is_none()
        {
            composer.set_detached_thread_reply(draft.thread_id);
            composer
                .thread_reply_input
                .update(cx, |input, cx| input.set_value(draft.body, window, cx));
        }
    }

    fn drafts_in_inputs(&self, cx: &App) -> PullRequestDrafts {
        let text = |input: &Entity<TextareaState>| {
            Some(input.read(cx).value().to_string()).filter(|text| !text.trim().is_empty())
        };
        let composer = &self.review_state.review_composer_state;

        PullRequestDrafts {
            comment: text(&self.overview_comment_input).unwrap_or_default(),
            review_summary: text(&composer.pending_review_body_input).unwrap_or_default(),
            line_comment: composer
                .line_comment_anchor()
                .and_then(|(selection, head_sha)| {
                    Some(LineCommentDraft {
                        selection: selection.clone(),
                        head_sha: head_sha.to_string(),
                        body: text(&composer.comment_input)?,
                    })
                }),
            thread_reply: composer.thread_reply_anchor().and_then(|thread_id| {
                Some(ThreadReplyDraft {
                    thread_id: thread_id.to_string(),
                    body: text(&composer.thread_reply_input)?,
                })
            }),
            comment_edit: composer.comment_edit_anchor().and_then(|comment_id| {
                let body = text(&composer.comment_edit_input)?;
                let untouched = self
                    .selected
                    .reviews
                    .review_comment(comment_id)
                    .is_some_and(|comment| comment.body == body);
                (!untouched).then(|| CommentEditDraft {
                    comment_id: comment_id.to_string(),
                    body,
                })
            }),
            description: self
                .pull_request_editor
                .description_edit
                .as_ref()
                .filter(|edit| self.is_open_pull_request(&edit.pull_request))
                .and_then(|edit| {
                    let body = self.pull_request_editor.description_input.read(cx).value();
                    (body.as_ref() != edit.base.as_deref().unwrap_or_default()).then(|| {
                        DescriptionDraft {
                            base: edit.base.clone(),
                            body: body.to_string(),
                        }
                    })
                }),
        }
    }

    /// Moves the open pull request's parked drafts into the inputs, or empties them.
    fn load_parked_drafts(&mut self, cx: &mut Context<Self>) {
        self.resume.drafts_pending = true;
        self.defer_in_window(cx, |view, window, cx| view.apply_parked_drafts(window, cx));
    }

    /// Deferred because the window is leased while one of its handlers runs.
    fn defer_in_window(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let window = self.review_action_comment.window;
        let view = cx.entity().downgrade();
        cx.defer(move |cx| {
            let updated = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| update(view, window, cx))
            });
            if let Err(error) = updated.flatten() {
                tracing::debug!(%error, "window closed before its drafts loaded");
            }
        });
    }

    fn apply_parked_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.resume.drafts_pending) {
            return;
        }
        let open = self.selected_pull_request().map(PullRequest::reference);
        let drafts = open
            .as_ref()
            .and_then(|open| self.resume.parked.get(open))
            .map(|parked| parked.drafts.clone())
            .unwrap_or_default();

        let mut set_text = |input: &Entity<TextareaState>, text: String| {
            input.update(cx, |input, cx| {
                // Setting the same text would still move the cursor of an input in use.
                if input.value().as_ref() != text {
                    input.set_value(text, window, cx);
                }
            });
        };
        let composer = &mut self.review_state.review_composer_state;
        set_text(&self.overview_comment_input, drafts.comment);
        set_text(&composer.pending_review_body_input, drafts.review_summary);

        composer.clear();
        composer.take_detached_thread_reply();
        composer.take_detached_comment_edit();
        let (anchor, text) = drafts
            .line_comment
            .map(|draft| ((draft.selection, draft.head_sha), draft.body))
            .unzip();
        composer.set_detached_line_comment(anchor);
        set_text(&composer.comment_input, text.unwrap_or_default());

        let (thread_id, text) = drafts
            .thread_reply
            .map(|draft| (draft.thread_id, draft.body))
            .unzip();
        set_text(&composer.thread_reply_input, text.unwrap_or_default());
        let (comment_id, text) = drafts
            .comment_edit
            .map(|draft| (draft.comment_id, draft.body))
            .unzip();
        set_text(&composer.comment_edit_input, text.unwrap_or_default());
        if let Some(thread_id) = &thread_id {
            composer.open_thread_reply(thread_id.clone());
        }
        if let Some(comment_id) = &comment_id {
            composer.open_comment_edit(comment_id.clone());
        }

        let (base, text) = drafts
            .description
            .map(|draft| (draft.base, draft.body))
            .unzip();
        set_text(
            &self.pull_request_editor.description_input,
            text.unwrap_or_default(),
        );
        self.pull_request_editor.description_edit = open
            .zip(base)
            .map(|(pull_request, base)| DescriptionEdit { pull_request, base });

        if let Some(thread_id) = thread_id {
            self.remeasure_overview_thread_item(&thread_id);
        }
        if let Some(comment_id) = comment_id {
            self.remeasure_overview_thread_item_for_comment(&comment_id);
        }
        if self.reattach_line_comment(cx) {
            self.sync_diff_list_items(cx);
        }
        cx.notify();
    }

    /// Reopens a line comment whose diff was replaced, when its lines are still the ones it was
    /// written on. Otherwise its text waits for the next line selection. Returns whether the
    /// composer opened, which needs a diff list sync.
    pub(super) fn reattach_line_comment(&mut self, cx: &mut Context<Self>) -> bool {
        let open_head = self
            .selected_pull_request()
            .map(|pull_request| pull_request.head_sha.clone());
        let composer = &mut self.review_state.review_composer_state;
        let files = self.selected.detail.files();
        if !composer.is_idle() || files.is_empty() || self.selected.active_commit_sha.is_some() {
            return false;
        }
        let Some((selection, head_sha)) = composer.take_detached_line_comment() else {
            return false;
        };

        let diffs = self.selected.detail.diffs();
        let lines_unchanged = open_head.as_ref() == Some(&head_sha)
            && [&selection.anchor, &selection.current]
                .iter()
                .all(|target| {
                    let Some((file, Some(diff))) = files
                        .iter()
                        .zip(diffs)
                        .find(|(file, _)| file.path == target.range.path)
                    else {
                        return false;
                    };
                    diff.hunks
                        .get(target.hunk_index)
                        .and_then(|hunk| hunk.lines.get(target.line_index))
                        .and_then(|line| {
                            review_line_target_for_line(
                                file,
                                target.hunk_index,
                                target.line_index,
                                line,
                            )
                        })
                        .as_ref()
                        == Some(*target)
                });
        if lines_unchanged
            && let Ok(opened) =
                review_composer_from_selection(&selection.anchor, &selection.current)
        {
            composer.open_inline(opened, selection, head_sha);
            return true;
        }

        let has_text = !composer.comment_input.read(cx).value().trim().is_empty();
        composer.set_detached_line_comment(Some((selection, head_sha)));
        if has_text && self.selected.detail.files_load.is_loaded() {
            self.set_status(
                "The lines of your unsent comment changed. Select lines to place it again.",
                cx,
            );
        }
        false
    }

    /// Reopens the line comment, reply or edit that made way for the composer that closed. Returns
    /// whether one opened, which needs a diff list sync.
    pub(super) fn reopen_detached_composer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.reattach_line_comment(cx) {
            return true;
        }
        let composer = &mut self.review_state.review_composer_state;
        if !composer.is_idle() {
            return false;
        }
        if let Some(thread_id) = composer.take_detached_thread_reply() {
            composer.open_thread_reply(thread_id.clone());
            self.remeasure_overview_thread_item(&thread_id);
            return true;
        }
        if let Some(comment_id) = composer.take_detached_comment_edit() {
            composer.open_comment_edit(comment_id.clone());
            self.remeasure_overview_thread_item_for_comment(&comment_id);
            return true;
        }
        false
    }

    fn reading_place(&self) -> ReadingPlace {
        let list = match &self.resume.pending_list {
            Some((tab, place)) if *tab == self.active_tab => Some(*place),
            _ => self.tab_list(self.active_tab).map(|list| {
                let top = list.logical_scroll_top();
                ListPlace {
                    item_index: top.item_ix,
                    offset: top.offset_in_item.into(),
                }
            }),
        };
        ReadingPlace {
            tab: self.active_tab,
            list,
            diff: self
                .resume
                .pending_diff
                .clone()
                .or_else(|| self.diff_place()),
        }
    }

    fn tab_list(&self, tab: PanelTab) -> Option<&ListState> {
        match tab {
            PanelTab::Overview => Some(&self.overview_state.list_state),
            PanelTab::Commits => Some(&self.panel_list_state.commits),
            PanelTab::Checks => Some(&self.panel_list_state.checks),
            PanelTab::Actions => Some(&self.panel_list_state.workflow_runs),
            PanelTab::Diff | PanelTab::Logs => None,
        }
    }

    /// `None` without rows, and in a commit's diff, whose rows are not the pull request's.
    fn diff_place(&self) -> Option<DiffPlace> {
        if self.showing_commit_diff() {
            return None;
        }
        let top = self.diff_list_state.logical_scroll_top();
        let (file_index, line) = match self.diff_list_items.get(top.item_ix)? {
            DiffListItem::FileHeader { file_index, .. }
            | DiffListItem::DiffUnavailable { file_index } => (*file_index, None),
            DiffListItem::Line {
                file_index,
                hunk_index,
                line_index,
            }
            | DiffListItem::ReviewComposer {
                file_index,
                hunk_index,
                line_index,
            }
            | DiffListItem::ReviewThread {
                file_index,
                hunk_index,
                line_index,
                ..
            } => (*file_index, Some((*hunk_index, *line_index))),
        };
        let line = line.map(|(hunk_index, line_index)| DiffLinePlace {
            hunk_index,
            line_index,
            number: self
                .parsed_diffs()
                .get(file_index)
                .and_then(Option::as_ref)
                .and_then(|diff| diff.hunks.get(hunk_index)?.lines.get(line_index))
                .and_then(|line| line.new_line.or(line.old_line)),
        });
        Some(DiffPlace {
            path: self.diff_files().get(file_index)?.path.clone(),
            line,
            offset: top.offset_in_item.into(),
            head_sha: self.selected_pull_request()?.head_sha.clone(),
        })
    }

    /// Remembers the diff position before the files are replaced, for `resume_diff_place`. A
    /// place still waiting for its files stays.
    pub(super) fn keep_diff_place(&mut self) {
        if self.resume.pending_diff.is_none() {
            self.resume.pending_diff = self.diff_place();
        }
    }

    /// Scrolls the diff to where the reader was, once its files are there. On another head the
    /// lines have moved, so only the file is found again.
    pub(super) fn resume_diff_place(&mut self, cx: &mut Context<Self>) {
        if self.diff_files().is_empty() || self.showing_commit_diff() {
            return;
        }
        let Some(place) = self.resume.pending_diff.take() else {
            return;
        };
        let Some(file_index) = self
            .diff_files()
            .iter()
            .position(|file| file.path == place.path)
        else {
            return;
        };
        let same_head = self
            .selected_pull_request()
            .is_some_and(|pull_request| pull_request.head_sha == place.head_sha);
        let line = place.line.filter(|_| same_head).and_then(|line| {
            let target = DiffListItem::Line {
                file_index,
                hunk_index: line.hunk_index,
                line_index: line.line_index,
            };
            let item_index = self
                .diff_list_items
                .iter()
                .position(|item| *item == target)?;
            Some((item_index, line.hunk_index))
        });
        let Some(item_index) = line
            .map(|(item_index, _)| item_index)
            .or_else(|| diff_file_item_index(&self.diff_list_items, file_index))
        else {
            return;
        };

        self.selected
            .set_diff_position(file_index, line.map_or(0, |(_, hunk_index)| hunk_index));
        if let Some(row_index) = self.file_tree_row_index_for_file(file_index, cx) {
            self.file_list_scroll
                .scroll_to_item(row_index, ScrollStrategy::Center);
        }
        let offset = if same_head && line.is_some() == place.line.is_some() {
            place.offset
        } else {
            0.0
        };
        self.diff_list_state.scroll_to(ListOffset {
            item_ix: item_index,
            offset_in_item: px(offset),
        });
    }

    /// Scrolls the open tab's list to where the reader was. Call it once the list has the rows
    /// of this frame, since a list cannot scroll to a row it does not have.
    pub(super) fn resume_list_place(&mut self) {
        let Some((tab, place)) = self.resume.pending_list else {
            return;
        };
        if tab == PanelTab::Overview && tab == self.active_tab && !self.overview_state.is_ready() {
            return;
        }
        let list = self
            .tab_list(tab)
            .filter(|list| tab == self.active_tab && place.item_index < list.item_count());
        if let Some(list) = list {
            list.scroll_to(ListOffset {
                item_ix: place.item_index,
                offset_in_item: px(place.offset),
            });
        } else if tab == self.active_tab && self.is_loading() {
            return;
        }
        self.resume.pending_list = None;
    }
}
