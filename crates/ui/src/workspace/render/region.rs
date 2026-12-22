use gpui::{Context, Entity, IntoElement, prelude::*};

use super::repository_actions::{render_repository_workflow_runs, render_workflow_sidebar};
use crate::{widgets::region::WorkspaceRegion, workspace::AppView};

pub(crate) struct WorkspaceRegions {
    pub(super) inbox_sidebar: Entity<WorkspaceRegion<AppView>>,
    // The refresh spinner requests animation frames without invalidating the rows.
    pub(super) inbox_header: Entity<WorkspaceRegion<AppView>>,
    pub(super) inbox_rows: Entity<WorkspaceRegion<AppView>>,
    pub(super) for_you_rows: Entity<WorkspaceRegion<AppView>>,
    pub(super) workflows: Entity<WorkspaceRegion<AppView>>,
    pub(super) workflow_runs: Entity<WorkspaceRegion<AppView>>,
}

impl WorkspaceRegions {
    pub(super) fn new(cx: &mut Context<AppView>) -> Self {
        let workspace = cx.entity();
        Self {
            inbox_sidebar: cx.new(|cx| {
                WorkspaceRegion::new(
                    &workspace,
                    |view, cx| view.render_repository_sidebar(cx).into_any_element(),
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
            for_you_rows: cx.new(|cx| {
                WorkspaceRegion::new(
                    &workspace,
                    |view, cx| view.render_for_you_rows(cx).into_any_element(),
                    cx,
                )
            }),
            workflows: cx.new(|cx| {
                WorkspaceRegion::new(
                    &workspace,
                    |view, cx| {
                        render_workflow_sidebar(&view.repository_actions, cx).into_any_element()
                    },
                    cx,
                )
            }),
            workflow_runs: cx.new(|cx| {
                WorkspaceRegion::new(
                    &workspace,
                    |view, cx| {
                        render_repository_workflow_runs(&view.repository_actions, cx)
                            .into_any_element()
                    },
                    cx,
                )
            }),
        }
    }
}
