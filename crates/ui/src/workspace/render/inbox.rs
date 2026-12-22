mod body;
mod filters;
mod for_you;
mod header;
mod page_footer;
pub(super) mod pull_request_row;
mod repository_sidebar;
mod search;
mod search_rows;
mod section_options;

use gpui::{Context, Entity, IntoElement, StyleRefinement, div, prelude::*};

use crate::{visual::color, workspace::AppView};

use crate::widgets::region::WorkspaceRegion;

impl AppView {
    pub(super) fn render_inbox(
        &self,
        header: Entity<WorkspaceRegion<AppView>>,
        rows: Entity<WorkspaceRegion<AppView>>,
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
            // Outside the cached header, whose height is fixed, so the chips can wrap.
            .when(self.has_active_pull_request_filters(), |element| {
                element.child(self.render_pull_request_filter_chips(cx))
            })
            .children(self.render_pull_request_inbox_body(current_mode, rows, cx))
    }
}
