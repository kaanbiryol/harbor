use crate::gpui_component::{
    Icon, Sizable,
    button::{Button, ButtonVariants},
    spinner::Spinner,
};
use gpui::{App, Div, Entity, IntoElement, KeyDownEvent, Rems, Stateful, div, prelude::*, px};
use harbor_domain::RepoId;

use crate::{
    icons::Octicon,
    panels::people::render_avatar,
    visual::{color, layout},
    workspace::AppView,
};

const REPOSITORY_SWITCHER_ROW_HEIGHT: f32 = 28.;
const REPOSITORY_SWITCHER_MAX_VISIBLE_ROWS: usize = 10;

pub(super) fn render_switcher_empty_row(label: impl Into<String>) -> impl IntoElement {
    div()
        .px_2()
        .py_2()
        .text_sm()
        .text_color(color::text_muted())
        .child(label.into())
}

pub(super) fn render_switcher_loading_row(label: &'static str) -> impl IntoElement {
    div()
        .px_2()
        .py_2()
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .text_color(color::text_muted())
        .child(Spinner::new().small())
        .child(label)
}

pub(super) fn render_switcher_error_row(error: String) -> impl IntoElement {
    div()
        .mx_1()
        .mb_1()
        .border_1()
        .border_color(color::danger_background())
        .bg(color::danger_background())
        .px_2()
        .py_2()
        .text_xs()
        .text_color(color::danger())
        .child(error)
}

pub(super) fn render_switcher_notice_row(notice: String) -> impl IntoElement {
    div()
        .mx_1()
        .mb_1()
        .border_1()
        .border_color(color::border())
        .bg(color::elevated_background())
        .px_2()
        .py_2()
        .text_xs()
        .text_color(color::text_muted())
        .child(notice)
}

const REPOSITORY_ROW_GROUP: &str = "repository-switcher-row";

fn switcher_row(id: impl Into<gpui::ElementId>, highlighted: bool) -> Stateful<Div> {
    div()
        .id(id)
        .group(REPOSITORY_ROW_GROUP)
        .h(layout::scaled(REPOSITORY_SWITCHER_ROW_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .rounded(px(6.))
        .text_size(layout::scaled(13.))
        .cursor_pointer()
        .when(highlighted, |element| element.bg(color::row_selected()))
        .hover(|element| element.bg(color::row_hover()))
}

fn render_repository_name(repository: &RepoId) -> impl IntoElement {
    div().flex_1().min_w_0().truncate().child(
        gpui::StyledText::new(format!("{}/{}", repository.owner, repository.name)).with_highlights(
            [(
                0..repository.owner.len() + 1,
                gpui::HighlightStyle::color(color::text_muted().into()),
            )],
        ),
    )
}

pub(super) fn render_switcher_repository_row(
    repository: &RepoId,
    current: bool,
    highlighted: bool,
    pinned: bool,
    view: Entity<AppView>,
) -> Stateful<Div> {
    let repository_for_pin = repository.clone();
    let pin_label = if pinned {
        "Unpin repository"
    } else {
        "Pin repository"
    };
    switcher_row(
        format!("switcher-repository-{}", repository.full_name()),
        highlighted,
    )
    .child(render_avatar(&repository.owner, None, 16.))
    .child(render_repository_name(repository))
    .child(
        div()
            .flex_none()
            .opacity(0.)
            .group_hover(REPOSITORY_ROW_GROUP, |style| style.opacity(1.))
            .child(
                Button::new(format!("pin-{}", repository.full_name()))
                    .accessibility_label(pin_label)
                    .xsmall()
                    .ghost()
                    .icon(if pinned {
                        Octicon::PinSlash
                    } else {
                        Octicon::Pin
                    })
                    .tooltip(pin_label)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        view.update(cx, |view, cx| {
                            view.toggle_repository_pin(repository_for_pin.clone(), cx);
                        });
                    }),
            ),
    )
    .when(current, |element| {
        element.child(
            Icon::new(Octicon::Check)
                .xsmall()
                .flex_none()
                .text_color(color::accent()),
        )
    })
}

pub(super) fn repository_switcher_list_height(repository_count: usize) -> Rems {
    layout::scaled(
        REPOSITORY_SWITCHER_ROW_HEIGHT
            * repository_count.min(REPOSITORY_SWITCHER_MAX_VISIBLE_ROWS) as f32,
    )
}

pub(super) fn render_switcher_typed_repository_row(
    repository: &RepoId,
    highlighted: bool,
) -> Stateful<Div> {
    switcher_row(
        format!("switcher-typed-repository-{}", repository.full_name()),
        highlighted,
    )
    .child(
        Icon::new(Octicon::ArrowRight)
            .xsmall()
            .flex_none()
            .text_color(color::text_muted()),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(color::text_secondary())
            .child(format!("Open {}", repository.full_name())),
    )
}

pub(super) fn handle_repository_switcher_key(
    event: &KeyDownEvent,
    view: &Entity<AppView>,
    cx: &mut App,
) {
    if event.keystroke.modifiers.modified() {
        return;
    }

    match event.keystroke.key.as_str() {
        "up" => {
            cx.stop_propagation();
            view.update(cx, |view, cx| {
                view.move_repository_switcher_selection(-1, cx);
            });
        }
        "down" => {
            cx.stop_propagation();
            view.update(cx, |view, cx| {
                view.move_repository_switcher_selection(1, cx);
            });
        }
        _ => {}
    }
}
