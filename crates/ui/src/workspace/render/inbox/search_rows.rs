use gpui::{Div, IntoElement, Stateful, div, prelude::*, px};

use crate::{
    visual::{color, layout},
    widgets::inline_code_text,
};

const PULL_REQUEST_SEARCH_ROW_HEIGHT: f32 = 40.0;
const PULL_REQUEST_SEARCH_MAX_VISIBLE_ROWS: usize = 9;

pub(super) fn pull_request_search_list_height(row_count: usize) -> f32 {
    PULL_REQUEST_SEARCH_ROW_HEIGHT * row_count.min(PULL_REQUEST_SEARCH_MAX_VISIBLE_ROWS) as f32
}

pub(super) fn render_pull_request_search_message(label: impl Into<String>) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .px_3()
        .py_3()
        .text_sm()
        .text_color(color::text_muted())
        .child(label.into())
}

pub(super) fn render_pull_request_search_row(
    number: u64,
    title: String,
    author: String,
    highlighted: bool,
) -> Stateful<Div> {
    div()
        .id(("pull-request-search-row", number))
        .h(px(PULL_REQUEST_SEARCH_ROW_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .when(highlighted, |element| element.bg(color::row_selected()))
        .hover(|element| element.bg(color::row_hover()))
        .child(
            div()
                .debug_selector(|| "pull-request-search-number".to_string())
                .flex_none()
                .min_w(layout::scaled(44.))
                .whitespace_nowrap()
                .text_color(color::text_muted())
                .child(format!("#{number}")),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(color::text_primary())
                .child(inline_code_text(&title)),
        )
        .child(
            div()
                .flex_none()
                .max_w(px(200.))
                .truncate()
                .text_xs()
                .text_color(color::text_muted())
                .child(author),
        )
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Render, TestAppContext, Window};

    use super::*;

    struct SearchRow(u64);

    impl Render for SearchRow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            render_pull_request_search_row(
                self.0,
                "Pull request title".into(),
                "author".into(),
                false,
            )
        }
    }

    #[gpui::test]
    fn search_row_number_fits_on_one_line(cx: &mut TestAppContext) {
        for (number, rem_size) in [(4486, 16.), (12_345_678, 20.)] {
            let (_, cx) = cx.add_window_view(|window, _| {
                window.set_rem_size(px(rem_size));
                SearchRow(number)
            });
            cx.refresh().unwrap();

            let number_bounds = cx.debug_bounds("pull-request-search-number").unwrap();
            assert!(
                number_bounds.size.height < px(PULL_REQUEST_SEARCH_ROW_HEIGHT),
                "#{number} should fit on one line at {rem_size}px text scale, got {number_bounds:?}"
            );
            if rem_size > 16. {
                assert!(number_bounds.size.width > px(44.));
            }
        }
    }

    #[test]
    fn caps_search_list_at_nine_visible_rows() {
        assert_eq!(pull_request_search_list_height(0), 0.0);
        assert_eq!(pull_request_search_list_height(9), 360.0);
        assert_eq!(pull_request_search_list_height(25), 360.0);
    }
}
