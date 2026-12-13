use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, TestAppContext, VisualTestContext, Window};

use harbor_domain::PullRequest;

use crate::gpui_component::Root;
use crate::test_support::EmptyHarness;
pub(crate) use crate::test_support::{FakeGitHubApi, init_test_theme};
use crate::workspace::{AppView, SelectionChange, inbox::PullRequestInboxPagination};

impl AppView {
    /// Replaces the inbox rows and selects the first, as a freshly loaded inbox does.
    pub(crate) fn set_inbox_rows(&mut self, rows: Vec<PullRequest>, cx: &mut Context<Self>) {
        self.pull_request_inbox
            .restore_snapshot(rows, PullRequestInboxPagination::default());
        self.select_pull_request_row(0, cx);
    }

    /// Edits an inbox row, and the selection when it is the same pull request.
    pub(crate) fn update_inbox_row(
        &mut self,
        index: usize,
        update: impl FnOnce(&mut PullRequest),
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.pull_request_inbox.rows_mut().get_mut(index) else {
            return;
        };
        update(row);
        let row = row.clone();
        if self.is_selected_pull_request(&row) {
            self.change_selection(SelectionChange::Keep(Some(row)), cx);
        }
    }
}

pub(crate) fn init_workspace_service_test(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
) -> (Entity<AppView>, &mut VisualTestContext) {
    init_test_theme(cx);

    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new_with_github_api(api, window, cx));
        view_entity = Some(view);
        Root::new(cx.new(|_| EmptyHarness), window, cx)
    });

    (
        view_entity.expect("workspace service test AppView should be created"),
        cx,
    )
}

/// A workspace whose inbox already holds `rows`, with the first one selected.
pub(crate) fn init_workspace_with_inbox(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
    rows: Vec<PullRequest>,
) -> (Entity<AppView>, &mut VisualTestContext) {
    let (view, cx) = init_workspace_service_test(cx, api);
    view.update(cx, |view, cx| view.set_inbox_rows(rows, cx));
    (view, cx)
}

pub(crate) fn open_workspace_window(
    cx: &mut TestAppContext,
    build_view: impl FnOnce(&mut Window, &mut App) -> Entity<AppView>,
) -> (Entity<AppView>, &mut VisualTestContext) {
    init_test_theme(cx);

    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = build_view(window, cx);
        view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    (view_entity.expect("test AppView should be created"), cx)
}
