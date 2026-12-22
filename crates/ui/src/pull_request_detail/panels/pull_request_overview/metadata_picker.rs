use crate::gpui_component::{
    Icon, Sizable,
    avatar::Avatar,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    list::ListItem,
    popover::{Popover, PopoverState},
    scroll::ScrollableElement,
    spinner::Spinner,
};
use crate::people::render_initial_avatar;
use crate::widgets::parse_label_color;
use crate::widgets::render_inline_error;
use crate::{
    icons::Octicon,
    pull_request_detail::{PullRequestDetailView, PullRequestMetadataField},
    visual::{Tone, color, layout, tone_colors},
    widgets::dropdown::dropdown_menu_surface,
};
use gpui::{Anchor, AnyElement, Context, Div, Entity, IntoElement, div, prelude::*, px};
use harbor_domain::{Label, PullRequest, PullRequestMetadataOptions, PullRequestPerson};

impl PullRequestDetailView {
    /// With `empty_label` the trigger reads as inline text ("Add reviewer…") in place of an
    /// empty value; without it the trigger is a small plus button beside existing values,
    /// whose menu can also remove them.
    pub(super) fn render_metadata_add_control(
        &self,
        field: PullRequestMetadataField,
        empty_label: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = self.pull_request_metadata_input(field);
        let view = cx.entity().clone();
        let field_name = field.name();
        div()
            .debug_selector(move || format!("add-{field_name}-control"))
            .flex_none()
            .child(
                Popover::new(format!("add-{field_name}-popover"))
                    .appearance(false)
                    .anchor(if empty_label.is_some() {
                        Anchor::TopLeft
                    } else {
                        Anchor::TopRight
                    })
                    .on_open_change({
                        let input = input.clone();
                        let view = view.clone();
                        move |open, window, cx| {
                            if *open {
                                input.update(cx, |input, cx| input.focus(window, cx));
                                view.update(cx, |view, cx| {
                                    view.load_pull_request_metadata_options(cx);
                                });
                            }
                        }
                    })
                    .trigger({
                        let action_label = match empty_label {
                            Some(label) => label.to_string(),
                            None => format!("Add or remove {field_name}s"),
                        };
                        let button = Button::new(format!("open-add-{field_name}"))
                            .accessibility_label(action_label.clone())
                            .xsmall()
                            .compact();
                        match empty_label {
                            Some(label) => button.ghost().px_0().child(
                                div()
                                    .text_size(layout::scaled(13.0))
                                    .text_color(color::text_muted())
                                    .child(label),
                            ),
                            None => button.icon(Octicon::Plus).ghost().tooltip(action_label),
                        }
                    })
                    .content(move |_, _window, popover_cx| {
                        render_metadata_menu(field, &input, &view, popover_cx)
                    }),
            )
            .into_any_element()
    }
}

/// The open menu: a filter input, the matching choices (the applied ones checked) and an
/// entry that adds what was typed.
fn render_metadata_menu(
    field: PullRequestMetadataField,
    input: &Entity<InputState>,
    view: &Entity<PullRequestDetailView>,
    popover_cx: &mut Context<PopoverState>,
) -> Div {
    let field_name = field.name();
    let popover = popover_cx.entity().clone();
    // Filtering every option is only needed while the menu is open, so it runs here instead
    // of on each sidebar render.
    let input_value = input.read(popover_cx).value();
    let query = input_value.trim();
    let query = match field {
        PullRequestMetadataField::Reviewer | PullRequestMetadataField::Assignee => {
            query.trim_start_matches('@')
        }
        PullRequestMetadataField::Label => query,
    };
    let display_query = query.to_string();
    let query = query.to_lowercase();
    let input_is_empty = query.is_empty();
    let workspace = view.read(popover_cx);
    let choices = metadata_choices(
        field,
        &workspace.pull_request_editor.metadata_options.options,
        workspace.selected_pull_request(),
        &query,
    );
    let has_exact_choice = choices
        .iter()
        .any(|choice| choice.name.eq_ignore_ascii_case(&query));
    let choices_loading = workspace.pull_request_editor.metadata_options.loading;
    let choices_error = workspace.pull_request_editor.metadata_options.error.clone();
    let action_running = workspace
        .action_runtime
        .pull_request_metadata_action_running();
    let mut content = dropdown_menu_surface(popover_cx, 280.0)
        .debug_selector(move || format!("add-{field_name}-menu"))
        .max_h(px(360.0))
        .overflow_hidden()
        .p_1()
        .flex()
        .flex_col()
        .child(
            Input::new(input)
                .small()
                .appearance(false)
                .cleanable(true)
                .disabled(action_running)
                .prefix(
                    Icon::new(Octicon::Search)
                        .xsmall()
                        .text_color(color::text_muted()),
                ),
        )
        .child(div().my_1().border_t_1().border_color(color::border()));
    if !choices.is_empty() {
        content = content.child(render_metadata_choice_list(
            field,
            &choices,
            action_running,
            input,
            view,
            &popover,
        ));
    }
    if choices_loading {
        content = content.child(
            div()
                .px_2()
                .py_3()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .text_xs()
                .text_color(color::text_muted())
                .child(Spinner::new().small())
                .child("Loading choices…"),
        );
    } else if let Some(choices_error) = choices_error {
        content = content.child(render_inline_error(choices_error).px_2().py_2());
    } else if choices.is_empty() && input_is_empty {
        let empty_message = match field {
            PullRequestMetadataField::Reviewer => "No reviewers available",
            PullRequestMetadataField::Assignee => "No assignees available",
            PullRequestMetadataField::Label => "No labels available",
        };
        content = content.child(
            div()
                .px_2()
                .py_3()
                .flex()
                .justify_center()
                .text_xs()
                .text_color(color::text_muted())
                .child(empty_message),
        );
    }

    if !choices_loading && !input_is_empty && !has_exact_choice {
        let add_label = match field {
            PullRequestMetadataField::Reviewer | PullRequestMetadataField::Assignee => {
                format!("Add @{display_query}")
            }
            PullRequestMetadataField::Label => {
                format!("Add \"{display_query}\"")
            }
        };
        let view = view.clone();
        content = content
            .when(!choices.is_empty(), |element| {
                element.child(div().my_1().border_t_1().border_color(color::border()))
            })
            .child(
                render_metadata_menu_item(
                    format!("add-pull-request-{field_name}"),
                    Icon::new(Octicon::Plus)
                        .xsmall()
                        .text_color(color::text_muted())
                        .into_any_element(),
                    add_label,
                    action_running,
                )
                .suffix(|_, _| div().text_xs().text_color(color::text_muted()).child("↵"))
                .on_click(move |_, window, cx| {
                    view.update(cx, |view, cx| {
                        view.add_pull_request_metadata(field, window, cx);
                    });
                    popover.update(cx, |popover, cx| {
                        popover.dismiss(window, cx);
                    });
                }),
            );
    }

    content
}

fn render_metadata_choice_list(
    field: PullRequestMetadataField,
    choices: &[MetadataChoice],
    action_running: bool,
    input: &Entity<InputState>,
    view: &Entity<PullRequestDetailView>,
    popover: &Entity<PopoverState>,
) -> impl IntoElement + use<> {
    let field_name = field.name();
    div()
        .max_h(px(240.0))
        .overflow_y_scrollbar()
        .children(choices.iter().enumerate().map(|(index, choice)| {
            let name = choice.name.clone();
            let selected_name = name.clone();
            let input = input.clone();
            let view = view.clone();
            let popover = popover.clone();
            let applied = choice.applied;
            render_metadata_menu_item(
                format!("metadata-{field_name}-choice-{index}"),
                render_metadata_choice_leading(
                    field,
                    &name,
                    choice.avatar_url.clone(),
                    choice.label_color.as_deref(),
                ),
                name,
                action_running,
            )
            .when(applied, |item| {
                item.suffix(|_, _| {
                    Icon::new(Octicon::Check)
                        .xsmall()
                        .text_color(color::accent())
                })
            })
            .on_click(move |_, window, cx| {
                if applied {
                    view.update(cx, |view, cx| {
                        view.remove_pull_request_metadata(field, selected_name.clone(), window, cx);
                    });
                } else {
                    input.update(cx, |input, cx| {
                        input.set_value(&selected_name, window, cx);
                    });
                    view.update(cx, |view, cx| {
                        view.add_pull_request_metadata(field, window, cx);
                    });
                }
                popover.update(cx, |popover, cx| {
                    popover.dismiss(window, cx);
                });
            })
        }))
}

fn render_metadata_menu_item(
    id: String,
    leading: AnyElement,
    label: String,
    disabled: bool,
) -> ListItem {
    ListItem::new(id)
        .w_full()
        .h(layout::scaled(28.0))
        .px_2()
        .py_0()
        .rounded_xs()
        .disabled(disabled)
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .child(leading)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(layout::scaled(13.0))
                        .text_color(color::text_primary())
                        .child(label),
                ),
        )
}

const MAX_METADATA_CHOICES: usize = 20;

#[derive(Debug, Eq, PartialEq)]
struct MetadataChoice {
    name: String,
    avatar_url: Option<String>,
    label_color: Option<String>,
    /// Already on the pull request, so choosing it removes it.
    applied: bool,
}

/// The values already on the pull request, then the options that could be added, keeping
/// those whose name contains the lowercase `query`.
fn metadata_choices(
    field: PullRequestMetadataField,
    options: &PullRequestMetadataOptions,
    pull_request: Option<&PullRequest>,
    query: &str,
) -> Vec<MetadataChoice> {
    let matches_query = |choice: &MetadataChoice| choice.name.to_lowercase().contains(query);
    let mut choices = match (field, pull_request) {
        (_, None) => Vec::new(),
        (PullRequestMetadataField::Reviewer, Some(pull_request)) => {
            person_choices(&pull_request.requested_reviewers, true)
        }
        (PullRequestMetadataField::Assignee, Some(pull_request)) => {
            person_choices(&pull_request.assignees, true)
        }
        (PullRequestMetadataField::Label, Some(pull_request)) => {
            label_choices(&pull_request.labels, true)
        }
    };
    let mut available = match field {
        PullRequestMetadataField::Reviewer => person_choices(&options.reviewers, false),
        PullRequestMetadataField::Assignee => person_choices(&options.assignees, false),
        PullRequestMetadataField::Label => label_choices(&options.labels, false),
    };
    available.retain(|choice| {
        let is_author = field == PullRequestMetadataField::Reviewer
            && pull_request
                .is_some_and(|pull_request| choice.name.eq_ignore_ascii_case(&pull_request.author));
        !is_author
            && matches_query(choice)
            && !choices
                .iter()
                .any(|applied| applied.name.eq_ignore_ascii_case(&choice.name))
    });
    available.truncate(MAX_METADATA_CHOICES);
    choices.retain(matches_query);
    choices.append(&mut available);
    choices
}

fn person_choices(people: &[PullRequestPerson], applied: bool) -> Vec<MetadataChoice> {
    people
        .iter()
        .map(|person| MetadataChoice {
            name: person.login.clone(),
            avatar_url: person.avatar_url.clone(),
            label_color: None,
            applied,
        })
        .collect()
}

fn label_choices(labels: &[Label], applied: bool) -> Vec<MetadataChoice> {
    labels
        .iter()
        .map(|label| MetadataChoice {
            name: label.name.clone(),
            avatar_url: None,
            label_color: label.color.clone(),
            applied,
        })
        .collect()
}

fn render_metadata_choice_leading(
    field: PullRequestMetadataField,
    name: &str,
    avatar_url: Option<String>,
    label_color: Option<&str>,
) -> AnyElement {
    match field {
        PullRequestMetadataField::Reviewer | PullRequestMetadataField::Assignee => {
            if let Some(avatar_url) = avatar_url {
                Avatar::new()
                    .rounded_full()
                    .src(avatar_url)
                    .name(name.to_string())
                    .with_size(px(18.0))
                    .into_any_element()
            } else {
                render_initial_avatar(name, 18.0).into_any_element()
            }
        }
        PullRequestMetadataField::Label => div()
            .size(px(10.0))
            .flex_none()
            .rounded_full()
            .bg(label_color
                .and_then(parse_label_color)
                .unwrap_or_else(|| tone_colors(Tone::Neutral).text))
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use harbor_domain::{PullRequestMetadataOptions, PullRequestPerson};

    use super::*;
    use crate::test_fixtures::pull_request;

    fn person(login: &str) -> PullRequestPerson {
        PullRequestPerson {
            login: login.to_string(),
            avatar_url: None,
        }
    }

    #[test]
    fn lists_requested_reviewers_before_the_ones_to_add_matching_the_query() {
        let mut pull_request = pull_request();
        pull_request.author = "author".to_string();
        pull_request.requested_reviewers = vec![person("Requested")];
        let options = PullRequestMetadataOptions {
            reviewers: vec![
                person("author"),
                person("requested"),
                person("octocat"),
                person("hubot"),
            ],
            ..PullRequestMetadataOptions::default()
        };

        let names = |query: &str| {
            metadata_choices(
                PullRequestMetadataField::Reviewer,
                &options,
                Some(&pull_request),
                query,
            )
            .into_iter()
            .map(|choice| (choice.name, choice.applied))
            .collect::<Vec<_>>()
        };

        let expected = |choices: &[(&str, bool)]| {
            choices
                .iter()
                .map(|(name, applied)| (name.to_string(), *applied))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(""),
            expected(&[("Requested", true), ("octocat", false), ("hubot", false)])
        );
        assert_eq!(names("oct"), expected(&[("octocat", false)]));
        assert_eq!(names("req"), expected(&[("Requested", true)]));
    }
}
