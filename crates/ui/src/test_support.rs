mod fake_github;
mod queues;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div,
};

use harbor_github::GitHubError;

use crate::gpui_component::{Root, Theme, ThemeMode};
use crate::pull_request_detail::{PullRequestDetailEvent, PullRequestDetailView};
pub(crate) use fake_github::FakeGitHubApi;

pub(crate) fn init_test_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
    });
}

/// Opens a pull request detail view on its own, without a workspace around it.
pub(crate) fn open_detail_view(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
) -> (Entity<PullRequestDetailView>, &mut VisualTestContext) {
    init_test_theme(cx);

    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        view_entity = Some(cx.new(|cx| PullRequestDetailView::new(api, window, cx)));
        Root::new(cx.new(|_| EmptyHarness), window, cx)
    });

    (view_entity.expect("detail view should be created"), cx)
}

/// Opens a pull request detail view as the window's content, so tests can check its layout.
/// `setup` runs before the first frame.
pub(crate) fn open_detail_window(
    cx: &mut TestAppContext,
    api: Arc<FakeGitHubApi>,
    setup: impl FnOnce(&mut PullRequestDetailView, &mut Context<PullRequestDetailView>),
) -> (Entity<PullRequestDetailView>, &mut VisualTestContext) {
    init_test_theme(cx);

    let mut view_entity = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let detail = cx.new(|cx| {
            let mut detail = PullRequestDetailView::new(api, window, cx);
            setup(&mut detail, cx);
            detail
        });
        view_entity = Some(detail.clone());
        Root::new(cx.new(|_| DetailHarness(detail)), window, cx)
    });

    (view_entity.expect("detail view should be created"), cx)
}

struct DetailHarness(Entity<PullRequestDetailView>);

impl Render for DetailHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().child(self.0.clone())
    }
}

/// The statuses, errors and inbox requests a detail view reported, which the workspace would
/// act on.
#[derive(Clone, Default)]
pub(crate) struct DetailReports(Rc<RefCell<RecordedReports>>);

#[derive(Default)]
struct RecordedReports {
    status: String,
    errors: Vec<String>,
    inbox_requests: Vec<&'static str>,
}

impl DetailReports {
    pub(crate) fn record(view: &Entity<PullRequestDetailView>, cx: &mut VisualTestContext) -> Self {
        let reports = Self::default();
        cx.update(|_, cx| {
            cx.subscribe(view, {
                let reports = reports.clone();
                move |_, event, _| {
                    let mut reports = reports.0.borrow_mut();
                    match event {
                        PullRequestDetailEvent::Status(status) => reports.status = status.clone(),
                        PullRequestDetailEvent::Error(message) => {
                            reports.status = message.clone();
                            reports.errors.push(message.clone());
                        }
                        PullRequestDetailEvent::InboxStale => reports.inbox_requests.push("stale"),
                        PullRequestDetailEvent::ReloadInbox => {
                            reports.inbox_requests.push("reload");
                        }
                        _ => {}
                    }
                }
            })
            .detach();
        });
        reports
    }

    /// The latest status or error, as the workspace status bar would show it.
    pub(crate) fn status(&self) -> String {
        self.0.borrow().status.clone()
    }

    pub(crate) fn errors(&self) -> Vec<String> {
        self.0.borrow().errors.clone()
    }

    /// What the inbox was asked to do, in order: `"stale"` to reload when next shown, and
    /// `"reload"` to reload now.
    pub(crate) fn inbox_requests(&self) -> Vec<&'static str> {
        self.0.borrow().inbox_requests.clone()
    }
}

pub(crate) struct EmptyHarness;

impl Render for EmptyHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(crate) fn github_error(message: &str) -> GitHubError {
    GitHubError::Transport(message.to_string())
}

pub(crate) fn assert_calls_unordered(mut actual: Vec<String>, expected: Vec<&str>) {
    let mut expected = expected.into_iter().map(str::to_string).collect::<Vec<_>>();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
}
