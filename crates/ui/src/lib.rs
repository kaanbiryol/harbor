extern crate gpui_kit as gpui;

use gpui_kit::component as gpui_component;

mod actions;
mod date_time;
mod diff;
mod dropdown;
mod file_icons;
mod icons;
mod panels;
#[cfg(test)]
mod test_fixtures;
mod visual;
mod workspace;

pub use actions::{bind_keys, set_app_menus};
pub use workspace::{AppView, DockBadge, GitHubAuthSource};

mod workflow_logs;
