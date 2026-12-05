use crate::gpui_component::{
    ActiveTheme, Disableable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    switch::Switch,
};
use gpui::{AnyElement, App, Entity, IntoElement, div, prelude::*};
use harbor_domain::preferences::{
    AppPreferences, PreferredEditor, PreferredTerminal, RefreshInterval,
};
use harbor_git::ExternalApp;

use crate::{
    visual::{color, opacity},
    workspace::{
        AppView, SettingsSection,
        settings::{preferred_editor_app, preferred_terminal_app},
    },
};

pub(super) fn render_preferences(
    view: Entity<AppView>,
    section: SettingsSection,
    cx: &App,
) -> AnyElement {
    let state = view.read(cx);
    let preferences = &state.preferences.value;
    let disabled = state.preferences.loading;
    let content = div().flex().flex_col().gap_5().min_w_0();
    let interval_choices = || {
        RefreshInterval::ALL
            .map(|interval| (interval, interval.label().to_string()))
            .to_vec()
    };
    match section {
        SettingsSection::General => content
            .child(group(
                Some("Refresh"),
                [
                    row(
                        "While Harbor is active",
                        "Pull requests, reviews, and checks.",
                        choice(
                            "settings-focused-refresh",
                            preferences.focused_refresh,
                            interval_choices(),
                            disabled,
                            view.clone(),
                            |preferences, value| preferences.focused_refresh = value,
                        ),
                    ),
                    row(
                        "In the background",
                        "Also sets how quickly notifications arrive.",
                        choice(
                            "settings-background-refresh",
                            preferences.background_refresh,
                            interval_choices(),
                            disabled,
                            view.clone(),
                            |preferences, value| preferences.background_refresh = value,
                        ),
                    ),
                ],
            ))
            .child(group(
                Some("Diffs and logs"),
                [
                    row(
                        "Code font size",
                        "Text size in diffs and workflow logs.",
                        choice(
                            "settings-code-font-size",
                            preferences.code_font_size,
                            [10.0, 11.0, 12.0, 12.5, 13.0, 14.0, 16.0, 18.0, 20.0, 24.0]
                                .map(|size| (size, format!("{size} px")))
                                .to_vec(),
                            disabled,
                            view.clone(),
                            |preferences, value| preferences.code_font_size = value,
                        ),
                    ),
                    row(
                        "Wrap long diff lines",
                        "Fit long lines within the diff panel.",
                        toggle(
                            "settings-wrap-diff-lines",
                            "Wrap long diff lines",
                            preferences.wrap_diff_lines,
                            disabled,
                            view,
                            |preferences, value| preferences.wrap_diff_lines = value,
                        ),
                    ),
                ],
            ))
            .into_any_element(),
        SettingsSection::Notifications => {
            let notifications = &preferences.notifications;
            let events_disabled = disabled || !notifications.enabled;
            let delivery = match preferences.background_refresh.duration() {
                Some(_) => format!(
                    "Checked {} while Harbor is in the background. Change this in General.",
                    preferences.background_refresh.label().to_lowercase()
                ),
                None => "Background refresh is off, so notifications can't arrive. Turn it on in General.".to_string(),
            };
            let event = |id, title, description, checked, update: fn(&mut AppPreferences, bool)| {
                row(
                    title,
                    description,
                    toggle(id, title, checked, events_disabled, view.clone(), update),
                )
            };
            content
                .child(group(
                    None,
                    [row(
                        "Desktop notifications",
                        delivery,
                        toggle(
                            "settings-notifications",
                            "Desktop notifications",
                            notifications.enabled,
                            disabled,
                            view.clone(),
                            |preferences, value| preferences.notifications.enabled = value,
                        ),
                    )],
                ))
                .child(
                    div()
                        .when(events_disabled, |element| {
                            element.opacity(opacity::DEEMPHASIZED_ITEM)
                        })
                        .child(group(
                            Some("Notify me about"),
                            [
                                event(
                                    "settings-notify-failed",
                                    "Failed checks",
                                    "A check starts failing.",
                                    notifications.checks_failed,
                                    |preferences, value| {
                                        preferences.notifications.checks_failed = value
                                    },
                                ),
                                event(
                                    "settings-notify-passed",
                                    "Passed checks",
                                    "Pending checks finish successfully.",
                                    notifications.checks_passed,
                                    |preferences, value| {
                                        preferences.notifications.checks_passed = value
                                    },
                                ),
                                event(
                                    "settings-notify-approved",
                                    "Approvals",
                                    "A pull request becomes approved.",
                                    notifications.approvals,
                                    |preferences, value| preferences.notifications.approvals = value,
                                ),
                                event(
                                    "settings-notify-changes",
                                    "Changes requested",
                                    "A review requests changes.",
                                    notifications.changes_requested,
                                    |preferences, value| {
                                        preferences.notifications.changes_requested = value
                                    },
                                ),
                                event(
                                    "settings-notify-review",
                                    "Other review activity",
                                    "Other review decisions and activity on existing pull requests.",
                                    notifications.review_activity,
                                    |preferences, value| {
                                        preferences.notifications.review_activity = value
                                    },
                                ),
                                event(
                                    "settings-notify-updates",
                                    "Pull request updates",
                                    "New PRs, commits, merges, closures, and merge readiness changes.",
                                    notifications.pull_request_updates,
                                    |preferences, value| {
                                        preferences.notifications.pull_request_updates = value
                                    },
                                ),
                            ],
                        )),
                )
                .into_any_element()
        }
        SettingsSection::LocalDevelopment => {
            let editor = preferred_editor_app(preferences.editor);
            let terminal = preferred_terminal_app(preferences.terminal);
            let editor_missing = !state.is_loading_external_app_availability()
                && !state.external_app_is_available(editor);
            let terminal_missing = !state.is_loading_external_app_availability()
                && !state.external_app_is_available(terminal);
            let reset_view = view.clone();
            let choose_view = view.clone();
            let mono_font_family = cx.theme().mono_font_family.clone();
            let custom_worktree_directory = preferences
                .worktree_directory
                .as_ref()
                .map(|path| path.display().to_string());
            let worktree_location = custom_worktree_directory
                .clone()
                .unwrap_or_else(|| ".harbor-worktrees next to each repository".to_string());
            content
                .child(group(
                    Some("Apps"),
                    [
                        row(
                            "Editor",
                            app_description("Opens the selected PR file.", editor, editor_missing),
                            choice(
                                "settings-editor",
                                preferences.editor,
                                [
                                    PreferredEditor::VsCode,
                                    PreferredEditor::Cursor,
                                    PreferredEditor::Zed,
                                    PreferredEditor::Xcode,
                                ]
                                .map(|editor| {
                                    (editor, preferred_editor_app(editor).label().to_string())
                                })
                                .to_vec(),
                                disabled,
                                view.clone(),
                                |preferences, value| preferences.editor = value,
                            ),
                        ),
                        row(
                            "Terminal",
                            app_description(
                                "Opens in the PR worktree.",
                                terminal,
                                terminal_missing,
                            ),
                            choice(
                                "settings-terminal",
                                preferences.terminal,
                                [
                                    PreferredTerminal::Terminal,
                                    PreferredTerminal::Ghostty,
                                    PreferredTerminal::Warp,
                                ]
                                .map(|terminal| {
                                    (
                                        terminal,
                                        preferred_terminal_app(terminal).label().to_string(),
                                    )
                                })
                                .to_vec(),
                                disabled,
                                view,
                                |preferences, value| preferences.terminal = value,
                            ),
                        ),
                    ],
                ))
                .child(group(
                    Some("Worktrees"),
                    [row(
                        "Worktree folder",
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .font_family(mono_font_family)
                                    .text_color(color::text_secondary())
                                    .child(worktree_location),
                            )
                            .child("Applies to new checkouts. Existing worktrees stay put."),
                        div()
                            .flex()
                            .gap_2()
                            .when(custom_worktree_directory.is_some(), |element| {
                                element.child(
                                    Button::new("settings-worktree-reset")
                                        .small()
                                        .ghost()
                                        .label("Reset")
                                        .disabled(disabled)
                                        .on_click(move |_, _, cx| {
                                            reset_view.update(cx, |view, cx| {
                                                view.update_preferences(
                                                    |preferences| {
                                                        preferences.worktree_directory = None
                                                    },
                                                    cx,
                                                )
                                            });
                                        }),
                                )
                            })
                            .child(
                                Button::new("settings-worktree-choose")
                                    .small()
                                    .label("Choose…")
                                    .disabled(disabled)
                                    .on_click(move |_, _, cx| {
                                        choose_view.update(cx, |view, cx| {
                                            view.choose_worktree_directory(cx)
                                        });
                                    }),
                            ),
                    )],
                ))
                .into_any_element()
        }
        SettingsSection::GitHub => content.into_any_element(),
    }
}

fn app_description(description: &'static str, app: ExternalApp, missing: bool) -> impl IntoElement {
    div().child(description).when(missing, |element| {
        element.child(
            div()
                .text_color(color::warning())
                .child(format!("{} is not installed.", app.label())),
        )
    })
}

/// Settings rows grouped in a rounded card, optionally under a small heading.
pub(in crate::workspace::render) fn group<const N: usize>(
    title: Option<&'static str>,
    rows: [AnyElement; N],
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .when_some(title, |element, title| {
            element.child(
                div()
                    .px_1()
                    .text_xs()
                    .font_medium()
                    .text_color(color::text_muted())
                    .child(title),
            )
        })
        .child(
            div()
                .rounded_lg()
                .border_1()
                .border_color(color::border_subtle())
                .bg(color::elevated_background())
                .overflow_hidden()
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .when(index > 0, |element| {
                            element.border_t_1().border_color(color::border_subtle())
                        })
                        .child(row)
                })),
        )
}

pub(in crate::workspace::render) fn row(
    title: &'static str,
    description: impl IntoElement,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .px_3()
        .py_2p5()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .min_w_0()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(color::text_primary())
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(color::text_muted())
                        .child(description),
                ),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

fn toggle(
    id: &'static str,
    label: &'static str,
    checked: bool,
    disabled: bool,
    view: Entity<AppView>,
    update: impl Fn(&mut AppPreferences, bool) + 'static,
) -> impl IntoElement {
    Switch::new(id)
        .small()
        .accessibility_label(label)
        .checked(checked)
        .disabled(disabled)
        .on_click(move |checked, _, cx| {
            view.update(cx, |view, cx| {
                view.update_preferences(|preferences| update(preferences, *checked), cx)
            });
        })
}

fn choice<T: Copy + PartialEq + 'static>(
    id: &'static str,
    current: T,
    choices: Vec<(T, String)>,
    disabled: bool,
    view: Entity<AppView>,
    update: impl Fn(&mut AppPreferences, T) + Copy + 'static,
) -> impl IntoElement {
    let label = choices
        .iter()
        .find(|(value, _)| *value == current)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| "Custom".to_string());
    Button::new(id)
        .small()
        .label(label)
        .dropdown_caret(true)
        .disabled(disabled)
        .dropdown_menu(move |mut menu, _, _| {
            for (value, label) in &choices {
                let value = *value;
                let view = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(value == current)
                        .on_click(move |_, _, cx| {
                            view.update(cx, |view, cx| {
                                view.update_preferences(
                                    |preferences| update(preferences, value),
                                    cx,
                                )
                            });
                        }),
                );
            }
            menu
        })
}
