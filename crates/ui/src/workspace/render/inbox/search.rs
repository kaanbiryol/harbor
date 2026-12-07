use crate::gpui_component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::Input,
};
use gpui::{
    App, Context, Entity, IntoElement, KeyDownEvent, Window, deferred, div, prelude::*, px, rgba,
    uniform_list,
};

use crate::{
    actions::OpenPullRequestSearch,
    icons::Octicon,
    panels::render_key_hint,
    visual::{color, layout},
    workspace::{AppView, normalized_search_query},
};

use super::search_rows::{
    pull_request_search_list_height, render_pull_request_search_message,
    render_pull_request_search_row,
};

const SEARCH_PALETTE_WIDTH: f32 = 600.0;

impl AppView {
    pub(super) fn render_pull_request_inbox_search(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        Button::new("search-pull-request-inbox")
            .accessibility_label("Search pull requests")
            .ghost()
            .small()
            .w_full()
            .h(layout::scaled(30.))
            .disabled(self.current_repository().is_none())
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(color::text_secondary())
                    .child("Search pull requests"),
            )
            .child(render_key_hint("⌘P"))
            .on_click(cx.listener(|view, _, window, cx| {
                view.open_pull_request_search(&OpenPullRequestSearch, window, cx);
            }))
    }

    /// A centered palette over the whole window, like the command menu, so search works from
    /// the list and from an open pull request.
    pub(crate) fn render_pull_request_search_palette(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().clone();
        let has_query =
            !normalized_search_query(&self.inbox_ui.search_input.read(cx).value()).is_empty();
        let pull_requests = self.pull_request_switcher_results(cx);
        let selection = self
            .inbox_ui
            .switcher_selection
            .min(pull_requests.len().saturating_sub(1));
        let current_repository = self.current_repository().cloned();
        let search = &self.inbox_ui.search;
        let search_has_more = has_query && search.next_cursor().is_some();

        let section_label = if has_query {
            "Results from GitHub".to_string()
        } else {
            format!(
                "{} · {}",
                current_repository
                    .as_ref()
                    .map(|repository| repository.name.clone())
                    .unwrap_or_default(),
                self.pull_request_inbox.mode().label()
            )
        };

        let body = if has_query && search.is_loading() {
            render_pull_request_search_message("Searching GitHub…").into_any_element()
        } else if let Some(error) = search.error().filter(|_| has_query) {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .pr_2()
                .child(render_pull_request_search_message(format!(
                    "Search failed: {error}"
                )))
                .child(
                    Button::new("retry-pull-request-search")
                        .ghost()
                        .small()
                        .compact()
                        .label("Retry")
                        .on_click(cx.listener(|view, _, _, cx| view.retry_pull_request_search(cx))),
                )
                .into_any_element()
        } else if pull_requests.is_empty() {
            render_pull_request_search_message(if has_query {
                "No pull requests match search"
            } else {
                "No pull requests in this view"
            })
            .into_any_element()
        } else {
            let row_count = pull_requests.len();
            let list_view = view.clone();
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .px_3()
                        .pt_1()
                        .pb_1p5()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(section_label),
                )
                .child(
                    uniform_list(
                        "pull-request-search-list",
                        row_count,
                        move |range, _window, _cx| {
                            range
                                .filter_map(|row_index| {
                                    let result = pull_requests.get(row_index)?.clone();
                                    let pull_request = &result.pull_request;
                                    let author = if current_repository.as_ref()
                                        == Some(&pull_request.repo)
                                    {
                                        pull_request.author.clone()
                                    } else {
                                        format!(
                                            "{} · {}",
                                            pull_request.repo.full_name(),
                                            pull_request.author
                                        )
                                    };
                                    let view = list_view.clone();
                                    Some(
                                        render_pull_request_search_row(
                                            pull_request.number,
                                            pull_request.title.clone(),
                                            author,
                                            row_index == selection,
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                let result = result.clone();
                                                view.update(cx, |view, cx| {
                                                    view.select_pull_request_switcher_result(
                                                        result, cx,
                                                    );
                                                });
                                            },
                                        ),
                                    )
                                })
                                .collect()
                        },
                    )
                    .track_scroll(&self.inbox_ui.search_scroll)
                    .h(px(pull_request_search_list_height(row_count)))
                    .w_full(),
                )
                .when(search_has_more, |element| {
                    let summary = match (search.load_more_error(), search.total_count()) {
                        (Some(error), _) => format!("Could not load more: {error}"),
                        (None, Some(total)) => format!("{row_count} of {total}"),
                        (None, None) => format!("{row_count} results"),
                    };
                    element.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_3()
                            .pt_1()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(summary)
                            .child(
                                Button::new("load-more-pull-request-search-results")
                                    .ghost()
                                    .small()
                                    .compact()
                                    .label("More")
                                    .loading(search.is_loading_more())
                                    .disabled(search.is_loading_more())
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.load_more_pull_request_search_results(cx);
                                    })),
                            ),
                    )
                })
                .into_any_element()
        };

        deferred(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_start()
                .justify_center()
                .pt(px(96.))
                .bg(rgba(0x00000066))
                // Without this, the click that closes the palette also lands on the list below.
                .occlude()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|view, _, window, cx| view.close_pull_request_search(window, cx)),
                )
                .child(
                    div()
                        .id("pull-request-search-palette")
                        .debug_selector(|| "pull-request-search-palette".to_string())
                        .occlude()
                        .w(px(SEARCH_PALETTE_WIDTH))
                        .max_h(px(520.))
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .rounded_lg()
                        .border_1()
                        .border_color(color::border_strong())
                        .bg(color::elevated_background())
                        .shadow_lg()
                        .capture_key_down({
                            let view = view.clone();
                            move |event, window, cx| {
                                handle_pull_request_search_key(event, &view, window, cx);
                            }
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .h(px(48.))
                                .border_b_1()
                                .border_color(color::border())
                                .child(
                                    Icon::new(Octicon::Search)
                                        .small()
                                        .text_color(color::text_muted()),
                                )
                                .child(
                                    div().flex_1().child(
                                        Input::new(&self.inbox_ui.search_input)
                                            .appearance(false)
                                            .cleanable(true),
                                    ),
                                ),
                        )
                        .child(div().p_1p5().child(body))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .px_3()
                                .h(px(32.))
                                .border_t_1()
                                .border_color(color::border())
                                .text_xs()
                                .text_color(color::text_muted())
                                .child(search_hint("↑↓", "Move"))
                                .child(search_hint("↵", "Open"))
                                .child(search_hint("Esc", "Close")),
                        ),
                ),
        )
        .with_priority(1)
    }

    pub(crate) fn close_pull_request_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inbox_ui.search_open = false;
        self.clear_pull_request_search();
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }
}

fn search_hint(key: &'static str, label: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(render_key_hint(key))
        .child(label)
}

fn handle_pull_request_search_key(
    event: &KeyDownEvent,
    view: &Entity<AppView>,
    window: &mut Window,
    cx: &mut App,
) {
    if event.keystroke.modifiers.modified() {
        return;
    }

    let delta = match event.keystroke.key.as_str() {
        "up" => -1,
        "down" => 1,
        "escape" => {
            cx.stop_propagation();
            view.update(cx, |view, cx| view.close_pull_request_search(window, cx));
            return;
        }
        _ => return,
    };
    cx.stop_propagation();
    view.update(cx, |view, cx| {
        view.move_pull_request_switcher_selection(delta, cx);
    });
}
