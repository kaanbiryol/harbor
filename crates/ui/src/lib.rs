extern crate gpui_kit as gpui;

use gpui_kit::component as gpui_component;

mod actions;
mod async_updates;
mod comment_images;
mod date_time;
mod diff;
mod icons;
mod labels;
mod list_sync;
mod load_status;
mod markdown;
mod people;
mod pull_request_detail;
#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod test_support;
mod visual;
mod widgets;
mod workspace;

pub use actions::{bind_keys, set_app_menus};
pub use people::set_profile_photo_source;
pub use visual::install_theme;
pub use workspace::{AppView, DockBadge, GitHubAuthSource};

mod workflow_logs;
