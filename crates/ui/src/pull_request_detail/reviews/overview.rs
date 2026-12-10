use std::{collections::HashMap, sync::Arc};

use gpui::{AppContext, Context, Entity, ListOffset, px};

use crate::{
    gpui_component::text::TextViewState,
    pull_request_detail::{
        OverviewMarkdownState, PullRequestDetailView, ReviewData,
        overview_model::{
            OverviewDescriptionItems, OverviewPanelData, OverviewPanelItem,
            OverviewPanelItemsInputs,
        },
        panels::review_markdown_body,
    },
};

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn overview_description_items(
        &self,
    ) -> OverviewDescriptionItems {
        if self.selected.description_editing() {
            return OverviewDescriptionItems::Editor;
        }

        match self.overview_state.description_block_count() {
            0 => OverviewDescriptionItems::Empty,
            block_count => OverviewDescriptionItems::Blocks(block_count),
        }
    }

    pub(in crate::pull_request_detail) fn overview_panel_items_cached(
        &mut self,
    ) -> (Arc<[OverviewPanelItem]>, usize, OverviewPanelData) {
        let inputs = OverviewPanelItemsInputs {
            description: self.overview_description_items(),
            data: OverviewPanelData {
                commits: self.selected.detail.shared_commits(),
                reviews: self.selected.reviews.shared_pull_request_reviews(),
                comments: self.selected.reviews.shared_pull_request_comments(),
                threads: self.selected.reviews.shared_review_threads(),
            },
            error: self
                .selected
                .reviews
                .reviews_error()
                .or_else(|| self.selected.detail.commits_load.error())
                .map(str::to_string),
            unresolved_threads_only: self.overview_state.unresolved_threads_only(),
        };
        self.overview_state.panel_items(inputs)
    }

    pub(in crate::pull_request_detail) fn ensure_overview_markdown_state(
        &mut self,
        key: String,
        body: &str,
        cx: &mut Context<Self>,
    ) -> Entity<TextViewState> {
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
        let state = cx.new(|cx| TextViewState::markdown(&markdown, cx));
        self.overview_state.insert_markdown_state(
            key,
            OverviewMarkdownState {
                source: body.to_string(),
                state: state.clone(),
            },
        );
        state
    }

    pub(in crate::pull_request_detail) fn set_overview_unresolved_threads_only(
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

    pub(in crate::pull_request_detail) fn remeasure_overview_thread_item(&self, thread_id: &str) {
        let key = OverviewPanelItem::Thread {
            id: thread_id.to_string(),
        }
        .key();
        if let Some(index) = self
            .overview_state
            .list_item_keys
            .iter()
            .position(|item_key| *item_key == key)
        {
            self.overview_state
                .list_state
                .remeasure_items(index..index + 1);
        }
    }

    pub(in crate::pull_request_detail) fn remeasure_overview_thread_item_for_comment(
        &self,
        comment_id: &str,
    ) {
        let Some(thread_id) = self
            .selected
            .reviews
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

    pub(in crate::pull_request_detail) fn update_overview_review_data<R>(
        &mut self,
        update: impl FnOnce(&mut ReviewData) -> R,
    ) -> R {
        // Updates replace these `Arc`s or copy them on write, so the clones keep the old data.
        let previous_reviews = self.selected.reviews.shared_pull_request_reviews();
        let previous_comments = self.selected.reviews.shared_pull_request_comments();
        let previous_threads = self.selected.reviews.shared_review_threads();
        let result = update(&mut self.selected.reviews);
        let (items, _, data) = self.overview_panel_items_cached();

        let previous_reviews = by_id(&previous_reviews, |review| &review.id);
        let previous_comments = by_id(&previous_comments, |comment| &comment.id);
        let previous_threads = by_id(&previous_threads, |thread| &thread.id);
        let reviews = by_id(&data.reviews, |review| &review.id);
        let comments = by_id(&data.comments, |comment| &comment.id);
        let threads = by_id(&data.threads, |thread| &thread.id);
        for (index, item) in items.iter().enumerate() {
            let changed = match item {
                OverviewPanelItem::Comment { id } => {
                    previous_comments.get(id.as_str()) != comments.get(id.as_str())
                }
                OverviewPanelItem::Review { id } => {
                    previous_reviews.get(id.as_str()) != reviews.get(id.as_str())
                }
                OverviewPanelItem::Thread { id } => {
                    previous_threads.get(id.as_str()) != threads.get(id.as_str())
                }
                _ => false,
            };
            if changed {
                self.overview_state
                    .list_state
                    .remeasure_items(index..index + 1);
            }
        }

        result
    }
}

fn by_id<T>(items: &[T], id: impl Fn(&T) -> &String) -> HashMap<&str, &T> {
    items.iter().map(|item| (id(item).as_str(), item)).collect()
}
