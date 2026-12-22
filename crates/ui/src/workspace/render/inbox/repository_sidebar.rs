use crate::gpui_component::{
    Icon, Sizable,
    button::{Button, ButtonVariants},
    menu::{ContextMenuExt, PopupMenuItem},
    tooltip::Tooltip,
};
use gpui::{AnyElement, Context, Div, IntoElement, Render, Stateful, Window, div, prelude::*, px};
use harbor_domain::RepoId;

use crate::{
    async_updates::SessionUpdateExt,
    icons::Octicon,
    visual::{color, layout},
    workspace::{AppView, MainView, state::RepositorySignals},
};

const REPOSITORY_ROW_GROUP: &str = "repository-sidebar-row";

impl AppView {
    pub(in crate::workspace) fn render_repository_sidebar(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let collapsed = self.inbox_ui.sidebar_collapsed;
        let pinned = self
            .repository_state
            .pinned_repositories()
            .map(|repository| {
                self.render_sidebar_repository(repository, cx)
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let recent = self
            .repository_state
            .sidebar_recent_repositories()
            .into_iter()
            .map(|repository| self.render_sidebar_recent_repository(repository, cx))
            .collect::<Vec<_>>();
        let grouped = !pinned.is_empty() && !recent.is_empty();

        let sidebar = div()
            .id("repository-sidebar")
            .overflow_y_scroll()
            .debug_selector(|| "repository-sidebar".to_string())
            .size_full()
            .flex()
            .flex_col()
            .bg(color::content_background())
            .border_r_1()
            .border_color(color::border());

        if collapsed {
            return sidebar
                .items_center()
                .gap_3()
                .py_3()
                .children(self.render_main_view_items(cx))
                .child(render_rail_divider())
                .children(pinned)
                .when(grouped, |element| element.child(render_rail_divider()))
                .children(recent)
                .child(div().flex_1())
                .child(self.render_repository_switcher(cx));
        }

        sidebar
            .gap_0p5()
            .p_2()
            .children(self.render_main_view_items(cx))
            .child(
                div()
                    .debug_selector(|| "repository-sidebar-heading".to_string())
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt_3()
                    .pl_2()
                    .pb_1()
                    .text_xs()
                    .text_color(color::text_muted())
                    .child("Repositories")
                    .child(self.render_repository_switcher(cx)),
            )
            .children(pinned)
            .when(grouped, |element| {
                element.child(
                    div()
                        .debug_selector(|| "repository-sidebar-recent".to_string())
                        .pt_3()
                        .pl_2()
                        .pb_1()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child("Recent"),
                )
            })
            .children(recent)
    }

    fn render_sidebar_repository(
        &self,
        repository: &RepoId,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let current =
            self.main_view != MainView::ForYou && self.current_repository() == Some(repository);
        let signals = self
            .account
            .repository_signals
            .get(repository)
            .copied()
            .unwrap_or_default();
        if self.inbox_ui.sidebar_collapsed {
            self.render_repository_rail_tile(repository, current, signals, cx)
        } else {
            self.render_repository_sidebar_row(repository, current, signals, cx)
        }
    }

    fn render_sidebar_recent_repository(
        &self,
        repository: &RepoId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The open repository always has a row.
        let open = self.repository_state.configured_repo() == Some(repository);
        let view = cx.weak_entity();
        let row = self.render_sidebar_repository(repository, cx);
        let repository = repository.clone();
        row.context_menu(move |menu, _, _| {
            let view = view.clone();
            let repository = repository.clone();
            menu.item(
                PopupMenuItem::new("Remove from Sidebar")
                    .disabled(open)
                    .on_click(move |_, _, cx| {
                        view.update_or_log(
                            cx,
                            "failed to remove a recent repository",
                            |view, cx| view.remove_recent_repository(&repository, cx),
                        );
                    }),
            )
        })
        .into_any_element()
    }

    fn render_main_view_items(&self, cx: &mut Context<Self>) -> [Stateful<Div>; 3] {
        let collapsed = self.inbox_ui.sidebar_collapsed;
        MainView::ALL.map(|main_view| {
            let label = main_view.label();
            let icon = match main_view {
                MainView::ForYou => Octicon::Person,
                MainView::PullRequests => Octicon::GitPullRequest,
                MainView::Actions => Octicon::Play,
            };
            let current = self.main_view == main_view;
            let count = match main_view {
                MainView::ForYou => self.account.for_you.rows().len(),
                MainView::PullRequests | MainView::Actions => 0,
            };
            div()
                .id(label)
                .debug_selector(move || format!("main-view-{label}"))
                .flex_none()
                .flex()
                .items_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_sm()
                .text_color(if current {
                    color::text_primary()
                } else {
                    color::text_secondary()
                })
                .when(current, |element| element.bg(color::row_selected()))
                .hover(|style| style.bg(color::row_hover()))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.show_main_view(main_view, cx);
                }))
                .child(Icon::new(icon).small())
                .map(|element| {
                    if collapsed {
                        element
                            .relative()
                            .size(layout::scaled(28.))
                            .justify_center()
                            .when(count > 0, |element| element.child(render_rail_badge(count)))
                            .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                    } else {
                        element
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .child(label)
                            .when(count > 0, |element| {
                                element.child(
                                    div()
                                        .debug_selector(move || format!("for-you-count-{count}"))
                                        .ml_auto()
                                        .text_xs()
                                        .text_color(color::text_muted())
                                        .child(count.to_string()),
                                )
                            })
                    }
                })
        })
    }

    fn render_repository_sidebar_row(
        &self,
        repository: &RepoId,
        current: bool,
        signals: RepositorySignals,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pinned = self.repository_state.is_pinned(repository);
        let pin_label = if pinned {
            "Unpin repository"
        } else {
            "Pin repository"
        };

        self.repository_item(repository, signals, cx)
            .group(REPOSITORY_ROW_GROUP)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .rounded(px(6.))
            .when(current, |element| element.bg(color::row_selected()))
            .hover(|style| style.bg(color::row_hover()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(if current {
                        color::text_primary()
                    } else {
                        color::text_secondary()
                    })
                    .child(repository.name.clone()),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .min_w(px(20.))
                    .child(
                        render_signals(signals)
                            .group_hover(REPOSITORY_ROW_GROUP, |style| style.opacity(0.)),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_end()
                            .opacity(0.)
                            .group_hover(REPOSITORY_ROW_GROUP, |style| style.opacity(1.))
                            .child(
                                Button::new(format!(
                                    "repository-sidebar-pin-{}",
                                    repository.full_name()
                                ))
                                .accessibility_label(pin_label)
                                .xsmall()
                                .ghost()
                                .icon(if pinned {
                                    Octicon::PinSlash
                                } else {
                                    Octicon::Pin
                                })
                                .tooltip(pin_label)
                                .on_click(cx.listener({
                                    let repository = repository.clone();
                                    move |view, _, _, cx| {
                                        cx.stop_propagation();
                                        view.toggle_repository_pin(repository.clone(), cx);
                                    }
                                })),
                            ),
                    ),
            )
    }

    fn render_repository_rail_tile(
        &self,
        repository: &RepoId,
        current: bool,
        signals: RepositorySignals,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let status_dot = if signals.failing > 0 {
            Some(color::danger())
        } else if signals.ready > 0 {
            Some(color::success())
        } else {
            None
        };

        self.repository_item(repository, signals, cx)
            .relative()
            .flex_none()
            .size(layout::scaled(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .bg(color::row_hover())
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(if current {
                color::text_primary()
            } else {
                color::text_secondary()
            })
            .hover(|style| style.bg(color::row_selected()))
            // GPUI paints an element's own border over its children, so the outline is a
            // child here to stay below the badge and the status dot.
            .when(current, |element| {
                element.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(color::text_primary()),
                )
            })
            .child(repository_initials(&repository.name))
            .when(signals.review_requests > 0, |element| {
                element.child(render_rail_badge(signals.review_requests))
            })
            .when_some(status_dot, |element, dot| {
                element.child(
                    div()
                        .absolute()
                        .bottom(px(-3.))
                        .right(px(-3.))
                        .size(px(8.))
                        .rounded_full()
                        .border_1()
                        .border_color(color::content_background())
                        .bg(dot),
                )
            })
    }

    /// The element both sidebar sizes start from: it opens the repository, spells out its
    /// signals on hover, and, when pinned, drags to a new place among the pins.
    fn repository_item(
        &self,
        repository: &RepoId,
        signals: RepositorySignals,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let tooltip = repository_tooltip(repository, signals);
        let item = div()
            .id(format!("repository-sidebar-{}", repository.full_name()))
            .debug_selector({
                let repository = repository.full_name();
                move || format!("repository-sidebar-{repository}")
            })
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(cx.listener({
                let repository = repository.clone();
                move |view, _, _, cx| {
                    view.select_repository_from_switcher(repository.clone(), cx);
                }
            }));
        if !self.repository_state.is_pinned(repository) {
            return item;
        }

        item.on_drag(
            DraggedRepository(repository.clone()),
            |dragged, _, _, cx| cx.new(|_| dragged.clone()),
        )
        .drag_over::<DraggedRepository>({
            let repository = repository.clone();
            move |style, dragged, _, _| {
                if dragged.0 == repository {
                    style
                } else {
                    style.bg(color::row_selected_active())
                }
            }
        })
        .on_drop(cx.listener({
            let repository = repository.clone();
            move |view, dragged: &DraggedRepository, _, cx| {
                view.move_pinned_repository(&dragged.0, &repository, cx);
            }
        }))
    }
}

fn render_rail_divider() -> Div {
    div()
        .flex_none()
        .w(layout::scaled(20.))
        .h(px(1.))
        .bg(color::border())
}

fn render_rail_badge(count: usize) -> Div {
    div()
        .absolute()
        .top(px(-6.))
        .right(px(-8.))
        .min_w(px(15.))
        .h(px(15.))
        .px(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color::warning())
        .text_color(color::content_background())
        .text_size(px(10.))
        .child(count.to_string())
}

/// A pinned repository being dragged to a new place in the sidebar.
#[derive(Clone)]
struct DraggedRepository(RepoId);

impl Render for DraggedRepository {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color::border_strong())
            .bg(color::elevated_background())
            .text_sm()
            .text_color(color::text_primary())
            .child(self.0.name.clone())
    }
}

fn render_signals(signals: RepositorySignals) -> Div {
    let signal = |icon, count: usize, tint| {
        (count > 0).then(|| {
            div()
                .flex()
                .items_center()
                .gap_0p5()
                .text_color(tint)
                .child(Icon::new(icon).xsmall())
                .child(count.to_string())
        })
    };
    let items = [
        signal(Octicon::Eye, signals.review_requests, color::warning()),
        signal(Octicon::XCircle, signals.failing, color::danger()),
        signal(Octicon::CheckCircle, signals.ready, color::success()),
    ]
    .into_iter()
    .flatten();

    div()
        .flex()
        .items_center()
        .justify_end()
        .gap_2()
        .text_xs()
        .children(items)
}

fn repository_tooltip(repository: &RepoId, signals: RepositorySignals) -> String {
    let signals = [
        (signals.review_requests, "to review"),
        (signals.failing, "failing"),
        (signals.ready, "ready to merge"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, label)| format!("{count} {label}"));

    std::iter::once(repository.full_name())
        .chain(signals)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The first letter of each word in a repository name, such as "BA" for "beacon-agent".
fn repository_initials(name: &str) -> String {
    name.split(['-', '_', '.', ' '])
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_initials_take_the_first_letter_of_up_to_two_words() {
        assert_eq!(repository_initials("beacon"), "B");
        assert_eq!(repository_initials("beacon-agent"), "BA");
        assert_eq!(repository_initials("status_site_v2"), "SS");
        assert_eq!(repository_initials(""), "");
    }

    #[test]
    fn repository_tooltip_lists_only_signals_that_need_the_viewer() {
        let repository = RepoId::new("beacon-dev", "beacon");
        assert_eq!(
            repository_tooltip(
                &repository,
                RepositorySignals {
                    review_requests: 2,
                    failing: 0,
                    ready: 1,
                }
            ),
            "beacon-dev/beacon · 2 to review · 1 ready to merge"
        );
        assert_eq!(
            repository_tooltip(&repository, RepositorySignals::default()),
            "beacon-dev/beacon"
        );
    }
}
