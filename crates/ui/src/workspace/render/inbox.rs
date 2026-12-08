mod body;
mod filters;
mod header;
mod page_footer;
pub(super) mod pull_request_row;
mod search;
mod search_rows;
mod views_sidebar;

use gpui::{Context, Entity, IntoElement, StyleRefinement, div, prelude::*};

use crate::{panels::render_key_hint, visual::color, workspace::AppView};

use super::region::WorkspaceRegion;

impl AppView {
    pub(super) fn render_inbox(
        &self,
        header: Entity<WorkspaceRegion>,
        rows: Entity<WorkspaceRegion>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current_mode = self.pull_request_inbox.mode();

        div()
            .debug_selector(|| "pull-request-inbox".to_string())
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(color::panel_background())
            .overflow_hidden()
            .child(header.cached(StyleRefinement::default().h_11().w_full().flex_none()))
            .children(self.render_pull_request_inbox_body(current_mode, rows, cx))
            .child(render_inbox_key_hints())
    }
}

fn render_inbox_key_hints() -> impl IntoElement {
    let hint = |keys: &[&'static str], label: &'static str| {
        div()
            .flex()
            .items_center()
            .gap_1()
            .children(keys.iter().map(|key| render_key_hint(*key)))
            .child(div().pl_0p5().child(label))
    };

    div()
        .debug_selector(|| "inbox-key-hints".to_string())
        .flex_none()
        .h_9()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_4()
        .px_5()
        .border_t_1()
        .border_color(color::border())
        .text_xs()
        .text_color(color::text_muted())
        .child(hint(&["J", "K"], "Move"))
        .child(hint(&["↵"], "Open"))
        .child(hint(&["A"], "Approve"))
        .child(hint(&["M"], "Merge"))
        .child(hint(&["C"], "Check out"))
        .child(hint(&["⌘K"], "Commands"))
}
