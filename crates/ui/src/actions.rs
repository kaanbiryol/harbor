use gpui::{
    Action, App, KeyBinding, Menu, MenuItem, OsAction, SharedString, SystemMenuType, actions,
};

use crate::gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use harbor_domain::MergeMethod;

pub(crate) const KEY_CONTEXT: &str = "HarborWorkspace";
const KEY_BINDING_CONTEXT: &str = "HarborWorkspace && !Input";
const POPOVER_INPUT_CONTEXT: &str = "HarborWorkspace > Popover > Input";
pub(crate) const INBOX_SECTION_REORDER_CONTEXT: &str = "InboxSectionReorder";

actions!(
    harbor,
    [
        /// Selects the next pull request in the current list.
        SelectNextPullRequest,
        /// Opens the selected pull request in the full window.
        OpenSelectedPullRequest,
        /// Asks for confirmation, then squashes and merges the selected pull request.
        ConfirmMergePullRequest,
        /// Selects the previous pull request in the current list.
        SelectPreviousPullRequest,
        /// Moves the focused inbox section up.
        MoveInboxSectionUp,
        /// Moves the focused inbox section down.
        MoveInboxSectionDown,
        /// Selects the pull request below the current one in its stack.
        SelectStackDown,
        /// Selects the pull request above the current one in its stack.
        SelectStackUp,
        /// Advances to the next workspace panel tab.
        CyclePanelTab,
        /// Selects the overview panel tab.
        SelectOverviewPanel,
        /// Selects the diff panel tab.
        SelectDiffPanel,
        /// Selects the commits panel tab.
        SelectCommitsPanel,
        /// Selects the checks panel tab.
        SelectChecksPanel,
        /// Selects the actions panel tab.
        SelectActionsPanel,
        /// Selects the logs panel tab.
        SelectLogsPanel,
        /// Toggles the pull request inbox panel.
        TogglePullRequestInbox,
        /// Toggles the repository switcher.
        ToggleRepositorySwitcher,
        /// Opens pull request search.
        OpenPullRequestSearch,
        /// Opens the command palette.
        OpenCommandPalette,
        /// Closes the active panel or popover.
        ClosePanel,
        /// Refreshes the selected pull request and related data.
        RefreshSelectedPullRequest,
        /// Checks out the selected pull request into a local worktree.
        CheckoutPullRequest,
        /// Opens the selected pull request in the browser.
        OpenPullRequestInBrowser,
        /// Approves the selected pull request.
        ApprovePullRequest,
        /// Requests changes on the selected pull request.
        RequestChanges,
        /// Opens the approval comment dialog.
        OpenApproveCommentDialog,
        /// Opens the request-changes comment dialog.
        OpenRequestChangesCommentDialog,
        /// Merges the selected pull request.
        MergePullRequest,
        /// Merges the selected pull request with a merge commit.
        MergePullRequestWithMergeCommit,
        /// Rebases and merges the selected pull request.
        RebasePullRequest,
        /// Toggles whether merge requirements are bypassed for the selected pull request.
        ToggleMergeRequirementsBypass,
        /// Focuses filtering for the current list.
        FilterCurrentList,
        /// Selects the next changed file.
        SelectNextFile,
        /// Selects the previous changed file.
        SelectPreviousFile,
        /// Selects the next diff section.
        SelectNextHunk,
        /// Selects the previous diff section.
        SelectPreviousHunk,
        /// Copies the active changed file path.
        CopyActiveFilePath,
        /// Opens the active changed file on GitHub.
        OpenActiveFileOnGitHub,
        /// Chooses a local checkout for the current repository.
        ChooseLocalCheckout,
        /// Opens the current target in VS Code.
        OpenWithVsCode,
        /// Opens the current target in Cursor.
        OpenWithCursor,
        /// Opens the current target in Zed.
        OpenWithZed,
        /// Opens or reveals the current target in Finder.
        OpenWithFinder,
        /// Opens the current target in Terminal.
        OpenWithTerminal,
        /// Opens the current target in Ghostty.
        OpenWithGhostty,
        /// Opens the current target in Warp.
        OpenWithWarp,
        /// Opens the current target in Xcode.
        OpenWithXcode,
        /// Starts GitHub sign in.
        SignInToGitHub,
        /// Uses the authenticated GitHub CLI session.
        UseGitHubCli,
        /// Signs out of GitHub.
        SignOutOfGitHub,
        /// Opens application settings.
        OpenSettings,
        /// Closes application settings.
        CloseSettings,
        /// Switches GitHub auth to OAuth device login.
        SwitchGitHubAuthToOAuth,
        /// Switches GitHub auth to the authenticated GitHub CLI session.
        SwitchGitHubAuthToGhCli
    ]
);

actions!(
    harbor_app,
    [
        /// Quits Harbor.
        Quit,
        /// Hides Harbor.
        Hide,
        /// Hides all other applications.
        HideOtherApps,
        /// Shows all hidden applications.
        ShowAllApps,
        /// Minimizes the active window.
        MinimizeWindow,
        /// Zooms the active window.
        ZoomWindow
    ]
);

/// Opens a link clicked in rendered Markdown, showing a pull request Harbor
/// has loaded in place instead of in the browser.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = harbor, no_json)]
pub(crate) struct OpenMarkdownLink {
    pub(crate) url: SharedString,
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", ClosePanel, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", ClosePanel, Some(POPOVER_INPUT_CONTEXT)),
        KeyBinding::new("cmd-r", RefreshSelectedPullRequest, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-[", TogglePullRequestInbox, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-p", OpenPullRequestSearch, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-shift-p", OpenCommandPalette, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-1", SelectOverviewPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-2", SelectDiffPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-3", SelectCommitsPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-4", SelectChecksPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-5", SelectActionsPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-6", SelectLogsPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-o", OpenPullRequestInBrowser, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-,", OpenSettings, Some(KEY_CONTEXT)),
        KeyBinding::new("down", SelectNextPullRequest, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("cmd-k", OpenCommandPalette, Some(KEY_CONTEXT)),
        KeyBinding::new("j", SelectNextPullRequest, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("k", SelectPreviousPullRequest, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("enter", OpenSelectedPullRequest, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("c", CheckoutPullRequest, Some(KEY_BINDING_CONTEXT)),
        // Approve and merge go through a dialog so a stray keypress cannot act on its own.
        KeyBinding::new("a", OpenApproveCommentDialog, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("m", ConfirmMergePullRequest, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("up", SelectPreviousPullRequest, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new(
            "up",
            MoveInboxSectionUp,
            Some(INBOX_SECTION_REORDER_CONTEXT),
        ),
        KeyBinding::new(
            "down",
            MoveInboxSectionDown,
            Some(INBOX_SECTION_REORDER_CONTEXT),
        ),
        KeyBinding::new("shift-j", SelectStackDown, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("shift-k", SelectStackUp, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOtherApps, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
    ]);
}

/// Installs the macOS menu bar and the app-level actions it dispatches.
pub fn set_app_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOtherApps, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAllApps, cx| cx.unhide_other_apps());
    cx.on_action(|_: &MinimizeWindow, cx| {
        update_active_window(cx, |window| window.minimize_window());
    });
    cx.on_action(|_: &ZoomWindow, cx| {
        update_active_window(cx, |window| window.zoom_window());
    });
    cx.set_menus([
        Menu::new("Harbor").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Harbor", Hide),
            MenuItem::action("Hide Others", HideOtherApps),
            MenuItem::action("Show All", ShowAllApps),
            MenuItem::separator(),
            MenuItem::action("Quit Harbor", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Command Palette…", OpenCommandPalette),
            MenuItem::action("Search Pull Requests…", OpenPullRequestSearch),
            MenuItem::action("Toggle Pull Request Inbox", TogglePullRequestInbox),
            MenuItem::separator(),
            MenuItem::action("Refresh", RefreshSelectedPullRequest),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", MinimizeWindow),
            MenuItem::action("Zoom", ZoomWindow),
        ]),
    ]);
}

fn update_active_window(cx: &mut App, update: impl FnOnce(&mut gpui::Window)) {
    let Some(window) = cx.active_window() else {
        return;
    };
    if let Err(error) = window.update(cx, |_, window, _| update(window)) {
        tracing::debug!(%error, "failed to update active window");
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PanelTab {
    Overview,
    Diff,
    Commits,
    Checks,
    Actions,
    Logs,
}

impl PanelTab {
    pub(crate) const ALL: [Self; 6] = [
        Self::Overview,
        Self::Diff,
        Self::Commits,
        Self::Checks,
        Self::Actions,
        Self::Logs,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Diff => "Diff",
            Self::Commits => "Commits",
            Self::Checks => "Checks",
            Self::Actions => "Actions",
            Self::Logs => "Logs",
        }
    }

    pub(crate) fn select_action(self) -> Box<dyn Action> {
        match self {
            Self::Overview => Box::new(SelectOverviewPanel),
            Self::Diff => Box::new(SelectDiffPanel),
            Self::Commits => Box::new(SelectCommitsPanel),
            Self::Checks => Box::new(SelectChecksPanel),
            Self::Actions => Box::new(SelectActionsPanel),
            Self::Logs => Box::new(SelectLogsPanel),
        }
    }

    pub(crate) fn next(self) -> Self {
        match self {
            Self::Overview => Self::Diff,
            Self::Diff => Self::Commits,
            Self::Commits => Self::Checks,
            Self::Checks => Self::Actions,
            Self::Actions => Self::Logs,
            Self::Logs => Self::Overview,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkflowAction {
    DispatchBuild,
    RerunFailedJobs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PullRequestActionKind {
    Comment,
    Review,
    Merge,
}

#[derive(Clone, Debug)]
pub(crate) enum PullRequestAction {
    Comment {
        body: String,
    },
    Approve {
        body: Option<String>,
    },
    RequestChanges {
        body: Option<String>,
    },
    Merge {
        method: MergeMethod,
        bypass_requirements: bool,
    },
    MergeWhenReady,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PullRequestMetadataField {
    Reviewer,
    Assignee,
    Label,
}

impl PullRequestMetadataField {
    pub(crate) fn input_placeholder(self) -> &'static str {
        match self {
            Self::Reviewer => "Search reviewers…",
            Self::Assignee => "Search assignees…",
            Self::Label => "Search labels…",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Reviewer => "reviewer",
            Self::Assignee => "assignee",
            Self::Label => "label",
        }
    }
}

pub(crate) const DEFAULT_REQUEST_CHANGES_BODY: &str = "Changes requested from Harbor.";
