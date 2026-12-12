extern crate gpui_kit as gpui;

mod app_icon;
mod assets;
mod fonts;

use assets::Assets;
use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_component::{Root, Theme, ThemeMode, TitleBar};
use gpui_kit::component as gpui_component;
use gpui_reqwest_client as reqwest_client;
use harbor_github::GitHubSession;
use harbor_storage::{SqliteStore, StorageConfig};
use harbor_ui::{AppView, bind_keys, set_app_menus};
use std::sync::Arc;
use tracing_subscriber::{filter::Targets, layer::SubscriberExt, util::SubscriberInitExt};

#[allow(clippy::expect_used, reason = "the app cannot start without these")]
fn main() {
    install_rustls_provider();
    init_logging();

    gpui_kit::application().with_assets(Assets).run(move |cx| {
        app_icon::install();
        app_icon::install_dock_badge(cx);
        let http_client = reqwest_client::ReqwestClient::user_agent("harbor")
            .expect("failed to initialize GPUI HTTP client");
        cx.set_http_client(Arc::new(http_client));
        gpui_component::init(cx);
        fonts::install(cx).expect("failed to install bundled fonts");
        Theme::change(ThemeMode::Dark, None, cx);
        let theme = Theme::global_mut(cx);
        theme.font_family = "IBM Plex Sans".into();
        theme.mono_font_family = "Lilex".into();
        // One step above the 16px default; `ui::visual::layout::scaled` sizes follow it.
        theme.font_size = px(17.);
        theme.radius = px(6.);
        theme.radius_lg = px(8.);
        // The default dark overlay is too faint to separate dialogs from the app behind them.
        theme.overlay = gpui::hsla(0., 0., 0., 0.55);
        // A 1px accent border on focus instead of the default double ring, which reads as heavy.
        theme.focus_ring = false;
        theme.ring = gpui::rgb(0x8f95f9).into();
        // Match the stock window and divider colors to the app palette in `ui::visual`.
        theme.background = gpui::rgb(0x0e0f11).into();
        theme.border = gpui::rgb(0x1f2125).into();
        // The stock selected-row color is a saturated blue; keep selection the neutral gray
        // `ui::visual::color::row_selected` uses everywhere else.
        theme.list_active = gpui::rgb(0x1c1d21).into();
        bind_keys(cx);
        set_app_menus(cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);

        let storage_task =
            cx.background_spawn(
                async move { SqliteStore::connect(StorageConfig::from_env()?).await },
            );
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitleBar::title_bar_options()),
                ..Default::default()
            },
            |window, cx| {
                let github_api = Arc::new(GitHubSession::default());
                let view = cx.new(|cx| AppView::new(github_api, window, cx));
                let storage_view = view.downgrade();
                cx.spawn(async move |cx| {
                    let storage = storage_task.await;
                    if let Err(error) = storage_view.update(cx, |view, cx| {
                        view.finish_storage_initialization(storage, cx);
                    }) {
                        tracing::warn!(%error, "failed to finish storage initialization");
                    }
                })
                .detach();
                cx.new(|cx| Root::new(view, window, cx))
            },
        )
        .expect("failed to open application window");
    });
}

fn install_rustls_provider() {
    // Octocrab and GPUI's HTTP client can enable different Rustls providers
    // through feature unification, so choose the provider before either client
    // performs TLS setup. An error only means a provider is already installed.
    drop(rustls::crypto::aws_lc_rs::default_provider().install_default());
}

/// `HARBOR_LOG` replaces the default levels, e.g. `HARBOR_LOG=warn,harbor_github=debug` to trace
/// each GitHub request.
fn init_logging() {
    let filter = match std::env::var("HARBOR_LOG") {
        Ok(directives) => directives.parse::<Targets>().unwrap_or_else(|error| {
            eprintln!("ignoring HARBOR_LOG: {error}");
            default_log_targets()
        }),
        Err(_) => default_log_targets(),
    };

    if let Err(error) = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_target(true))
        .with(filter)
        .try_init()
    {
        eprintln!("failed to initialize logging: {error}");
    }
}

fn default_log_targets() -> Targets {
    Targets::new()
        .with_default(tracing::Level::WARN)
        .with_target("harbor_github", tracing::Level::INFO)
        .with_target("harbor_ui", tracing::Level::INFO)
}
