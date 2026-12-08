use gpui::{Context, IntoElement, div, prelude::*, px};

use crate::{
    actions::OpenCommandPalette,
    panels::render_key_hint,
    visual::{color, layout},
    workspace::{AppView, PullRequestInboxMode},
};

fn mode_color(mode: PullRequestInboxMode) -> gpui::Rgba {
    match mode {
        PullRequestInboxMode::Open => color::success(),
        PullRequestInboxMode::NeedsReview => color::warning(),
        PullRequestInboxMode::Authored => color::accent(),
        PullRequestInboxMode::FailingChecks => color::danger(),
        PullRequestInboxMode::ReadyToMerge => color::success(),
        PullRequestInboxMode::Drafts | PullRequestInboxMode::Closed => color::text_muted(),
    }
}

impl AppView {
    pub(crate) fn render_inbox_views_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current_mode = self.pull_request_inbox.mode();

        div()
            .debug_selector(|| "pull-request-views-sidebar".to_string())
            .size_full()
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .bg(color::content_background())
            .border_r_1()
            .border_color(color::border())
            .child(div().pb_2().child(self.render_repository_switcher(cx)))
            .child(self.render_pull_request_inbox_search(cx))
            .child(render_sidebar_command(
                "views-sidebar-commands",
                "Commands",
                "⌘K",
                cx.listener(|view, _, window, cx| {
                    view.open_command_palette(&OpenCommandPalette, window, cx);
                }),
            ))
            .child(
                div()
                    .px_2()
                    .pt_4()
                    .pb_1()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child("Views"),
            )
            .children(PullRequestInboxMode::ALL.into_iter().map(|mode| {
                let selected = mode == current_mode;
                div()
                    .id(("pull-request-view", mode as usize))
                    .h(layout::scaled(30.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .rounded(px(6.))
                    .text_sm()
                    .cursor_pointer()
                    .text_color(if selected {
                        color::text_primary()
                    } else {
                        color::text_secondary()
                    })
                    .when(selected, |element| element.bg(color::row_selected()))
                    .hover(|style| style.bg(color::row_hover()))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.select_pull_request_inbox_mode(mode, cx);
                    }))
                    .child(
                        div()
                            .size(px(12.))
                            .flex_none()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(mode_color(mode)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.pull_request_inbox_label(mode)),
                    )
                    .children(self.pull_request_inbox_mode_count(mode).map(|count| {
                        div()
                            .text_xs()
                            .text_color(color::text_muted())
                            .child(count.to_string())
                    }))
            }))
    }
}

fn render_sidebar_command(
    id: &'static str,
    label: &'static str,
    key: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(layout::scaled(30.))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .rounded(px(6.))
        .text_sm()
        .text_color(color::text_secondary())
        .cursor_pointer()
        .hover(|style| style.bg(color::row_hover()))
        .on_click(on_click)
        .child(div().flex_1().child(label))
        .child(render_key_hint(key))
}
