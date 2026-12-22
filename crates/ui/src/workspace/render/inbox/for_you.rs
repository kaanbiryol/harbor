use std::ops::Range;

use crate::{
    date_time::waiting_label,
    gpui_component::{
        StyledExt,
        menu::{ContextMenuExt, PopupMenuItem},
    },
    icons::Octicon,
    visual::{color, layout},
    widgets::{region::WorkspaceRegion, render_empty_state},
    workspace::{AppView, MainView, PullRequestInboxListRow, for_you::ForYouRow},
};
use gpui::{
    AnyElement, Context, Entity, IntoElement, StyleRefinement, div, prelude::*, uniform_list,
};

use super::{
    body::{InboxSectionHeaders, render_pull_request_inbox_loading},
    pull_request_row::{pull_request_row, render_pull_request_group_row},
};

impl AppView {
    pub(in crate::workspace::render) fn render_for_you(
        &self,
        rows: Entity<WorkspaceRegion<AppView>>,
    ) -> impl IntoElement {
        let for_you = &self.account.for_you;
        let body = if !for_you.rows().is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(rows.cached(StyleRefinement::default().size_full()))
                .into_any_element()
        } else if for_you.load.error().is_some() {
            render_empty_state(
                Octicon::Alert,
                "Couldn’t load pull requests",
                "Press ⌘R to try again.",
            )
            .into_any_element()
        } else if for_you.load.is_loaded() {
            render_empty_state(
                Octicon::CheckCircle,
                "Nothing needs you",
                "Review requests and your own pull requests that need a fix or a reply, or are ready to merge, appear here.",
            )
            .debug_selector(|| "for-you-empty-state".to_string())
            .into_any_element()
        } else {
            render_pull_request_inbox_loading()
        };

        div()
            .debug_selector(|| "for-you".to_string())
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(color::panel_background())
            .overflow_hidden()
            .child(
                div()
                    .h_11()
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_5()
                    .border_b_1()
                    .border_color(color::border())
                    .text_sm()
                    .font_medium()
                    .child(MainView::ForYou.label()),
            )
            .child(body)
    }

    pub(in crate::workspace::render) fn render_for_you_rows(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let list_rows = self.account.for_you.list_rows();
        let section_headers = InboxSectionHeaders::new(&list_rows, None);
        uniform_list(
            "for-you-rows",
            list_rows.len(),
            cx.processor(move |view, range: Range<usize>, _, cx| {
                let selected = view.account.for_you.selected_index();
                list_rows
                    .get(range)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|row| match *row {
                        PullRequestInboxListRow::Group(group, count) => {
                            Some(render_pull_request_group_row(group, count, None))
                        }
                        PullRequestInboxListRow::PullRequest(index) => {
                            let row = view.account.for_you.rows().get(index)?;
                            Some(render_for_you_row(index, row, Some(index) == selected, cx))
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_decoration(section_headers)
        .track_scroll(&self.account.for_you.list_scroll)
        .size_full()
    }
}

fn render_for_you_row(
    index: usize,
    row: &ForYouRow,
    selected: bool,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let pull_request = &row.pull_request;
    let url = pull_request.url.clone();
    pull_request_row(
        index,
        pull_request,
        pull_request.repo.full_name(),
        row.waiting_since.map(waiting_label),
        layout::scaled(108.).into(),
        selected,
        cx,
    )
    .on_click(cx.listener(move |view, _, _, cx| view.open_for_you_pull_request(index, cx)))
    .context_menu(move |menu, _, _| {
        let url = url.clone();
        menu.item(PopupMenuItem::new("Open in Browser").on_click(move |_, _, cx| cx.open_url(&url)))
    })
    .into_any_element()
}
