use gpui::{Context, Entity, IntoElement, prelude::*};

use crate::{widgets::region::WorkspaceRegion, workspace::AppView};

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
