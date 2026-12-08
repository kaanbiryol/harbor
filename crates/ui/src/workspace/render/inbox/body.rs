use crate::gpui_component::skeleton::Skeleton;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, uniform_list};

use super::pull_request_row::{render_pull_request_group_row, render_pull_request_row};
use crate::{
    icons::Octicon,
    panels::{render_empty_state, render_error_panel_card},
    visual::{color, layout},
    workspace::{AppView, PullRequestInboxListRow, PullRequestInboxMode},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PullRequestInboxBodyState {
    LoadingEmpty,
    ErrorEmpty,
    ErrorRows,
    Empty,
    Rows,
}

fn pull_request_inbox_body_state(
    is_loading: bool,
    has_load_error: bool,
    has_pull_requests: bool,
) -> PullRequestInboxBodyState {
    match (is_loading, has_load_error, has_pull_requests) {
        (true, _, true) => PullRequestInboxBodyState::Rows,
        (true, _, false) => PullRequestInboxBodyState::LoadingEmpty,
        (false, true, true) => PullRequestInboxBodyState::ErrorRows,
        (false, true, false) => PullRequestInboxBodyState::ErrorEmpty,
        (false, false, true) => PullRequestInboxBodyState::Rows,
        (false, false, false) => PullRequestInboxBodyState::Empty,
    }
}

impl AppView {
    pub(crate) fn pull_request_workspace_loading(&self) -> bool {
        self.pull_request_inbox.load.is_loading()
            || (!self.repository_state.has_configured_repo() && self.repository_state.is_loading())
    }

    pub(super) fn render_pull_request_inbox_body(
        &self,
        current_mode: PullRequestInboxMode,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let load_error = self.pull_request_inbox.load.error().map(str::to_string);
        let visible_pull_request_indices = self.visible_pull_request_indices();
        let has_active_filters = self.has_active_pull_request_filters();
        let body_state = pull_request_inbox_body_state(
            self.pull_request_workspace_loading(),
            load_error.is_some(),
            !self.pull_request_inbox.pull_requests.is_empty(),
        );
        let rows_available = matches!(
            body_state,
            PullRequestInboxBodyState::ErrorRows | PullRequestInboxBodyState::Rows
        );
        let show_filtered_empty = (rows_available
            || body_state == PullRequestInboxBodyState::Empty)
            && has_active_filters
            && visible_pull_request_indices.is_empty();
        let has_repository = self.repository_state.has_configured_repo();
        let show_page_footer = rows_available
            && (self.pull_request_inbox_total_pages() > 1
                || self.pull_request_inbox.page_load.is_loading()
                || self.pull_request_inbox.page_load.error().is_some());
        let list_rows = self.pull_request_inbox_list_rows();
        let pull_request_list_item_count = list_rows.len();
        let show_list = rows_available && pull_request_list_item_count > 0;
        let mut body = Vec::new();

        match body_state {
            PullRequestInboxBodyState::LoadingEmpty => {
                body.push(render_pull_request_inbox_loading());
            }
            PullRequestInboxBodyState::ErrorRows => {
                body.push(
                    div()
                        .id("pull-request-inbox-refresh-error")
                        .p_2()
                        .border_b_1()
                        .border_color(color::border())
                        .child(render_error_panel_card(format!(
                            "Refresh failed: {}",
                            load_error.clone().unwrap_or_default()
                        )))
                        .into_any_element(),
                );
            }
            PullRequestInboxBodyState::ErrorEmpty => {
                body.push(
                    div()
                        .flex_1()
                        .p_3()
                        .child(render_error_panel_card(
                            load_error.clone().unwrap_or_default(),
                        ))
                        .into_any_element(),
                );
            }
            PullRequestInboxBodyState::Empty if show_filtered_empty => {}
            PullRequestInboxBodyState::Empty => {
                body.push(render_pull_request_inbox_empty_state(
                    current_mode,
                    has_repository,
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
                    .child(
                        uniform_list(
                            "pull-request-inbox-rows",
                            pull_request_list_item_count,
                            cx.processor(
                                move |view, range: std::ops::Range<usize>, _window, cx| {
                                    let prefetch_indices = list_rows
                                        .get(range.clone())
                                        .into_iter()
                                        .flatten()
                                        .filter_map(|row| match row {
                                            PullRequestInboxListRow::PullRequest(index) => {
                                                Some(*index)
                                            }
                                            PullRequestInboxListRow::Group(..) => None,
                                        });
                                    view.prefetch_visible_pull_request_row_enrichments(
                                        prefetch_indices,
                                        cx,
                                    );
                                    let mut rows = Vec::with_capacity(range.len());

                                    for row_index in range {
                                        let index = match list_rows.get(row_index) {
                                            Some(PullRequestInboxListRow::PullRequest(index)) => {
                                                *index
                                            }
                                            Some(PullRequestInboxListRow::Group(group, count)) => {
                                                rows.push(render_pull_request_group_row(
                                                    *group, *count,
                                                ));
                                                continue;
                                            }
                                            None => continue,
                                        };
                                        let Some(pr) =
                                            view.pull_request_inbox.pull_requests.get(index)
                                        else {
                                            continue;
                                        };
                                        rows.push(render_pull_request_row(
                                            index,
                                            pr,
                                            index == view.selected_pull_request_index(),
                                            cx,
                                        ));
                                    }

                                    rows
                                },
                            ),
                        )
                        .track_scroll(&self.inbox_ui.list_scroll)
                        .flex_1()
                        .min_h_0()
                        .w_full(),
                    )
                    .into_any_element(),
            );
        }

        if show_page_footer {
            body.push(self.render_pull_request_inbox_page_footer(cx));
        }

        body
    }
}

fn render_pull_request_inbox_empty_state(
    mode: PullRequestInboxMode,
    has_repository: bool,
) -> AnyElement {
    let (icon, title, description) = if !has_repository {
        (
            Octicon::FileDirectory,
            "No repository selected",
            "Choose a repository from the title bar to load pull requests.",
        )
    } else {
        match mode {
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
            PullRequestInboxMode::NeedsReview => (
                Octicon::CheckCircle,
                "Nothing to review",
                "You're all caught up. No pull requests currently need your review.",
            ),
            PullRequestInboxMode::Authored
            | PullRequestInboxMode::FailingChecks
            | PullRequestInboxMode::ReadyToMerge
            | PullRequestInboxMode::Drafts => (
                Octicon::CheckCircle,
                mode.empty_message(),
                "Pull requests in this view will appear here.",
            ),
        }
    };

    render_empty_state(icon, title, description)
        .debug_selector(|| "pull-request-inbox-empty-state".to_string())
        .into_any_element()
}

fn render_pull_request_inbox_loading() -> AnyElement {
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

    use gpui::{AppContext, TestAppContext};
    use harbor_domain::RepoId;
    use harbor_github::PullRequestPageCursor;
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
            PullRequestInboxBodyState::ErrorRows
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
    async fn pagination_footer_fits_between_the_list_and_key_hints(cx: &mut TestAppContext) {
        let (_, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| {
                let mut view =
                    AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx);
                view.pull_request_inbox.pull_requests = (1..=57)
                    .map(|number| {
                        let mut pull_request = pull_request();
                        pull_request.number = number;
                        pull_request
                    })
                    .collect();
                view.pull_request_inbox
                    .set_page_info(PullRequestInboxPageInfo {
                        total_count: Some(90),
                        next_cursor: Some(PullRequestPageCursor::GraphQl("next".into())),
                        ..PullRequestInboxPageInfo::default()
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
        let hints = cx.debug_bounds("inbox-key-hints").expect("keyboard hints");

        assert_eq!(list.bottom(), footer.top());
        assert!(footer.size.height > px(0.));
        assert_eq!(footer.bottom(), hints.top());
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
                view.repository_state
                    .select_repository(RepoId::new("acme", "app"));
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
            view.pull_request_inbox.pull_requests = vec![pull_request()];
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
            view.repository_state
                .select_repository(RepoId::new("acme", "app"));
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
