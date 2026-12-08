use crate::gpui_component::{Disableable, Sizable, pagination::Pagination};
use gpui::{AnyElement, Context, div, prelude::*};
use harbor_sync::PULL_REQUEST_INBOX_PAGE_SIZE;

use crate::{visual::color, workspace::AppView};

impl AppView {
    pub(super) fn render_pull_request_inbox_page_footer(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pagination = &self.pull_request_inbox.pagination;
        let page = pagination.current_page();
        let count = self.pull_request_inbox.page_row_indices().count();
        let first = if page == 1 {
            1
        } else {
            (page - 1) * PULL_REQUEST_INBOX_PAGE_SIZE + pagination.pinned_count() + 1
        };
        let last = first + count.saturating_sub(1);
        let loading = self.pull_request_inbox.page_load.is_loading();
        let count_label = if loading {
            "Loading page…".to_string()
        } else if count == 0 {
            "Showing 0 pull requests".to_string()
        } else if let Some(total) = self
            .pull_request_inbox_known_total()
            .filter(|total| *total >= last)
        {
            format!("Showing {first}–{last} of {total}")
        } else {
            format!("Showing {first}–{last}")
        };

        div()
            .id("pull-request-inbox-page-footer")
            .debug_selector(|| "pull-request-inbox-page-footer".to_string())
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(color::border())
            .px_3()
            .py_1()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(count_label),
                    )
                    .child(
                        Pagination::new("pull-request-inbox-pagination")
                            .current_page(page)
                            .total_pages(self.pull_request_inbox_total_pages())
                            .xsmall()
                            .p_0()
                            .disabled(loading || self.pull_request_inbox.load.is_loading())
                            .on_click(cx.listener(|view, page, _, cx| {
                                view.load_pull_request_inbox_page(*page, cx);
                            })),
                    ),
            )
            .when_some(
                self.pull_request_inbox.page_load.error(),
                |element, error| {
                    element.child(
                        div()
                            .text_xs()
                            .text_color(color::danger())
                            .child(format!("Couldn’t load page: {error}")),
                    )
                },
            )
            .into_any_element()
    }
}
