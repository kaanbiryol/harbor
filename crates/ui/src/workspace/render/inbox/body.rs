use std::ops::Range;

use crate::gpui_component::skeleton::Skeleton;
use gpui::{
    AnyElement, App, Bounds, Context, Empty, Entity, IntoElement, Pixels, Point, StyleRefinement,
    UniformListDecoration, Window, div, prelude::*, px, uniform_list,
};
use harbor_domain::pull_request_signals::PullRequestInboxGroup;

use super::pull_request_row::{render_pull_request_group_row, render_pull_request_row};
use crate::{
    icons::Octicon,
    visual::{color, layout},
    widgets::{region::WorkspaceRegion, render_empty_state},
    workspace::{
        AppView, PullRequestInboxListRow, PullRequestInboxMode, inbox::inbox_mode_empty_message,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PullRequestInboxBodyState {
    LoadingEmpty,
    ErrorEmpty,
    Empty,
    Rows,
}

fn pull_request_inbox_body_state(
    is_loading: bool,
    has_load_error: bool,
    has_pull_requests: bool,
) -> PullRequestInboxBodyState {
    match (is_loading, has_load_error, has_pull_requests) {
        (_, _, true) => PullRequestInboxBodyState::Rows,
        (true, _, false) => PullRequestInboxBodyState::LoadingEmpty,
        (false, true, false) => PullRequestInboxBodyState::ErrorEmpty,
        (false, false, false) => PullRequestInboxBodyState::Empty,
    }
}

impl AppView {
    pub(in crate::workspace) fn pull_request_workspace_loading(&self) -> bool {
        self.pull_request_inbox.load.is_loading()
            || (!self.repository_state.has_configured_repo() && self.repository_state.is_loading())
    }

    pub(super) fn render_pull_request_inbox_body(
        &self,
        current_mode: PullRequestInboxMode,
        rows: Entity<WorkspaceRegion<AppView>>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let has_active_filters = self.has_active_pull_request_filters();
        let body_state = pull_request_inbox_body_state(
            self.pull_request_workspace_loading(),
            self.pull_request_inbox.load.error().is_some(),
            self.pull_request_inbox.page_row_indices().next().is_some(),
        );
        let rows_available = body_state == PullRequestInboxBodyState::Rows;
        let show_list = rows_available
            && self.pull_request_inbox.page_row_indices().any(|index| {
                self.pull_request_inbox
                    .rows()
                    .get(index)
                    .is_some_and(|pull_request| self.inbox_ui.filters.matches(pull_request))
            });
        let show_filtered_empty = (rows_available
            || body_state == PullRequestInboxBodyState::Empty)
            && has_active_filters
            && !show_list;
        let has_repository = self.repository_state.has_configured_repo();
        let show_page_footer = rows_available
            && (self.pull_request_inbox_total_pages() > 1
                || self.pull_request_inbox.page_load.is_loading()
                || self.pull_request_inbox.page_load.error().is_some());
        let mut body = Vec::new();

        match body_state {
            PullRequestInboxBodyState::LoadingEmpty => {
                body.push(render_pull_request_inbox_loading());
            }
            PullRequestInboxBodyState::ErrorEmpty => {
                body.push(
                    render_empty_state(
                        Octicon::Alert,
                        "Couldn't load pull requests",
                        "Retry from the status bar.",
                    )
                    .into_any_element(),
                );
            }
            PullRequestInboxBodyState::Empty if show_filtered_empty => {}
            PullRequestInboxBodyState::Empty => {
                body.push(render_pull_request_inbox_empty_state(
                    current_mode,
                    has_repository,
                    self.pull_request_inbox_has_hidden_sections(),
                ));
            }
            PullRequestInboxBodyState::Rows => {}
        }

        if show_filtered_empty {
            body.push(
                render_empty_state(
                    Octicon::Search,
                    "No matching pull requests",
                    "Adjust or clear the active filters to see more results.",
                )
                .debug_selector(|| "pull-request-inbox-filtered-empty-state".to_string())
                .into_any_element(),
            );
        }

        if show_list {
            body.push(
                div()
                    .id("pull-request-inbox-list")
                    .debug_selector(|| "pull-request-inbox-list".to_string())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(rows.cached(StyleRefinement::default().size_full()))
                    .into_any_element(),
            );
        }

        if show_page_footer {
            body.push(self.render_pull_request_inbox_page_footer(cx));
        }

        body
    }

    pub(in crate::workspace::render) fn render_pull_request_inbox_rows(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let list_rows = self.pull_request_inbox_list_rows();
        let section_headers = InboxSectionHeaders::new(&list_rows);
        uniform_list(
            "pull-request-inbox-rows",
            list_rows.len(),
            cx.processor(move |view, range: Range<usize>, _window, cx| {
                let visible_rows = list_rows.get(range).unwrap_or_default();
                let prefetch_indices = visible_rows.iter().filter_map(|row| match row {
                    PullRequestInboxListRow::PullRequest(index) => Some(*index),
                    PullRequestInboxListRow::Group(..) => None,
                });
                view.prefetch_visible_pull_request_row_enrichments(prefetch_indices, cx);
                let selected = view.selected_pull_request_index();
                let mut elements = Vec::with_capacity(visible_rows.len());
                for row in visible_rows {
                    match *row {
                        PullRequestInboxListRow::Group(group, count) => {
                            elements.push(render_pull_request_group_row(group, count));
                        }
                        PullRequestInboxListRow::PullRequest(index) => {
                            if let Some(pr) = view.pull_request_inbox.rows().get(index) {
                                elements.push(render_pull_request_row(
                                    index,
                                    pr,
                                    Some(index) == selected,
                                    cx,
                                ));
                            }
                        }
                    }
                }
                elements
            }),
        )
        .with_decoration(section_headers)
        .track_scroll(&self.inbox_ui.list_scroll)
        .size_full()
    }
}

pub(super) struct InboxSectionHeaders {
    headers: Vec<(usize, PullRequestInboxGroup, usize)>,
}

impl InboxSectionHeaders {
    pub(super) fn new(list_rows: &[PullRequestInboxListRow]) -> Self {
        Self {
            headers: list_rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| match *row {
                    PullRequestInboxListRow::Group(group, count) => Some((index, group, count)),
                    PullRequestInboxListRow::PullRequest(_) => None,
                })
                .collect(),
        }
    }
}

impl UniformListDecoration for InboxSectionHeaders {
    fn compute(
        &self,
        visible_range: Range<usize>,
        _: Bounds<Pixels>,
        scroll_offset: Point<Pixels>,
        item_height: Pixels,
        _: usize,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let next = self
            .headers
            .partition_point(|&(index, _, _)| index <= visible_range.start);
        let Some(&(index, group, count)) = next
            .checked_sub(1)
            .and_then(|index| self.headers.get(index))
        else {
            return Empty.into_any_element();
        };
        let scroll_top = -scroll_offset.y;
        if scroll_top <= item_height * index {
            return Empty.into_any_element();
        }

        // GPUI positions the decoration at the scrolled content origin.
        let top = self
            .headers
            .get(next)
            .map_or(scroll_top, |&(next_index, _, _)| {
                scroll_top.min(item_height * (next_index - 1))
            });
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .top(top)
                    .left_0()
                    .right_0()
                    .block_mouse_except_scroll()
                    .debug_selector(move || format!("sticky-inbox-section-{group:?}"))
                    .child(render_pull_request_group_row(group, count)),
            )
            .into_any_element()
    }
}

fn render_pull_request_inbox_empty_state(
    mode: PullRequestInboxMode,
    has_repository: bool,
    has_hidden_sections: bool,
) -> AnyElement {
    let (icon, title, description) = if !has_repository {
        (
            Octicon::FileDirectory,
            "No repository selected",
            "Choose a repository from the title bar to load pull requests.",
        )
    } else {
        match mode {
            PullRequestInboxMode::Open if has_hidden_sections => (
                Octicon::GitPullRequest,
                "No pull requests in your inbox",
                "Use Display to show more sections.",
            ),
            PullRequestInboxMode::Open => (
                Octicon::GitPullRequest,
                "No open pull requests",
                "This repository does not have any open pull requests.",
            ),
            PullRequestInboxMode::Closed => (
                Octicon::CheckCircle,
                "No closed pull requests",
                "Closed pull requests will appear here.",
            ),
            PullRequestInboxMode::Drafts => (
                Octicon::CheckCircle,
                inbox_mode_empty_message(mode),
                "Pull requests in this view will appear here.",
            ),
        }
    };

    render_empty_state(icon, title, description)
        .debug_selector(|| "pull-request-inbox-empty-state".to_string())
        .into_any_element()
}

pub(super) fn render_pull_request_inbox_loading() -> AnyElement {
    div()
        .debug_selector(|| "pull-request-inbox-loading".to_string())
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .children((0..12).map(render_pull_request_inbox_skeleton_row))
        .into_any_element()
}

fn render_pull_request_inbox_skeleton_row(index: usize) -> AnyElement {
    let metadata_widths = [112.0, 148.0, 124.0, 136.0];

    div()
        .debug_selector(move || format!("pull-request-inbox-loading-row-{index}"))
        .h(layout::scaled(layout::PULL_REQUEST_ROW_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .overflow_hidden()
        .border_b_1()
        .border_color(color::border_subtle())
        .child(div().h_full().w(px(2.0)).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .justify_center()
                .gap_2()
                .overflow_hidden()
                .px_3()
                .py_2()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            pull_request_inbox_skeleton()
                                .flex_1()
                                .h(px(12.0))
                                .rounded_sm(),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap_2()
                                .child(pull_request_inbox_skeleton().size(px(16.0)).rounded_sm())
                                .when(index % 3 != 2, |element| {
                                    element.child(
                                        pull_request_inbox_skeleton().size(px(16.0)).rounded_sm(),
                                    )
                                }),
                        ),
                )
                .child(
                    pull_request_inbox_skeleton()
                        .w(px(metadata_widths[index % metadata_widths.len()]))
                        .h(px(9.0))
                        .rounded_sm(),
                ),
        )
        .into_any_element()
}

fn pull_request_inbox_skeleton() -> Skeleton {
    Skeleton::new().bg(color::border_strong())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{
        AppContext, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, point, size,
        test::TestWindowExt,
    };
    use harbor_domain::RepoId;
    use harbor_github::{OpenPullRequestSections, PullRequestPage, PullRequestPageCursor};
    use harbor_sync::PullRequestInboxPageInfo;

    use super::*;
    use crate::{
        test_fixtures::pull_request,
        workspace::test_support::{FakeGitHubApi, open_workspace_window},
    };

    #[test]
    fn keeps_existing_pull_request_rows_visible_while_refreshing() {
        assert_eq!(
            pull_request_inbox_body_state(true, false, true),
            PullRequestInboxBodyState::Rows
        );
        assert_eq!(
            pull_request_inbox_body_state(false, true, true),
            PullRequestInboxBodyState::Rows
        );
        assert_eq!(
            pull_request_inbox_body_state(true, false, false),
            PullRequestInboxBodyState::LoadingEmpty
        );
        assert_eq!(
            pull_request_inbox_body_state(false, true, false),
            PullRequestInboxBodyState::ErrorEmpty
        );
    }

    #[gpui::test]
    fn inbox_section_headers_pin_and_push_each_other_out(cx: &mut TestAppContext) {
        let (view, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| {
                let mut view =
                    AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx);
                let rows = |numbers: std::ops::RangeInclusive<u64>| PullRequestPage {
                    pull_requests: numbers
                        .map(|number| {
                            let mut pull_request = pull_request();
                            pull_request.number = number;
                            pull_request
                        })
                        .collect(),
                    total_count: None,
                    next_cursor: None,
                };
                view.pull_request_inbox.install_open_sections(
                    OpenPullRequestSections {
                        review_requested: rows(1..=12),
                        authored: rows(13..=36),
                        ..Default::default()
                    },
                    Default::default(),
                );
                view.pull_request_inbox
                    .show_open_sections(Default::default());
                view
            })
        });
        cx.simulate_resize(size(px(1000.), px(640.)));
        cx.refresh().expect("inbox should render");
        let list = cx.debug_bounds("pull-request-inbox-list").unwrap();
        let review = "sticky-inbox-section-NeedsYourReview";
        let authored = "sticky-inbox-section-YourPullRequests";
        let height = px(layout::PULL_REQUEST_ROW_HEIGHT);
        let scroll_position = point(list.center().x, list.top() + height / 4.0);
        let scroll = |cx: &mut gpui::VisualTestContext, delta| {
            cx.simulate_event(ScrollEvent {
                position: scroll_position,
                delta: ScrollDelta::Pixels(point(px(0.), delta)),
                ..Default::default()
            });
            cx.refresh().expect("inbox should render after scrolling");
        };

        assert!(cx.debug_bounds(review).is_none());
        scroll(cx, -height * 2.0);
        assert_eq!(cx.debug_bounds(review).unwrap().top(), list.top());

        scroll(cx, -height * 10.5);
        assert_eq!(
            cx.debug_bounds(review).unwrap().top(),
            list.top() - height / 2.0
        );
        scroll(cx, -height * 0.5);
        assert!(cx.debug_bounds(review).is_none());
        assert!(cx.debug_bounds(authored).is_none());
        scroll(cx, -height * 2.0);
        assert_eq!(cx.debug_bounds(authored).unwrap().top(), list.top());

        // The pinned header takes the click instead of the row beneath it.
        let selected = view.read_with(cx, |view, _| view.selected_pull_request_index());
        cx.simulate_click(scroll_position, Modifiers::none());
        view.read_with(cx, |view, _| {
            assert_eq!(view.selected_pull_request_index(), selected);
        });
    }

    #[gpui::test]
    async fn pinned_repositories_keep_their_place_until_dragged(cx: &mut TestAppContext) {
        let (view, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| {
                AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx)
            })
        });
        let [alpha, beta, gamma] = ["alpha", "beta", "gamma"].map(|name| RepoId::new("acme", name));
        let sidebar_order = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |view, _| {
                view.repository_state
                    .sidebar_repositories()
                    .cloned()
                    .collect::<Vec<_>>()
            })
        };
        view.update(cx, |view, cx| {
            view.repository_state
                .restore_pinned(vec![alpha.clone(), beta.clone(), gamma.clone()]);
            // Opening a repository makes it the most recent one, which must not reorder pins.
            view.record_selected_repository(gamma.clone(), cx);
            cx.notify();
        });
        cx.refresh().expect("render the sidebar");
        assert_eq!(
            sidebar_order(cx),
            [alpha.clone(), beta.clone(), gamma.clone()]
        );

        let gamma_row = cx
            .debug_bounds("repository-sidebar-acme/gamma")
            .expect("gamma row");
        let alpha_row = cx
            .debug_bounds("repository-sidebar-acme/alpha")
            .expect("alpha row");
        let (from, to) = (gamma_row.center(), alpha_row.center());
        cx.update(|window, cx| window.drag(from, to, cx));
        cx.run_until_parked();
        assert_eq!(sidebar_order(cx), [gamma, alpha, beta]);
    }

    #[gpui::test]
    async fn opened_repositories_stay_in_the_sidebar_until_removed(cx: &mut TestAppContext) {
        let (view, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| {
                AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx)
            })
        });
        let [pinned, a, b, c, d, e, f] =
            ["pinned", "a", "b", "c", "d", "e", "f"].map(|name| RepoId::new("acme", name));
        let open = |repository: &RepoId, cx: &mut gpui::VisualTestContext| {
            view.update(cx, |view, cx| {
                view.set_configured_repository(repository.clone(), cx);
                view.record_selected_repository(repository.clone(), cx);
                cx.notify();
            });
            cx.refresh().expect("render the sidebar");
        };
        let sidebar_order = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |view, _| {
                view.repository_state
                    .sidebar_repositories()
                    .cloned()
                    .collect::<Vec<_>>()
            })
        };
        view.update(cx, |view, _| {
            view.repository_state.restore_pinned(vec![pinned.clone()]);
        });

        open(&b, cx);
        open(&a, cx);
        open(&pinned, cx);
        assert_eq!(sidebar_order(cx), [pinned.clone(), a.clone(), b.clone()]);
        assert!(cx.debug_bounds("repository-sidebar-recent").is_some());
        assert!(cx.debug_bounds("repository-sidebar-acme/b").is_some());

        // The list is full after five, and "b" was opened longest ago.
        for repository in [&c, &d, &e, &a, &f] {
            open(repository, cx);
        }
        assert_eq!(
            sidebar_order(cx),
            [&pinned, &a, &c, &d, &e, &f].map(Clone::clone)
        );

        let row = cx
            .debug_bounds("repository-sidebar-acme/c")
            .expect("row of a recent repository");
        cx.simulate_mouse_down(row.center(), MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        cx.refresh().expect("render the row menu");
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        assert!(!sidebar_order(cx).contains(&c));

        view.update(cx, |view, cx| {
            view.toggle_repository_pin(d.clone(), cx);
            view.toggle_repository_pin(pinned.clone(), cx);
        });
        assert_eq!(
            sidebar_order(cx),
            [&d, &a, &e, &f, &pinned].map(Clone::clone)
        );
    }

    #[gpui::test]
    async fn pagination_footer_sits_at_the_bottom_of_the_inbox(cx: &mut TestAppContext) {
        let (_, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| {
                let mut view =
                    AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx);
                view.set_inbox_rows(
                    (1..=57)
                        .map(|number| {
                            let mut pull_request = pull_request();
                            pull_request.number = number;
                            pull_request
                        })
                        .collect(),
                    cx,
                );
                view.pull_request_inbox
                    .set_page_info(PullRequestInboxPageInfo {
                        total_count: Some(90),
                        next_cursor: Some(PullRequestPageCursor::GraphQl("next".into())),
                    });
                view
            })
        });

        cx.refresh().expect("test window should refresh");
        let list = cx
            .debug_bounds("pull-request-inbox-list")
            .expect("inbox list");
        let footer = cx
            .debug_bounds("pull-request-inbox-page-footer")
            .expect("pagination footer should be visible before scrolling");
        let inbox = cx.debug_bounds("pull-request-inbox").expect("inbox");

        assert_eq!(list.bottom(), footer.top());
        assert!(footer.size.height > px(0.));
        assert_eq!(footer.bottom(), inbox.bottom());
        assert!(cx.debug_bounds("inbox-key-hints").is_some());
    }

    #[gpui::test]
    async fn closed_list_hints_leave_out_approve_and_merge(cx: &mut TestAppContext) {
        let (view, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| {
                AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx)
            })
        });
        cx.refresh().expect("test window should refresh");
        assert!(cx.debug_bounds("inbox-review-key-hints").is_some());

        view.update(cx, |view, cx| {
            view.pull_request_inbox
                .set_mode(PullRequestInboxMode::Closed);
            cx.notify();
        });
        cx.refresh().expect("test window should refresh");

        assert!(cx.debug_bounds("inbox-key-hints").is_some());
        assert!(cx.debug_bounds("inbox-review-key-hints").is_none());
    }

    #[gpui::test]
    async fn sidebar_button_and_shortcut_collapse_the_sidebar_to_a_rail(cx: &mut TestAppContext) {
        let (_, cx) = open_workspace_window(cx, |window, cx| {
            crate::bind_keys(cx);
            cx.new(|cx| {
                let mut view =
                    AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx);
                view.set_inbox_rows(vec![pull_request()], cx);
                view
            })
        });
        let sidebar_width = |cx: &mut gpui::VisualTestContext| {
            cx.refresh().expect("test window should refresh");
            cx.debug_bounds("repository-sidebar")
                .expect("the sidebar should always render")
                .size
                .width
        };
        let expanded = sidebar_width(cx);
        assert!(cx.debug_bounds("repository-sidebar-heading").is_some());

        cx.simulate_keystrokes("cmd-[");
        let collapsed = sidebar_width(cx);
        assert!(collapsed < expanded);
        assert!(cx.debug_bounds("repository-sidebar-heading").is_none());
        assert!(cx.debug_bounds("pull-request-inbox").is_some());

        cx.update(|window, cx| window.click("toggle-sidebar", cx));
        assert_eq!(sidebar_width(cx), expanded);
    }

    #[gpui::test]
    async fn pull_request_inbox_uses_skeleton_rows_while_initial_list_loads(
        cx: &mut TestAppContext,
    ) {
        let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
            let view = cx.new(|cx| {
                AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx)
            });
            view.update(cx, |view, cx| {
                view.set_configured_repository(RepoId::new("acme", "app"), cx);
                view.pull_request_inbox.start_loading();
                cx.notify();
            });
            view
        });

        cx.refresh().expect("test window should refresh");
        assert!(cx.debug_bounds("pull-request-inbox-loading").is_some());
        let loading_row = cx
            .debug_bounds("pull-request-inbox-loading-row-0")
            .expect("pull request skeleton row should render");
        assert_eq!(loading_row.size.height, px(layout::PULL_REQUEST_ROW_HEIGHT));

        view_entity.update(cx, |view, cx| {
            view.set_inbox_rows(vec![pull_request()], cx);
            view.pull_request_inbox.load.succeed();
            cx.notify();
        });
        cx.refresh()
            .expect("test window should refresh after pull requests load");
        assert!(cx.debug_bounds("pull-request-inbox-loading").is_none());

        view_entity.update(cx, |view, cx| {
            view.pull_request_inbox.start_loading();
            cx.notify();
        });
        cx.refresh()
            .expect("loaded pull requests should remain visible during refresh");
        assert!(cx.debug_bounds("pull-request-inbox-loading").is_none());
    }

    #[gpui::test]
    async fn empty_workspace_and_inbox_render_guided_empty_states(cx: &mut TestAppContext) {
        let (view_entity, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| {
                AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx)
            })
        });

        cx.refresh().expect("test window should refresh");
        assert!(cx.debug_bounds("pull-request-inbox-empty-state").is_some());

        view_entity.update(cx, |view, cx| {
            view.repository_state.start_loading();
            cx.notify();
        });
        cx.refresh()
            .expect("repository loading state should render");
        assert!(cx.debug_bounds("pull-request-inbox-loading").is_some());

        view_entity.update(cx, |view, cx| {
            view.repository_state.finish_loading();
            view.set_configured_repository(RepoId::new("acme", "app"), cx);
            view.pull_request_inbox.start_loading();
            cx.notify();
        });
        cx.refresh()
            .expect("inbox loading should continue after repository loading");

        view_entity.update(cx, |view, cx| {
            view.pull_request_inbox.load.succeed();
            cx.notify();
        });
        cx.refresh()
            .expect("an empty result should replace the loading state");
        assert!(cx.debug_bounds("pull-request-inbox-empty-state").is_some());

        view_entity.update(cx, |view, cx| {
            view.pull_request_inbox.start_loading();
            view.pull_request_inbox.load.fail("GitHub is unavailable");
            cx.notify();
        });
        cx.refresh()
            .expect("a failed load should leave the loading state");
    }
}
