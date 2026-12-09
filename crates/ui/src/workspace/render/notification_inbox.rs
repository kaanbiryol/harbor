use crate::gpui_component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    popover::{Popover, PopoverState},
    scroll::ScrollableElement,
};
use gpui::{
    Anchor, App, Context, Div, Entity, FontWeight, IntoElement, SharedString, div, prelude::*, px,
};
use harbor_domain::notifications::{
    NotificationSubject, NotificationThread, NotificationThreadAction,
};

use crate::{
    date_time::natural_time_label, dropdown::dropdown_menu_surface, icons::Octicon,
    panels::ImmediateTooltip, visual::color, workspace::AppView,
};

const PANEL_WIDTH: f32 = 420.;

impl AppView {
    /// The title bar bell; hidden for sign-ins that cannot read GitHub notifications.
    pub(super) fn render_notification_inbox_control(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if self
            .account
            .notification_state
            .notification_inbox_unavailable
            || !self.notification_checks_enabled()
            || !self.github_api.has_auth()
        {
            return None;
        }

        let view = cx.entity();
        let unread = self.unread_notification_count();
        let trigger = Button::new("notification-inbox")
            .accessibility_label("Notifications")
            .ghost()
            .small()
            .compact()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(color::text_secondary())
                    .child(Icon::new(Octicon::Bell).small())
                    .when(unread > 0, |element| {
                        element.child(
                            div()
                                .px_1()
                                .rounded_full()
                                .bg(color::accent())
                                .text_color(gpui::white())
                                .child(unread.to_string()),
                        )
                    }),
            );

        Some(
            Popover::new("notification-inbox-popover")
                .appearance(false)
                .anchor(Anchor::TopRight)
                .on_open_change({
                    let view = view.clone();
                    move |open, _, cx| {
                        if *open {
                            view.update(cx, |view, cx| view.refresh_notification_inbox(cx));
                        }
                    }
                })
                .trigger(ImmediateTooltip::new(
                    "notification-inbox-tooltip",
                    "Notifications",
                    trigger,
                ))
                .content(move |_, _, popover_cx| render_notification_panel(&view, popover_cx)),
        )
    }
}

fn render_notification_panel(view: &Entity<AppView>, cx: &mut Context<PopoverState>) -> Div {
    let popover = cx.entity();
    let state = &view.read(cx).account.notification_state;
    let show_all = state.inbox_show_all;
    let threads = state.inbox_threads.clone();
    let has_unread = threads.iter().flatten().any(|thread| thread.unread);
    let visible = threads
        .as_ref()
        .map(|threads| {
            threads
                .iter()
                .filter(|thread| show_all || thread.unread)
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let empty_message = match (&threads, show_all) {
        (None, _) => "Loading notifications…",
        (Some(_), false) => "You're all caught up",
        (Some(_), true) => "No notifications",
    };

    dropdown_menu_surface(cx, PANEL_WIDTH)
        .debug_selector(|| "notification-inbox-panel".to_string())
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .h(px(40.))
                .border_b_1()
                .border_color(color::border())
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color::text_primary())
                        .child("Notifications"),
                )
                .child(filter_button(
                    "notification-filter-unread",
                    "Unread",
                    !show_all,
                    false,
                    view,
                ))
                .child(filter_button(
                    "notification-filter-all",
                    "All",
                    show_all,
                    true,
                    view,
                ))
                .child(
                    Button::new("notification-mark-all-read")
                        .icon(Octicon::Check)
                        .xsmall()
                        .ghost()
                        .disabled(!has_unread)
                        .tooltip("Mark all as read")
                        .on_click({
                            let view = view.clone();
                            move |_, _, cx| {
                                view.update(cx, |view, cx| view.mark_all_notifications_read(cx));
                            }
                        }),
                ),
        )
        .child(
            div()
                .id("notification-inbox-threads")
                .max_h(px(480.))
                .overflow_y_scrollbar()
                .when(visible.is_empty(), |element| {
                    element.child(
                        div()
                            .px_3()
                            .py_6()
                            .text_sm()
                            .text_center()
                            .text_color(color::text_muted())
                            .child(empty_message),
                    )
                })
                .children(
                    visible
                        .into_iter()
                        .map(|thread| render_thread_row(thread, view, &popover)),
                ),
        )
}

fn filter_button(
    id: &'static str,
    label: &'static str,
    selected: bool,
    show_all: bool,
    view: &Entity<AppView>,
) -> Button {
    let view = view.clone();
    Button::new(id)
        .label(label)
        .xsmall()
        .when(selected, |button| button.outline())
        .when(!selected, |button| button.ghost())
        .on_click(move |_, _, cx| {
            view.update(cx, |view, cx| {
                view.set_notification_inbox_show_all(show_all, cx)
            });
        })
}

fn render_thread_row(
    thread: NotificationThread,
    view: &Entity<AppView>,
    popover: &Entity<PopoverState>,
) -> impl IntoElement {
    let group: SharedString = format!("notification-row-{}", thread.id).into();
    let icon = match thread.subject {
        NotificationSubject::PullRequest(_) => Octicon::GitPullRequest,
        NotificationSubject::Issue(_) => Octicon::IssueOpened,
        NotificationSubject::Other => Octicon::Bell,
    };
    let subject = match thread.subject {
        NotificationSubject::PullRequest(number) | NotificationSubject::Issue(number) => {
            format!("{}#{number}", thread.repo.name)
        }
        NotificationSubject::Other => thread.repo.full_name(),
    };
    let open_view = view.clone();
    let open_popover = popover.clone();
    let thread_id = thread.id.clone();

    div()
        .id(SharedString::from(format!(
            "notification-thread-{}",
            thread.id
        )))
        .group(group.clone())
        .relative()
        .flex()
        .gap_2p5()
        .px_3()
        .py_2p5()
        .border_b_1()
        .border_color(color::border())
        .cursor_pointer()
        .hover(|style| style.bg(color::row_hover()))
        .on_click(move |_, window, cx| {
            open_popover.update(cx, |popover, cx| popover.dismiss(window, cx));
            open_view.update(cx, |view, cx| view.open_notification_thread(&thread_id, cx));
        })
        .child(
            div()
                .flex_none()
                .relative()
                .mt_0p5()
                .text_color(if thread.unread {
                    color::text_primary()
                } else {
                    color::text_muted()
                })
                .child(Icon::new(icon).small())
                .when(thread.unread, |element| {
                    element.child(
                        div()
                            .absolute()
                            .top(px(-2.))
                            .right(px(-3.))
                            .size(px(6.))
                            .rounded_full()
                            .bg(color::accent()),
                    )
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(format!("{subject} · {}", thread.reason.label())),
                        )
                        .child(
                            div()
                                .flex_none()
                                .group_hover(group.clone(), |style| style.opacity(0.))
                                .child(natural_time_label(thread.updated_at)),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .line_clamp(2)
                        .text_color(if thread.unread {
                            color::text_primary()
                        } else {
                            color::text_secondary()
                        })
                        .child(thread.title.clone()),
                ),
        )
        .child(
            div()
                .absolute()
                .top(px(6.))
                .right(px(8.))
                .flex()
                .gap_0p5()
                .rounded_md()
                .bg(color::elevated_background())
                .opacity(0.)
                .group_hover(group, |style| style.opacity(1.))
                .when(thread.unread, |element| {
                    element.child(thread_action_button(
                        &thread.id,
                        NotificationThreadAction::MarkRead,
                        view,
                    ))
                })
                .child(thread_action_button(
                    &thread.id,
                    NotificationThreadAction::MarkDone,
                    view,
                ))
                .child(thread_action_button(
                    &thread.id,
                    NotificationThreadAction::Unsubscribe,
                    view,
                )),
        )
}

fn thread_action_button(
    thread_id: &str,
    action: NotificationThreadAction,
    view: &Entity<AppView>,
) -> Button {
    let (name, icon, tooltip) = match action {
        NotificationThreadAction::MarkRead => ("read", Octicon::Eye, "Mark as read"),
        NotificationThreadAction::MarkDone => ("done", Octicon::Check, "Done"),
        NotificationThreadAction::Unsubscribe => ("unsubscribe", Octicon::Bell, "Unsubscribe"),
    };
    let view = view.clone();
    let thread_id = thread_id.to_string();
    Button::new(SharedString::from(format!(
        "notification-{name}-{thread_id}"
    )))
    .icon(icon)
    .xsmall()
    .ghost()
    .tooltip(tooltip)
    .on_click(move |_, _, cx: &mut App| {
        cx.stop_propagation();
        view.update(cx, |view, cx| {
            view.update_notification_thread(thread_id.clone(), action, cx);
        });
    })
}
