use std::ops::Range;

use crate::{
    date_time::waiting_label,
    gpui_component::{
        Icon, Sizable, StyledExt,
        menu::{ContextMenuExt, PopupMenuItem},
    },
    icons::Octicon,
    visual::{color, layout},
    widgets::{inline_code_text, region::WorkspaceRegion, render_empty_state},
    workspace::{
        AppView, MainView, PullRequestInboxListRow,
        for_you::{ForYouItem, ForYouRow},
        notifications::{NotificationInbox, notification_subject_icon},
    },
};
use gpui::{
    AnyElement, App, Context, Div, Entity, IntoElement, Stateful, StyleRefinement, div, prelude::*,
    px, uniform_list,
};
use harbor_domain::{
    notifications::{NotificationSubject, NotificationThread, NotificationThreadAction},
    preferences::ForYouLayout,
};

use super::{
    body::{InboxSectionHeaders, render_pull_request_inbox_loading},
    pull_request_row::{
        PullRequestRowDetails, inbox_row, pull_request_row, render_pull_request_group_row,
        render_row_number, render_row_source, render_row_time,
    },
    section_options::{
        SectionChange, SectionOption, SectionOptions, move_section, render_section_options,
    },
};

impl AppView {
    pub(in crate::workspace::render) fn render_for_you(
        &self,
        rows: Entity<WorkspaceRegion<AppView>>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let for_you = &self.account.for_you;
        let body = if !for_you.rows().is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(rows.cached(StyleRefinement::default().size_full()))
                .into_any_element()
        } else if for_you.load.error().is_some() {
            render_empty_state(
                Octicon::Alert,
                "Couldn’t load pull requests",
                "Press ⌘R to try again.",
            )
            .into_any_element()
        } else if for_you.load.is_loaded() {
            render_empty_state(
                Octicon::CheckCircle,
                "Nothing needs you",
                "Review requests and your own pull requests that need a fix or a reply, or are ready to merge, appear here, along with mentions and assignments.",
            )
            .debug_selector(|| "for-you-empty-state".to_string())
            .into_any_element()
        } else {
            render_pull_request_inbox_loading()
        };

        div()
            .debug_selector(|| "for-you".to_string())
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(color::panel_background())
            .overflow_hidden()
            .child(
                div()
                    .h_11()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pl_5()
                    .pr_3()
                    .border_b_1()
                    .border_color(color::border())
                    .text_sm()
                    .font_medium()
                    .child(MainView::ForYou.label())
                    .child(self.render_for_you_display_options(cx)),
            )
            .child(body)
    }

    fn render_for_you_display_options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let options_view = view.clone();

        render_section_options(
            MainView::ForYou.label(),
            self.preferences.loading,
            move |cx| {
                let workspace = options_view.read(cx);
                let layout = &workspace.preferences.value.for_you;
                let notifications_available = workspace.notification_checks_enabled()
                    && !workspace.notification_inbox.read(cx).is_unavailable();
                SectionOptions {
                    sections: layout
                        .sections
                        .iter()
                        .filter(|preference| {
                            notifications_available || !preference.section.lists_notifications()
                        })
                        .map(|preference| SectionOption {
                            group: preference.section.group(),
                            visible: preference.visible,
                        })
                        .collect(),
                    customized: *layout != ForYouLayout::default(),
                    error: workspace.preferences.error.clone(),
                }
            },
            move |change, cx| {
                view.update(cx, |view, cx| {
                    view.update_preferences(
                        |preferences| change_for_you_layout(&mut preferences.for_you, change),
                        cx,
                    );
                });
            },
        )
    }

    pub(in crate::workspace::render) fn render_for_you_rows(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let list_rows = self.account.for_you.list_rows();
        let section_headers = InboxSectionHeaders::new(&list_rows, None);
        uniform_list(
            "for-you-rows",
            list_rows.len(),
            cx.processor(move |view, range: Range<usize>, _, cx| {
                let selected = view.account.for_you.selected_index();
                list_rows
                    .get(range)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|row| match *row {
                        PullRequestInboxListRow::Group(group, count) => {
                            Some(render_pull_request_group_row(group, count, None))
                        }
                        PullRequestInboxListRow::PullRequest(index) => {
                            let row = view.account.for_you.rows().get(index)?;
                            Some(render_for_you_row(
                                index,
                                row,
                                Some(index) == selected,
                                view.notification_inbox.clone(),
                                cx,
                            ))
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_decoration(section_headers)
        .track_scroll(&self.account.for_you.list_scroll)
        .size_full()
    }
}

fn change_for_you_layout(layout: &mut ForYouLayout, change: SectionChange) {
    match change {
        SectionChange::Move { moved, target } => move_section(
            &mut layout.sections,
            |preference| preference.section.group(),
            moved,
            target,
        ),
        SectionChange::SetVisible(group, visible) => {
            if let Some(preference) = layout
                .sections
                .iter_mut()
                .find(|preference| preference.section.group() == group)
            {
                preference.visible = visible;
            }
        }
        SectionChange::Reset => *layout = ForYouLayout::default(),
    }
}

fn render_for_you_row(
    index: usize,
    row: &ForYouRow,
    selected: bool,
    inbox: Entity<NotificationInbox>,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let time_label = row.waiting_since.map(waiting_label);
    let time_width = layout::scaled(108.).into();
    let (element, url) = match &row.item {
        ForYouItem::PullRequest {
            pull_request,
            notification,
        } => (
            pull_request_row(
                index,
                pull_request,
                PullRequestRowDetails {
                    source: pull_request.repo.full_name(),
                    notification: notification.as_ref().map(|thread| thread.reason.label()),
                    time_label,
                    time_width,
                },
                selected,
                cx,
            ),
            pull_request.url.clone(),
        ),
        ForYouItem::Notification(thread) => (
            notification_row(index, thread, selected, cx)
                .child(render_row_time(time_label, time_width)),
            thread.html_url(),
        ),
    };
    let thread_id = row.notification().map(|thread| thread.id.clone());
    element
        .on_click(cx.listener(move |view, _, _, cx| view.open_for_you_row(index, cx)))
        .context_menu(move |menu, _, _| {
            let url = url.clone();
            menu.item(
                PopupMenuItem::new("Open in Browser").on_click(move |_, _, cx| cx.open_url(&url)),
            )
            .when_some(thread_id.clone(), |menu, thread_id| {
                let inbox = inbox.clone();
                menu.item(PopupMenuItem::new("Mark Notification as Done").on_click(
                    move |_, _, cx| {
                        inbox.update(cx, |inbox, cx| {
                            inbox.update_thread(
                                thread_id.clone(),
                                NotificationThreadAction::MarkDone,
                                cx,
                            );
                        });
                    },
                ))
            })
        })
        .into_any_element()
}

/// Lines up with `pull_request_row`, up to the time that both end in.
fn notification_row(
    index: usize,
    thread: &NotificationThread,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let number = match thread.subject {
        NotificationSubject::PullRequest(number) | NotificationSubject::Issue(number) => {
            Some(number)
        }
        NotificationSubject::Other => None,
    };
    inbox_row(index, selected)
        .debug_selector(|| format!("for-you-notification-{}", thread.id))
        .child(render_row_number(number, cx))
        .child(
            Icon::new(notification_subject_icon(thread.subject))
                .xsmall()
                .text_color(color::text_muted()),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(color::text_primary())
                .child(inline_code_text(&thread.title)),
        )
        .child(render_row_source(thread.repo.full_name(), cx))
        // Notifications name no comments, checks or author.
        .child(div().flex_none().w(px(36.)))
        .child(div().flex_none().w(px(16.)))
        .child(div().flex_none().w(px(20.)))
}
