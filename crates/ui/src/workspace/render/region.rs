use gpui::{
    AnyElement, Context, Entity, IntoElement, Render, Subscription, WeakEntity, Window, div,
    prelude::*,
};

use crate::{
    pull_request_detail::PullRequestDetailView,
    workspace::{AppView, log_entity_update_error},
};

/// A cached slice of a view rendered as its own view. Scrolling a list notifies the view
/// that renders it, so keeping each scrollable area in its own view means a scroll frame
/// only rebuilds that area instead of the whole window.
pub(crate) struct WorkspaceRegion<V: 'static> {
    source: WeakEntity<V>,
    render: fn(&mut V, &mut Context<V>) -> AnyElement,
    _subscription: Subscription,
}

impl<V: 'static> WorkspaceRegion<V> {
    fn new(
        source: &Entity<V>,
        render: fn(&mut V, &mut Context<V>) -> AnyElement,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            source: source.downgrade(),
            render,
            _subscription: cx.observe(source, |_, _, cx| cx.notify()),
        }
    }
}

impl<V: 'static> Render for WorkspaceRegion<V> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.source.update(cx, self.render) {
            Ok(content) => Some(content),
            Err(error) => {
                log_entity_update_error("failed to render workspace region", error);
                None
            }
        };

        div().size_full().flex().flex_col().children(content)
    }
}

pub(crate) struct WorkspaceRegions {
    pub(super) inbox_sidebar: Entity<WorkspaceRegion<AppView>>,
    // The refresh spinner requests animation frames without invalidating the rows.
    pub(super) inbox_header: Entity<WorkspaceRegion<AppView>>,
    pub(super) inbox_rows: Entity<WorkspaceRegion<AppView>>,
}

impl WorkspaceRegions {
    pub(super) fn new(cx: &mut Context<AppView>) -> Self {
        let workspace = cx.entity();
        Self {
            inbox_sidebar: cx.new(|cx| {
                WorkspaceRegion::new(
                    &workspace,
                    |view, cx| view.render_inbox_views_sidebar(cx).into_any_element(),
                    cx,
                )
            }),
            inbox_header: cx.new(|cx| {
                WorkspaceRegion::new(
                    &workspace,
                    |view, cx| {
                        view.render_pull_request_inbox_header(view.pull_request_inbox.mode(), cx)
                            .into_any_element()
                    },
                    cx,
                )
            }),
            inbox_rows: cx.new(|cx| {
                WorkspaceRegion::new(
                    &workspace,
                    |view, cx| view.render_pull_request_inbox_rows(cx).into_any_element(),
                    cx,
                )
            }),
        }
    }
}

pub(crate) struct DetailRegions {
    pub(super) changed_files: Entity<WorkspaceRegion<PullRequestDetailView>>,
    pub(super) panel: Entity<WorkspaceRegion<PullRequestDetailView>>,
}

impl DetailRegions {
    pub(super) fn new(cx: &mut Context<PullRequestDetailView>) -> Self {
        let detail = cx.entity();
        Self {
            changed_files: cx.new(|cx| {
                WorkspaceRegion::new(
                    &detail,
                    |view, cx| view.render_changed_files_sidebar(cx).into_any_element(),
                    cx,
                )
            }),
            panel: cx.new(|cx| {
                WorkspaceRegion::new(
                    &detail,
                    |view, cx| {
                        let pull_request = view.selected_pull_request().cloned();
                        view.render_panel(pull_request.as_ref(), cx)
                            .into_any_element()
                    },
                    cx,
                )
            }),
        }
    }
}
