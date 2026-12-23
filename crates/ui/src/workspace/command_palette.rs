use crate::gpui_component::{
    WindowExt,
    command::{Command, CommandGroup, CommandItem},
};
use crate::workspace::Overlay;
use gpui::{
    Action, Context, Focusable, IntoElement, ParentElement, SharedString, Styled, Window, px,
};

use crate::actions::*;
use crate::visual::color;
use crate::widgets::palette_overlay::{
    palette_panel, render_palette_hints, render_palette_overlay,
};
use crate::workspace::{AppView, MainView};

struct PaletteGroup {
    label: &'static str,
    commands: Vec<(SharedString, Box<dyn Action>)>,
}

fn palette_groups(pull_request_open: bool, main_view: MainView) -> Vec<PaletteGroup> {
    let refresh_label = if pull_request_open {
        "Refresh Pull Request"
    } else {
        "Refresh Inbox"
    };
    let navigation = PanelTab::ALL
        .into_iter()
        .map(|tab| {
            (
                format!("Go to {}", tab.label()).into(),
                select_panel_tab_action(tab),
            )
        })
        .chain(command_list([
            ("Go Back", Box::new(NavigateBack)),
            ("Go Forward", Box::new(NavigateForward)),
            ("Search Pull Requests…", Box::new(OpenPullRequestSearch)),
            ("Switch Repository…", Box::new(ToggleRepositorySwitcher)),
            (
                "Pull Requests in Progress…",
                Box::new(SwitchToNextInProgress),
            ),
            (
                "Toggle Pull Request Inbox",
                Box::new(TogglePullRequestInbox),
            ),
            ("Toggle Sidebar", Box::new(ToggleSidebar)),
            ("Next File", Box::new(SelectNextFile)),
            ("Previous File", Box::new(SelectPreviousFile)),
            ("Next Hunk", Box::new(SelectNextHunk)),
            ("Previous Hunk", Box::new(SelectPreviousHunk)),
        ]))
        .collect();

    let pull_request = command_list([
        (refresh_label, Box::new(RefreshView)),
        (
            "Open Pull Request in Browser",
            Box::new(OpenPullRequestInBrowser),
        ),
        ("Check Out Pull Request", Box::new(CheckoutPullRequest)),
        ("Approve", Box::new(ApprovePullRequest)),
        ("Approve with Comment…", Box::new(OpenApproveCommentDialog)),
        (
            "Request Changes…",
            Box::new(OpenRequestChangesCommentDialog),
        ),
        ("Squash and Merge", Box::new(MergePullRequest)),
        (
            "Merge with Merge Commit",
            Box::new(MergePullRequestWithMergeCommit),
        ),
        ("Rebase and Merge", Box::new(RebasePullRequest)),
        (
            "Toggle Merge Requirements Bypass",
            Box::new(ToggleMergeRequirementsBypass),
        ),
        ("Copy Active File Path", Box::new(CopyActiveFilePath)),
        (
            "Open Active File on GitHub",
            Box::new(OpenActiveFileOnGitHub),
        ),
    ])
    .collect();

    let local_checkout =
        command_list([("Choose Local Checkout…", Box::new(ChooseLocalCheckout))]).collect();

    let application = command_list([
        ("Open Settings", Box::new(OpenSettings)),
        ("Sign In to GitHub", Box::new(SignInToGitHub)),
        ("Use GitHub CLI Session", Box::new(UseGitHubCli)),
        ("Sign Out of GitHub", Box::new(SignOutOfGitHub)),
    ])
    .collect();

    vec![
        PaletteGroup {
            label: "Navigation",
            commands: navigation,
        },
        // The selected pull request is out of sight in the other views, so no command may act
        // on it there.
        match main_view {
            MainView::ForYou if !pull_request_open => PaletteGroup {
                label: "For You",
                commands: command_list([("Refresh For You", Box::new(RefreshView))]).collect(),
            },
            MainView::Actions if !pull_request_open => PaletteGroup {
                label: "Actions",
                commands: command_list([("Refresh Actions", Box::new(RefreshView))]).collect(),
            },
            _ => PaletteGroup {
                label: "Pull Request",
                commands: pull_request,
            },
        },
        PaletteGroup {
            label: "Local Checkout",
            commands: local_checkout,
        },
        PaletteGroup {
            label: "Application",
            commands: application,
        },
    ]
}

fn command_list<const N: usize>(
    commands: [(&'static str, Box<dyn Action>); N],
) -> impl Iterator<Item = (SharedString, Box<dyn Action>)> {
    commands
        .into_iter()
        .map(|(label, action)| (SharedString::from(label), action))
}

impl AppView {
    pub(super) fn open_command_palette(
        &mut self,
        _: &OpenCommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }

        self.clear_pull_request_search();
        self.open_overlay(Overlay::CommandPalette, cx);
        self.command_palette.update(cx, |palette, cx| {
            palette.set_query("", window, cx);
            palette.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlay(Overlay::CommandPalette);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// Runs after the confirmed command, which may already have closed the menu and moved focus
    /// elsewhere, such as into pull request search, so focus returns only if the menu still holds it.
    fn finish_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let palette_focused = self
            .command_palette
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx);
        self.close_overlay(Overlay::CommandPalette);
        if palette_focused {
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
    }

    pub(super) fn render_command_palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let command =
            palette_groups(self.is_pull_request_open(), self.main_view)
                .into_iter()
                .fold(
                    Command::new(&self.command_palette)
                        .bordered(false)
                        .bg(color::elevated_background())
                        .placeholder("Type a command…")
                        .max_h(px(400.))
                        .highlight_matches(true)
                        .on_confirm({
                            let view = view.clone();
                            move |_, window, cx| {
                                view.update(cx, |view, cx| view.finish_command_palette(window, cx));
                            }
                        }),
                    |command, group| {
                        command.group(CommandGroup::new().label(group.label).items(
                            group.commands.into_iter().map(|(label, action)| {
                                CommandItem::new().label(label).action(action)
                            }),
                        ))
                    },
                );

        render_palette_overlay(
            move |window, cx| {
                view.update(cx, |view, cx| view.close_command_palette(window, cx));
            },
            palette_panel("command-palette")
                .child(command)
                .child(render_palette_hints(&[
                    ("↑↓", "Move"),
                    ("↵", "Run"),
                    ("Esc", "Close"),
                ])),
        )
    }
}
