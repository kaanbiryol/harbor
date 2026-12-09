mod fake_github;
mod queues;

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, div,
};

use harbor_domain::PullRequest;

use crate::gpui_component::{Root, Theme, ThemeMode};
use crate::workspace::AppView;
pub(crate) use fake_github::FakeGitHubApi;

impl AppView {
    /// Replaces the inbox rows and selects the first, as a freshly loaded inbox does.
    pub(crate) fn set_inbox_rows(&mut self, rows: Vec<PullRequest>, cx: &mut Context<Self>) {
        self.pull_request_inbox.pull_requests = rows;
        self.select_pull_request_row(0, cx);
    }

    /// Edits an inbox row, and the selection when it is the same pull request.
    pub(crate) fn update_inbox_row(
        &mut self,
        index: usize,
        update: impl FnOnce(&mut PullRequest),
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.pull_request_inbox.pull_requests.get_mut(index) else {
            return;
        };
        update(row);
        let row = row.clone();
        if self.is_selected_pull_request(&row) {
            self.set_selected_pull_request(Some(row), cx);
        }
    }
}

pub(crate) fn init_test_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
    });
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

struct EmptyHarness;

impl Render for EmptyHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
