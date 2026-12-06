use std::sync::Arc;

use crate::gpui_component::{
    Disableable, Icon, Sizable,
    button::{Button, DropdownButton},
};
use gpui::{Anchor, AnyElement, Context, Image, IntoElement, div, img, prelude::*, px};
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

const APP_ICON_COLOR_MIX: f32 = 0.4;

// GPUI images are either full color or grayscale, so a faint color copy over a grayscale
// copy mutes app icons toward the monochrome UI while keeping each app's hue. The images
// also do not follow the muted text color of disabled controls on their own.
fn app_icon_image(icon: Arc<Image>, disabled: bool) -> impl IntoElement {
    div()
        .relative()
        .size_4()
        .flex_shrink_0()
        .when(disabled, |this| this.opacity(0.5))
        .child(img(icon.clone()).grayscale(true).size_full())
        .child(
            img(icon)
                .absolute()
                .inset_0()
                .size_full()
                .opacity(APP_ICON_COLOR_MIX),
        )
}

fn open_with_menu_item(
    label: &'static str,
    app: ExternalApp,
    icon: Option<Arc<Image>>,
    disabled: bool,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .map(|this| match icon {
            Some(icon) => this.child(app_icon_image(icon, disabled)),
            None => this.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .size_4()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(open_with_icon(app)).xsmall()),
            ),
        })
        .child(label)
        .into_any_element()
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
        let app_icons = ExternalApp::ALL.map(|app| self.external_app_icon(app));
        let editor = preferred_editor_app(self.preferences.value.editor);
        let editor_label = format!("Open in {}", editor.label());
        let editor_tooltip = if has_local_path {
            editor_label.clone()
        } else {
            format!("Choose a local checkout to open in {}", editor.label())
        };
        let editor_icon = self.external_app_icon(editor);
        let terminal = preferred_terminal_app(self.preferences.value.terminal);
        let terminal_icon = self.external_app_icon(terminal);
        let editor_disabled = open_with_app_disabled(
            has_local_path,
            local_action_running,
            self.external_app_is_available(editor),
        );
        let terminal_disabled = open_with_app_disabled(
            has_local_path,
            local_action_running,
            self.external_app_is_available(terminal),
        );

        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                DropdownButton::new("open-with")
                    .button(
                        Button::new("open-with-primary")
                            .accessibility_label(editor_label)
                            .tooltip(editor_tooltip)
                            .map(|button| match editor_icon {
                                Some(icon) => {
                                    button.child(app_icon_image(icon, editor_disabled)).px_1()
                                }
                                None => button.icon(open_with_icon(editor)),
                            })
                            .small()
                            .compact()
                            .disabled(editor_disabled)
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
                            let icon = app_icons[app_index].clone();
                            menu = menu.menu_element_with_disabled(
                                open_with_action(app),
                                disabled,
                                move |_, _| {
                                    open_with_menu_item(app.label(), app, icon.clone(), disabled)
                                },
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
                    .outline()
                    .map(|button| match terminal_icon {
                        // Image icons are children, which the button pads like a label.
                        Some(icon) => button.child(app_icon_image(icon, terminal_disabled)).px_1(),
                        None => button.icon(Octicon::Terminal),
                    })
                    .tooltip(format!("Open PR worktree in {}", terminal.label()))
                    .disabled(terminal_disabled)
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
