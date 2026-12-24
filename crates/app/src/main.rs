extern crate gpui_kit as gpui;

mod app_icon;
mod assets;
#[cfg(feature = "demo")]
mod demo;
#[cfg(feature = "profiler")]
mod profiler;

use assets::Assets;
use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_component::{Root, TitleBar};
use gpui_kit::component as gpui_component;
use gpui_reqwest_client as reqwest_client;
use harbor_github::{GitHubApi, GitHubSession};
use harbor_storage::{SqliteStore, StorageConfig};
use harbor_ui::{AppView, bind_keys, install_theme, set_app_menus};
use std::{future::Future, pin::Pin, sync::Arc};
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
        install_theme(cx).expect("failed to install bundled fonts");
        bind_keys(cx);
        set_app_menus(cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);

        let (github_api, storage) = backend();
        let storage_task = cx.background_spawn(storage);
        #[cfg_attr(not(feature = "profiler"), expect(unused_variables))]
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitleBar::title_bar_options()),
                    ..Default::default()
                },
                |window, cx| {
                    // The workspace and its unsent drafts live in the window, so closing it only
                    // hides the app, and a Dock click brings both back.
                    window.on_window_should_close(cx, |_, cx| {
                        cx.hide();
                        false
                    });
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
        #[cfg(feature = "profiler")]
        profiler::start(window.into(), cx);
    });
}

type StorageFuture = Pin<Box<dyn Future<Output = harbor_storage::Result<SqliteStore>> + Send>>;

/// The GitHub backend and the store to open: made-up data under `HARBOR_DEMO=1` in builds
/// with the `demo` feature, the real ones otherwise.
fn backend() -> (Arc<dyn GitHubApi>, StorageFuture) {
    #[cfg(feature = "demo")]
    if demo::enabled() {
        harbor_ui::set_profile_photo_source(demo::avatar_path);
        return (
            Arc::new(demo::DemoGitHubApi::new()),
            Box::pin(demo::open_storage()),
        );
    }
    (
        Arc::new(GitHubSession::default()),
        Box::pin(async { SqliteStore::connect(StorageConfig::from_env()?).await }),
    )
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
