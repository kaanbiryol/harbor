use crate::gpui_component::{
    Disableable, Sizable,
    button::{Button, DropdownButton},
};
use gpui::{Anchor, Context, IntoElement, div, prelude::*, px};
use harbor_git::ExternalApp;

use crate::actions::*;
use crate::icons::Octicon;
use crate::workspace::AppView;
use crate::workspace::settings::{preferred_editor_app, preferred_terminal_app};

pub(crate) fn open_with_action(app: ExternalApp) -> Box<dyn gpui::Action> {
    match app {
        ExternalApp::VsCode => Box::new(OpenWithVsCode),
        ExternalApp::Cursor => Box::new(OpenWithCursor),
        ExternalApp::Zed => Box::new(OpenWithZed),
        ExternalApp::Finder => Box::new(OpenWithFinder),
        ExternalApp::Terminal => Box::new(OpenWithTerminal),
        ExternalApp::Ghostty => Box::new(OpenWithGhostty),
        ExternalApp::Warp => Box::new(OpenWithWarp),
        ExternalApp::Xcode => Box::new(OpenWithXcode),
    }
}

pub(super) fn open_with_icon(app: ExternalApp) -> Octicon {
    match app {
        ExternalApp::Finder => Octicon::FileDirectoryOpen,
        ExternalApp::Terminal | ExternalApp::Ghostty | ExternalApp::Warp => Octicon::Terminal,
        ExternalApp::VsCode => Octicon::VsCode,
        ExternalApp::Cursor | ExternalApp::Zed | ExternalApp::Xcode => Octicon::CodeSquare,
    }
}

pub(crate) fn open_with_app_disabled(
    has_local_path: bool,
    local_action_running: bool,
    app_available: bool,
) -> bool {
    !has_local_path || local_action_running || !app_available
}

impl AppView {
    pub(super) fn render_open_with_dropdown(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_repository = self.current_repository().is_some();
        let local_path = self.current_repository_local_path().cloned();
        let has_local_path = local_path.is_some();
        let local_action_running = self.tasks.local_task_running();
        let app_availability = ExternalApp::ALL.map(|app| self.external_app_is_available(app));
        let editor = preferred_editor_app(self.preferences.value.editor);
        let terminal = preferred_terminal_app(self.preferences.value.terminal);

        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                DropdownButton::new("open-with")
                    .button(
                        Button::new("open-with-primary")
                            .icon(open_with_icon(editor))
                            .label(format!("Open in {}", editor.label()))
                            .small()
                            .compact()
                            .disabled(open_with_app_disabled(
                                has_local_path,
                                local_action_running,
                                self.external_app_is_available(editor),
                            ))
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.open_with_app(editor, cx)),
                            ),
                    )
                    .small()
                    .outline()
                    .disabled(!has_repository || local_action_running)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let mut menu = menu.max_w(px(320.)).menu_with_disabled(
                            "Choose Local Checkout...",
                            Box::new(ChooseLocalCheckout),
                            !has_repository || local_action_running,
                        );

                        if let Some(local_path) = local_path.clone() {
                            menu = menu.label(format!("Local: {}", local_path.display()));
                        } else {
                            menu = menu.label("No local checkout selected");
                        }

                        menu = menu.separator();

                        for (app_index, app) in ExternalApp::ALL.into_iter().enumerate() {
                            let disabled = open_with_app_disabled(
                                has_local_path,
                                local_action_running,
                                app_availability[app_index],
                            );
                            menu = menu.menu_with_icon_and_disabled(
                                app.label(),
                                open_with_icon(app),
                                open_with_action(app),
                                disabled,
                            );
                        }

                        menu
                    }),
            )
            .child(
                Button::new("open-preferred-terminal")
                    .accessibility_label(format!("Open PR worktree in {}", terminal.label()))
                    .small()
                    .compact()
                    .icon(Octicon::Terminal)
                    .tooltip(format!("Open PR worktree in {}", terminal.label()))
                    .disabled(open_with_app_disabled(
                        has_local_path,
                        local_action_running,
                        self.external_app_is_available(terminal),
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| view.open_with_app(terminal, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disables_open_with_apps_without_local_path() {
        assert!(open_with_app_disabled(false, false, true));
        assert!(open_with_app_disabled(true, true, true));
        assert!(open_with_app_disabled(true, false, false));
        assert!(!open_with_app_disabled(true, false, true));
    }
}
