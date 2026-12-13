use crate::workspace::Overlay;
use std::collections::HashSet;

use crate::gpui_component::{
    Disableable, Icon, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    popover::{Popover, PopoverState},
};
use gpui::{
    Anchor, Context, Div, Entity, Stateful, UniformList, div, prelude::*, px, uniform_list,
};
use harbor_domain::RepoId;

use crate::{
    icons::Octicon,
    visual::color,
    widgets::dropdown::{dropdown_menu_section, dropdown_menu_separator, dropdown_menu_surface},
    workspace::{AppView, RepositorySwitcherChoice, normalized_search_query},
};

use super::repository_switcher_rows::{
    handle_repository_switcher_key, render_switcher_empty_row, render_switcher_error_row,
    render_switcher_loading_row, render_switcher_notice_row, render_switcher_repository_row,
    render_switcher_typed_repository_row, repository_switcher_list_height,
};

impl AppView {
    pub(in crate::workspace) fn render_repository_switcher(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().clone();
        let repository_label = self.header_repository_label();
        let repository_search_value = self
            .repository_state
            .repository_search_input
            .read(cx)
            .value();
        let repository_switcher_disabled = self.github_auth_gate_visible();
        let open =
            !repository_switcher_disabled && self.is_overlay_open(Overlay::RepositorySwitcher);
        // Ranking every repository is only worth it while the menu shows them.
        let menu = open.then(|| {
            let choices = self.repository_switcher_choices(cx);
            RepositorySwitcherMenu {
                view: view.clone(),
                search_input: self.repository_state.repository_search_input.clone(),
                pinned_repositories: self
                    .repository_state
                    .pinned_repositories()
                    .cloned()
                    .collect(),
                current_repository: self.current_repository().cloned(),
                error: self.repository_state.error().map(str::to_string),
                notice: self.repository_state.notice().map(str::to_string),
                is_loading: self.repository_state.is_loading(),
                selection: self
                    .repository_state
                    .repository_switcher_selection
                    .min(choices.len().saturating_sub(1)),
                has_query: !normalized_search_query(&repository_search_value).is_empty(),
                choices,
            }
        });

        let repository_switcher_trigger = Button::new("repository-switcher")
            .accessibility_label("Switch repository")
            .small()
            .compact()
            .dropdown_caret(!repository_switcher_disabled)
            .disabled(repository_switcher_disabled)
            .ghost()
            .child(
                div()
                    .debug_selector(|| "repository-switcher-label".to_string())
                    .min_w_0()
                    .truncate()
                    .font_medium()
                    .text_color(color::text_primary())
                    .child(repository_label),
            );

        Popover::new("repository-switcher-popover")
            .appearance(false)
            .anchor(Anchor::TopLeft)
            .open(open)
            .on_open_change({
                let view = view.clone();
                move |open, window, cx| {
                    view.update(cx, |view, cx| {
                        if view.github_auth_gate_visible() {
                            view.close_overlay(Overlay::RepositorySwitcher);
                            cx.notify();
                            return;
                        }

                        view.set_overlay_open(Overlay::RepositorySwitcher, *open, cx);
                        if *open {
                            view.set_status("Repository search opened".to_string(), cx);
                            view.repository_state.repository_search_input.update(
                                cx,
                                |input, cx| {
                                    input.set_value("", window, cx);
                                    input.focus(window, cx);
                                },
                            );
                            view.reset_repository_switcher_selection(cx);
                        }
                        cx.notify();
                    });
                }
            })
            .trigger(repository_switcher_trigger)
            .content(move |_, _window, popover_cx| {
                menu.as_ref().map_or_else(
                    || div().into_any_element(),
                    |menu| menu.render(popover_cx).into_any_element(),
                )
            })
    }
}

/// What the open repository menu shows, captured when the header renders.
struct RepositorySwitcherMenu {
    view: Entity<AppView>,
    search_input: Entity<InputState>,
    choices: Vec<RepositorySwitcherChoice>,
    pinned_repositories: HashSet<RepoId>,
    current_repository: Option<RepoId>,
    error: Option<String>,
    notice: Option<String>,
    is_loading: bool,
    selection: usize,
    has_query: bool,
}

impl RepositorySwitcherMenu {
    fn render(&self, popover_cx: &mut Context<PopoverState>) -> Stateful<Div> {
        let popover = popover_cx.entity().clone();
        let mut menu = dropdown_menu_surface(popover_cx, 340.0)
            .id("repository-switcher-menu")
            .on_key_down({
                let view = self.view.clone();
                move |event, _, cx| {
                    handle_repository_switcher_key(event, &view, cx);
                }
            })
            .max_h(px(520.))
            .overflow_hidden()
            .flex()
            .flex_col()
            .p_1()
            .child(
                Input::new(&self.search_input)
                    .small()
                    .appearance(false)
                    .cleanable(true)
                    .prefix(
                        Icon::new(Octicon::Search)
                            .xsmall()
                            .text_color(color::text_muted()),
                    ),
            )
            .child(dropdown_menu_separator());

        if let Some(error) = self.error.clone() {
            menu = menu.child(render_switcher_error_row(error));
        }

        if let Some(notice) = self.notice.clone() {
            menu = menu.child(render_switcher_notice_row(notice));
        }

        if self.is_loading {
            menu = menu.child(render_switcher_loading_row("Loading repositories…"));
        }

        if self.choices.is_empty() {
            let label = if self.has_query || self.is_loading {
                "Type owner/repo to open a repository"
            } else {
                "No repositories found. Type owner/repo to open a repository"
            };
            return menu.child(render_switcher_empty_row(label));
        }

        let (pinned_choices, repository_choices): (Vec<_>, Vec<_>) = self
            .choices
            .iter()
            .cloned()
            .enumerate()
            .partition(|(_, choice)| self.pinned_repositories.contains(choice.repository()));
        if !pinned_choices.is_empty() {
            menu = menu
                .child(dropdown_menu_section("Pinned").pt_1())
                .child(self.render_choice_list("pinned-repository-list", pinned_choices, &popover));
        }
        if !repository_choices.is_empty() {
            menu = menu
                .child(dropdown_menu_section("Repositories").pt_1())
                .child(self.render_choice_list(
                    "repository-switcher-list",
                    repository_choices,
                    &popover,
                ));
        }

        menu
    }

    /// One virtualized section. Each choice keeps its index in the whole menu, which is what
    /// keyboard selection counts in.
    fn render_choice_list(
        &self,
        id: &'static str,
        choices: Vec<(usize, RepositorySwitcherChoice)>,
        popover: &Entity<PopoverState>,
    ) -> UniformList {
        let choice_count = choices.len();
        let list_height = repository_switcher_list_height(choice_count);
        let current_repository = self.current_repository.clone();
        let pinned_repositories = self.pinned_repositories.clone();
        let selection = self.selection;
        let view = self.view.clone();
        let popover = popover.clone();
        uniform_list(id, choice_count, move |range, _window, _cx| {
            let mut rows = Vec::with_capacity(range.len());

            for row_index in range {
                let Some((selection_index, choice)) = choices.get(row_index).cloned() else {
                    continue;
                };
                let current = current_repository.as_ref() == Some(choice.repository());
                let highlighted = selection_index == selection;
                let view = view.clone();
                let popover = popover.clone();

                let row = match &choice {
                    RepositorySwitcherChoice::Cached(repository) => {
                        let pinned = pinned_repositories.contains(repository);
                        render_switcher_repository_row(
                            repository,
                            current,
                            highlighted,
                            pinned,
                            view.clone(),
                        )
                    }
                    RepositorySwitcherChoice::Typed(repository) => {
                        render_switcher_typed_repository_row(repository, highlighted)
                    }
                };

                rows.push(row.on_click(move |_, window, cx| {
                    view.update(cx, |view, cx| {
                        view.select_repository_choice_from_switcher(choice.clone(), cx);
                        view.close_transient_ui(cx);
                        cx.notify();
                    });
                    popover.update(cx, |popover, cx| {
                        popover.dismiss(window, cx);
                    });
                }));
            }

            rows
        })
        .h(list_height)
        .w_full()
        .min_h_0()
    }
}
