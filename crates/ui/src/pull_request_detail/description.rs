use std::collections::HashSet;

use gpui::{AppContext, Context};
use harbor_domain::PullRequest;

use crate::{
    gpui_component::text::TextViewState,
    pull_request_detail::{
        OverviewMarkdownState, PullRequestDetailCacheKey, PullRequestDetailView,
        panels::overview_markdown_blocks,
    },
};

// TextViewState parses full replacements up to this size before observers can subscribe.
const SYNCHRONOUS_TEXT_VIEW_PARSE_MAX_BYTES: usize = 4 * 1024;

impl PullRequestDetailView {
    pub(in crate::pull_request_detail) fn prepare_pull_request_overview(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(detail_key) = self.selected_pull_request_detail_key() else {
            return;
        };
        let metadata_ready = self.selected.detail.details_ready();
        let initial_data_finished = metadata_ready
            && self.selected.detail.commits_load.is_finished()
            && self.selected.reviews.reviews_finished()
            && !self.selected.detail.files_load.is_loading()
            && !self.selected.detail.checks_load.is_loading();
        self.overview_state
            .prepare_pull_request(detail_key.clone(), initial_data_finished);
        if (metadata_ready || self.overview_state.is_ready())
            && !self.overview_state.description_ready()
        {
            self.prepare_pull_request_description(detail_key, cx);
        }
        if initial_data_finished && self.overview_state.description_ready() {
            self.overview_state.mark_ready();
        }
    }

    pub(in crate::pull_request_detail) fn prepare_pull_request_description(
        &mut self,
        detail_key: PullRequestDetailCacheKey,
        cx: &mut Context<Self>,
    ) {
        if self.overview_state.description_ready() {
            return;
        }
        let Some(generation) = self.overview_state.start_description_preparation() else {
            return;
        };

        let Some(body) = self
            .selected_pull_request()
            .and_then(pull_request_description_body)
        else {
            let Some(_) = self
                .overview_state
                .take_description_blocks(&detail_key, generation)
            else {
                return;
            };
            self.overview_state.set_description_blocks(
                &detail_key,
                generation,
                Vec::new(),
                HashSet::new(),
                Vec::new(),
            );
            return;
        };
        let body = body.to_string();
        self.spawn_in_session(
            "failed to prepare pull request description",
            async move { overview_markdown_blocks(&body) },
            move |view, blocks, cx| {
                if !view
                    .overview_state
                    .is_current_description_preparation(&detail_key, generation)
                {
                    view.overview_state
                        .cancel_description_preparation(&detail_key, generation);
                    return;
                }
                view.install_pull_request_description_blocks(blocks, detail_key, generation, cx);
            },
            cx,
        )
        .detach();
    }

    fn install_pull_request_description_blocks(
        &mut self,
        sources: Vec<String>,
        detail_key: PullRequestDetailCacheKey,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(previous_blocks) = self
            .overview_state
            .take_description_blocks(&detail_key, generation)
        else {
            return;
        };
        let mut previous_blocks = previous_blocks.into_iter().map(Some).collect::<Vec<_>>();
        let mut blocks = Vec::with_capacity(sources.len());
        let mut pending_blocks = HashSet::new();

        for (index, source) in sources.into_iter().enumerate() {
            let previous = previous_blocks.get_mut(index).and_then(Option::take);
            let block = match previous {
                Some(block) if block.source == source => block,
                Some(mut block) => {
                    block.source.clone_from(&source);
                    block
                        .state
                        .update(cx, |state, cx| state.set_text(&source, cx));
                    if source.len() > SYNCHRONOUS_TEXT_VIEW_PARSE_MAX_BYTES {
                        pending_blocks.insert(index);
                    }
                    block
                }
                None => {
                    let state = cx.new(|cx| TextViewState::markdown(&source, cx));
                    if source.len() > SYNCHRONOUS_TEXT_VIEW_PARSE_MAX_BYTES {
                        pending_blocks.insert(index);
                    }
                    OverviewMarkdownState { source, state }
                }
            };
            blocks.push(block);
        }

        let subscriptions = pending_blocks
            .iter()
            .filter_map(|index| {
                let index = *index;
                let state = blocks.get(index)?.state.clone();
                let detail_key = detail_key.clone();
                Some(cx.observe(&state, move |view, _, cx| {
                    let current = view
                        .overview_state
                        .is_current_description_preparation(&detail_key, generation);
                    let Some(complete) = view.overview_state.mark_description_block_ready(
                        &detail_key,
                        generation,
                        index,
                    ) else {
                        return;
                    };

                    if current {
                        view.overview_state
                            .list_state
                            .remeasure_items(index + 1..index + 2);
                        if complete {
                            let item_count = view.overview_state.description_block_count() + 1;
                            view.overview_state
                                .list_state
                                .remeasure_items(0..item_count);
                        }
                        cx.notify();
                    }
                }))
            })
            .collect();

        if self.overview_state.set_description_blocks(
            &detail_key,
            generation,
            blocks,
            pending_blocks,
            subscriptions,
        ) {
            cx.notify();
        }
    }
}

fn pull_request_description_body(pr: &PullRequest) -> Option<&str> {
    pr.body
        .as_deref()
        .map(str::trim)
        .filter(|body| !body.is_empty())
}
