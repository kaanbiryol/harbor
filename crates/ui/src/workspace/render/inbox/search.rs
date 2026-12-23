use crate::gpui_component::{
    Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonGroup, ButtonVariants},
    input::Input,
};
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, KeyDownEvent, Window, div, prelude::*, px,
    uniform_list,
};

use crate::{
    icons::Octicon,
    visual::color,
    widgets::palette_overlay::{palette_panel, render_palette_hints, render_palette_overlay},
    workspace::{
        AppView, Overlay,
        inbox::{PullRequestSearchScope, inbox_mode_label},
        switchers::PullRequestSwitcherResult,
    },
};

use super::search_rows::{
    pull_request_search_list_height, render_pull_request_search_message,
    render_pull_request_search_row,
};

impl AppView {
    /// A centered palette over the whole window, like the command menu, so search works from
    /// the list and from an open pull request.
    pub(in crate::workspace) fn render_pull_request_search_palette(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().clone();
        let has_query = !self
            .inbox_ui
            .search_input
            .read(cx)
            .value()
            .trim()
            .is_empty();
        let github_scope = self.inbox_ui.search_scope == PullRequestSearchScope::GitHub;
        let body = self.render_pull_request_search_body(github_scope, has_query, cx);

        render_palette_overlay(
            {
                let view = view.clone();
                move |window, cx| {
                    view.update(cx, |view, cx| view.close_pull_request_search(window, cx));
                }
            },
            palette_panel("pull-request-search-palette")
                .capture_key_down({
                    let view = view.clone();
                    move |event, window, cx| {
                        handle_pull_request_search_key(event, &view, window, cx);
                    }
                })
                .child(self.render_pull_request_search_field(github_scope, cx))
                .when(!github_scope || has_query, |element| {
                    element.child(div().p_1p5().child(body))
                })
                .child(render_palette_hints(&[
                    ("↑↓", "Move"),
                    ("↵", "Open"),
                    ("Esc", "Close"),
                ])),
        )
    }

    /// The query input and the switch between loaded pull requests and GitHub search.
    fn render_pull_request_search_field(
        &self,
        github_scope: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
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
                div().flex_1().min_w_0().child(
                    Input::new(&self.inbox_ui.search_input)
                        .appearance(false)
                        .cleanable(true),
                ),
            )
            .child(
                ButtonGroup::new("pull-request-search-scope")
                    .flex_none()
                    .small()
                    .outline()
                    .child(
                        Button::new("search-loaded-pull-requests")
                            .label("Loaded")
                            .selected(!github_scope)
                            .tab_stop(true),
                    )
                    .child(
                        Button::new("search-github-pull-requests")
                            .label("GitHub")
                            .selected(github_scope)
                            .tab_stop(true),
                    )
                    .on_click(cx.listener(|view, selected: &Vec<usize>, window, cx| {
                        let scope = if selected.contains(&1) {
                            PullRequestSearchScope::GitHub
                        } else {
                            PullRequestSearchScope::Loaded
                        };
                        view.set_pull_request_search_scope(scope, window, cx);
                    })),
            )
    }

    /// What shows under the input: progress, a failure, an empty message or the results.
    fn render_pull_request_search_body(
        &self,
        github_scope: bool,
        has_query: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search = &self.inbox_ui.search;
        let pull_requests = self.pull_request_switcher_results(cx);

        if github_scope && has_query && search.is_loading() {
            render_pull_request_search_message("Searching GitHub…").into_any_element()
        } else if let Some(error) = search.error().filter(|_| github_scope && has_query) {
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
            render_pull_request_search_message(match (github_scope, has_query) {
                (true, _) => "No pull requests match search",
                (false, true) => "No matching loaded pull requests",
                (false, false) => "No pull requests in this view",
            })
            .into_any_element()
        } else {
            self.render_pull_request_search_results(pull_requests, github_scope, has_query, cx)
        }
    }

    fn render_pull_request_search_results(
        &self,
        pull_requests: Vec<PullRequestSwitcherResult>,
        github_scope: bool,
        has_query: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().clone();
        let search = &self.inbox_ui.search;
        let search_has_more = github_scope && has_query && search.next_cursor().is_some();
        let row_count = pull_requests.len();
        let selection = self
            .inbox_ui
            .switcher_selection
            .min(row_count.saturating_sub(1));
        let current_repository = self.current_repository().cloned();
        let section_label = if github_scope {
            "Results from GitHub".to_string()
        } else {
            format!(
                "{} · {}",
                current_repository
                    .as_ref()
                    .map(|repository| repository.name.clone())
                    .unwrap_or_default(),
                inbox_mode_label(self.pull_request_inbox.mode())
            )
        };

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
                                let author =
                                    if current_repository.as_ref() == Some(&pull_request.repo) {
                                        pull_request.author.clone()
                                    } else {
                                        format!(
                                            "{} · {}",
                                            pull_request.repo.full_name(),
                                            pull_request.author
                                        )
                                    };
                                let view = view.clone();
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
                                .icon(Octicon::ChevronDown)
                                .label("Load more")
                                .loading(search.is_loading_more())
                                .disabled(search.is_loading_more())
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.load_more_pull_request_search_results(cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    pub(in crate::workspace) fn close_pull_request_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_overlay(Overlay::PullRequestSearch);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }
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
