use gpui::{
    Action, App, KeyBinding, Menu, MenuItem, NoAction, OsAction, SharedString, SystemMenuType,
    actions,
};

use crate::gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
pub(crate) use harbor_domain::PanelTab;

pub(crate) const KEY_CONTEXT: &str = "HarborWorkspace";
/// Set while the main screen shows the repository's Actions, where the selected pull request is
/// out of sight and its shortcuts must not act on it.
pub(crate) const REPOSITORY_ACTIONS_CONTEXT: &str = "RepositoryActions";
/// Set while the main screen shows the viewer's pull requests across repositories. Moving and
/// opening work on that list; the selected pull request is out of sight there too.
pub(crate) const FOR_YOU_CONTEXT: &str = "ForYou";
const PULL_REQUEST_CONTEXT: &str =
    "HarborWorkspace && !RepositoryActions && !ForYou && !InProgressSwitcher";
const LIST_CONTEXT: &str = "HarborWorkspace && !RepositoryActions && !InProgressSwitcher && !Input";
const KEY_BINDING_CONTEXT: &str =
    "HarborWorkspace && !RepositoryActions && !ForYou && !InProgressSwitcher && !Input";
pub(crate) const DIFF_PANEL_CONTEXT: &str = "DiffPanel";
const DIFF_PANEL_KEY_BINDING_CONTEXT: &str =
    "HarborWorkspace && DiffPanel && !InProgressSwitcher && !Input";
const POPOVER_INPUT_CONTEXT: &str = "HarborWorkspace > Popover > Input";
const COMMAND_PALETTE_CONTEXT: &str = "HarborWorkspace > Command";
/// The switcher over the workspace, whose keys must not reach the pull request behind it.
pub(crate) const IN_PROGRESS_SWITCHER_CONTEXT: &str = "InProgressSwitcher";
const IN_PROGRESS_SEARCH_CONTEXT: &str = "InProgressSwitcher > Input";
pub(crate) const DIALOG_BUTTONS_CONTEXT: &str = "DialogButtons";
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
        /// Selects the actions panel tab, or the repository's Actions when no pull request is open.
        SelectActionsPanel,
        /// Selects the logs panel tab.
        SelectLogsPanel,
        /// Toggles the pull request inbox panel.
        TogglePullRequestInbox,
        /// Shrinks the repository sidebar to a rail, or expands it again.
        ToggleSidebar,
        /// Toggles the repository switcher.
        ToggleRepositorySwitcher,
        /// Opens pull request search.
        OpenPullRequestSearch,
        /// Opens the command palette.
        OpenCommandPalette,
        /// Goes back to the previous place.
        NavigateBack,
        /// Goes forward to the place that was gone back from.
        NavigateForward,
        /// Switches to the next pull request in progress.
        SwitchToNextInProgress,
        /// Switches to the previous pull request in progress.
        SwitchToPreviousInProgress,
        /// Opens the pull request highlighted in the switcher.
        OpenHighlightedInProgress,
        /// Pins or unpins the pull request highlighted in the switcher.
        TogglePinInProgress,
        /// Removes the pull request highlighted in the switcher from the list.
        RemoveInProgress,
        /// Closes the active panel or popover.
        ClosePanel,
        /// Refreshes the inbox or the open pull request.
        RefreshView,
        /// Checks out the selected pull request into a local worktree.
        CheckoutPullRequest,
        /// Opens the selected pull request in the browser.
        OpenPullRequestInBrowser,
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

/// Opens the pull request at a position in the switcher.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = harbor, no_json)]
pub(crate) struct OpenInProgressRow {
    pub(crate) index: usize,
}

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
        // The palette's own escape binding only clears a typed query.
        KeyBinding::new("escape", ClosePanel, Some(COMMAND_PALETTE_CONTEXT)),
        KeyBinding::new("cmd-r", RefreshView, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-\\", ToggleSidebar, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-[", ToggleSidebar, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-p", OpenPullRequestSearch, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-shift-p", OpenCommandPalette, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-1", SelectOverviewPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-2", SelectDiffPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-3", SelectCommitsPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-4", SelectChecksPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-5", SelectActionsPanel, Some(KEY_CONTEXT)),
        KeyBinding::new("cmd-6", SelectLogsPanel, Some(KEY_CONTEXT)),
        KeyBinding::new(
            "cmd-o",
            OpenPullRequestInBrowser,
            Some(PULL_REQUEST_CONTEXT),
        ),
        KeyBinding::new("cmd-,", OpenSettings, Some(KEY_CONTEXT)),
        KeyBinding::new("down", SelectNextPullRequest, Some(LIST_CONTEXT)),
        KeyBinding::new("cmd-k", OpenCommandPalette, Some(KEY_CONTEXT)),
        KeyBinding::new("j", SelectNextPullRequest, Some(LIST_CONTEXT)),
        KeyBinding::new("k", SelectPreviousPullRequest, Some(LIST_CONTEXT)),
        KeyBinding::new("enter", OpenSelectedPullRequest, Some(LIST_CONTEXT)),
        KeyBinding::new("c", CheckoutPullRequest, Some(KEY_BINDING_CONTEXT)),
        // Approve and merge go through a dialog so a stray keypress cannot act on its own.
        KeyBinding::new("a", OpenApproveCommentDialog, Some(LIST_CONTEXT)),
        KeyBinding::new("m", ConfirmMergePullRequest, Some(LIST_CONTEXT)),
        KeyBinding::new("up", SelectPreviousPullRequest, Some(LIST_CONTEXT)),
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
        // Bound after the pull request arrows so they win in the diff tab, where j and k still
        // switch pull requests.
        KeyBinding::new("down", SelectNextFile, Some(DIFF_PANEL_KEY_BINDING_CONTEXT)),
        KeyBinding::new(
            "up",
            SelectPreviousFile,
            Some(DIFF_PANEL_KEY_BINDING_CONTEXT),
        ),
        KeyBinding::new("shift-j", SelectStackDown, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("shift-k", SelectStackUp, Some(KEY_BINDING_CONTEXT)),
        KeyBinding::new("ctrl-cmd-left", NavigateBack, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-cmd-right", NavigateForward, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-tab", SwitchToNextInProgress, Some(KEY_CONTEXT)),
        KeyBinding::new(
            "ctrl-shift-tab",
            SwitchToPreviousInProgress,
            Some(KEY_CONTEXT),
        ),
        // Enter confirms a dialog wherever the focus is, so it would also confirm on Cancel.
        KeyBinding::new("enter", NoAction, Some(DIALOG_BUTTONS_CONTEXT)),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOtherApps, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
    ]);
    let next = SwitchToNextInProgress;
    let previous = SwitchToPreviousInProgress;
    cx.bind_keys(
        [
            switcher_keys("tab", next.clone()),
            switcher_keys("down", next.clone()),
            switcher_keys("ctrl-tab", next.clone()),
            switcher_keys("ctrl-down", next.clone()),
            switcher_keys("ctrl-j", next),
            switcher_keys("shift-tab", previous.clone()),
            switcher_keys("up", previous.clone()),
            switcher_keys("ctrl-shift-tab", previous.clone()),
            switcher_keys("ctrl-up", previous.clone()),
            switcher_keys("ctrl-k", previous),
            switcher_keys("enter", OpenHighlightedInProgress),
            switcher_keys("ctrl-enter", OpenHighlightedInProgress),
            switcher_keys("ctrl-p", TogglePinInProgress),
            switcher_keys("ctrl-x", RemoveInProgress),
            switcher_keys("escape", ClosePanel),
            switcher_keys("ctrl-escape", ClosePanel),
        ]
        .into_iter()
        .flatten()
        .chain(
            [
                "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8",
                "ctrl-9",
            ]
            .into_iter()
            .enumerate()
            .flat_map(|(index, key)| switcher_keys(key, OpenInProgressRow { index })),
        ),
    );
}

/// Binds a key of the switcher in its search field too, whose own keys would win otherwise.
fn switcher_keys(key: &'static str, action: impl Action + Clone) -> [KeyBinding; 2] {
    [IN_PROGRESS_SWITCHER_CONTEXT, IN_PROGRESS_SEARCH_CONTEXT]
        .map(|context| KeyBinding::new(key, action.clone(), Some(context)))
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
            MenuItem::action("Back", NavigateBack),
            MenuItem::action("Forward", NavigateForward),
            MenuItem::separator(),
            MenuItem::action("Command Palette…", OpenCommandPalette),
            MenuItem::action("Search Pull Requests…", OpenPullRequestSearch),
            MenuItem::action("Pull Requests in Progress…", SwitchToNextInProgress),
            MenuItem::action("Toggle Pull Request Inbox", TogglePullRequestInbox),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::separator(),
            MenuItem::action("Refresh", RefreshView),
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

pub(crate) fn select_panel_tab_action(tab: PanelTab) -> Box<dyn Action> {
    match tab {
        PanelTab::Overview => Box::new(SelectOverviewPanel),
        PanelTab::Diff => Box::new(SelectDiffPanel),
        PanelTab::Commits => Box::new(SelectCommitsPanel),
        PanelTab::Checks => Box::new(SelectChecksPanel),
        PanelTab::Actions => Box::new(SelectActionsPanel),
        PanelTab::Logs => Box::new(SelectLogsPanel),
    }
}
