#[cfg(target_os = "macos")]
pub(crate) fn install() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    const HARBOR_ICON: &[u8] = include_bytes!("../assets/harbor.icns");

    let Some(main_thread) = MainThreadMarker::new() else {
        tracing::warn!("skipping app icon install off the main thread");
        return;
    };
    let data = NSData::with_bytes(HARBOR_ICON);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(main_thread);
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn install() {}

#[cfg(target_os = "macos")]
pub(crate) fn install_dock_badge(cx: &mut gpui::App) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;

    cx.set_global(harbor_ui::DockBadge::new(|count| {
        let Some(main_thread) = MainThreadMarker::new() else {
            tracing::warn!("skipping dock badge update off the main thread");
            return;
        };
        let label = count.map(|count| NSString::from_str(&count.to_string()));
        NSApplication::sharedApplication(main_thread)
            .dockTile()
            .setBadgeLabel(label.as_deref());
    }));
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn install_dock_badge(_cx: &mut gpui::App) {}
