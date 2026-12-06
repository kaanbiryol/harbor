#[cfg(target_os = "macos")]
use std::ffi::OsString;
#[cfg(target_os = "macos")]
use std::path::Path;
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Command;

use crate::{GitError, Result};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ExternalApp {
    VsCode,
    Cursor,
    Zed,
    Finder,
    Terminal,
    Ghostty,
    Warp,
    Xcode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExternalAppKind {
    Editor,
    Finder,
    Terminal,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OpenTarget {
    File(PathBuf),
    Directory(PathBuf),
    Reveal(PathBuf),
}

impl ExternalApp {
    pub const ALL: [Self; 8] = [
        Self::VsCode,
        Self::Cursor,
        Self::Zed,
        Self::Finder,
        Self::Terminal,
        Self::Ghostty,
        Self::Warp,
        Self::Xcode,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::VsCode => "VS Code",
            Self::Cursor => "Cursor",
            Self::Zed => "Zed",
            Self::Finder => "Finder",
            Self::Terminal => "Terminal",
            Self::Ghostty => "Ghostty",
            Self::Warp => "Warp",
            Self::Xcode => "Xcode",
        }
    }

    pub fn kind(self) -> ExternalAppKind {
        match self {
            Self::Finder => ExternalAppKind::Finder,
            Self::Terminal | Self::Ghostty | Self::Warp => ExternalAppKind::Terminal,
            Self::VsCode | Self::Cursor | Self::Zed | Self::Xcode => ExternalAppKind::Editor,
        }
    }

    pub fn is_available(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.bundle_path().is_some()
        }

        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    /// Returns the app's icon as PNG bytes. The icon is read from the installed app bundle
    /// rather than shipped with Harbor so no third-party artwork is redistributed.
    pub fn icon_png(self) -> Option<Vec<u8>> {
        #[cfg(target_os = "macos")]
        {
            use objc2::AnyThread;
            use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
            use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

            const ICON_POINTS: f64 = 32.0;

            let path = self.bundle_path()?;
            let image =
                NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path.to_str()?));
            let mut rect = NSRect::new(NSPoint::ZERO, NSSize::new(ICON_POINTS, ICON_POINTS));
            // SAFETY: `rect` is a valid pointer for the duration of the call and no hints are passed.
            let cg_image =
                unsafe { image.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
            let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg_image);
            // SAFETY: an empty properties dictionary is valid for every file type.
            let png = unsafe {
                bitmap.representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )
            }?;
            Some(png.to_vec())
        }

        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    #[cfg(target_os = "macos")]
    fn bundle_path(self) -> Option<PathBuf> {
        match self {
            Self::Finder => Some(PathBuf::from("/System/Library/CoreServices/Finder.app")),
            Self::Terminal => Some(PathBuf::from("/System/Applications/Utilities/Terminal.app")),
            Self::Xcode => application_directories()
                .iter()
                .find_map(|directory| xcode_bundle_in(directory)),
            _ => application_directories()
                .into_iter()
                .map(|directory| directory.join(format!("{}.app", self.macos_app_name())))
                .find(|path| path.exists()),
        }
    }

    #[cfg(target_os = "macos")]
    fn macos_app_name(self) -> &'static str {
        match self {
            Self::VsCode => "Visual Studio Code",
            Self::Cursor => "Cursor",
            Self::Zed => "Zed",
            Self::Finder => "Finder",
            Self::Terminal => "Terminal",
            Self::Ghostty => "Ghostty",
            Self::Warp => "Warp",
            Self::Xcode => "Xcode",
        }
    }
}

pub fn open_external_app(app: ExternalApp, target: OpenTarget) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let Some(app_path) = app.bundle_path() else {
            return Err(GitError::Command(format!(
                "{} is not installed",
                app.label()
            )));
        };

        // A folder gives Xcode no build schemes, so prefer the project it contains.
        let target = match target {
            OpenTarget::Directory(directory) if app == ExternalApp::Xcode => {
                OpenTarget::Directory(xcode_project_in(&directory).unwrap_or(directory))
            }
            target => target,
        };
        let args = macos_open_args(app, &app_path, &target);
        let output = Command::new("open")
            .args(args.iter().map(OsString::as_os_str))
            .output()
            .map_err(|error| GitError::Command(format!("failed to run open: {error}")))?;

        if output.status.success() {
            Ok(())
        } else {
            Err(GitError::Command(crate::command_output_message(
                "open", &output,
            )))
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, target);
        Err(GitError::UnsupportedPlatform)
    }
}

#[cfg(target_os = "macos")]
fn application_directories() -> Vec<PathBuf> {
    let mut directories = vec![PathBuf::from("/Applications")];

    if let Some(home) = std::env::var_os("HOME") {
        directories.push(PathBuf::from(home).join("Applications"));
    }

    directories
}

/// Finds Xcode in `directory`, including versioned installs such as `Xcode-27.0.0.app`.
/// `Xcode.app` wins; otherwise the last name in sort order is taken as the newest version.
#[cfg(target_os = "macos")]
fn xcode_bundle_in(directory: &Path) -> Option<PathBuf> {
    let exact = directory.join("Xcode.app");
    if exact.exists() {
        return Some(exact);
    }

    std::fs::read_dir(directory)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("Xcode") && name.ends_with(".app"))
        })
        .max()
}

/// Returns the workspace or project at the root of `directory`, preferring a workspace
/// because it is what CocoaPods and multi-project setups expect to be opened.
#[cfg(target_os = "macos")]
fn xcode_project_in(directory: &Path) -> Option<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(directory)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();

    ["xcworkspace", "xcodeproj"]
        .into_iter()
        .find_map(|extension| {
            entries
                .iter()
                .find(|path| path.extension().is_some_and(|found| found == extension))
                .cloned()
        })
}

#[cfg(target_os = "macos")]
fn macos_open_args(app: ExternalApp, app_path: &Path, target: &OpenTarget) -> Vec<OsString> {
    match (app, target) {
        (ExternalApp::Finder, OpenTarget::Reveal(path)) => {
            vec![OsString::from("-R"), path.as_os_str().to_os_string()]
        }
        (_, OpenTarget::File(path) | OpenTarget::Directory(path) | OpenTarget::Reveal(path)) => {
            vec![
                OsString::from("-a"),
                app_path.as_os_str().to_os_string(),
                path.as_os_str().to_os_string(),
            ]
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn builds_macos_open_arguments() {
        let args = macos_open_args(
            ExternalApp::Zed,
            Path::new("/Applications/Zed.app"),
            &OpenTarget::File(PathBuf::from("/tmp/app/src/main.rs")),
        );

        assert_eq!(
            args,
            vec![
                OsString::from("-a"),
                OsString::from("/Applications/Zed.app"),
                OsString::from("/tmp/app/src/main.rs")
            ]
        );

        let args = macos_open_args(
            ExternalApp::Finder,
            Path::new("/System/Library/CoreServices/Finder.app"),
            &OpenTarget::Reveal(PathBuf::from("/tmp/app/src/main.rs")),
        );

        assert_eq!(
            args,
            vec![OsString::from("-R"), OsString::from("/tmp/app/src/main.rs")]
        );
    }

    fn fixture_directory(name: &str, entries: &[&str]) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "harbor-external-apps-{name}-{}",
            std::process::id()
        ));
        if directory.exists() {
            std::fs::remove_dir_all(&directory).expect("clear fixture directory");
        }
        for entry in entries {
            std::fs::create_dir_all(directory.join(entry)).expect("create fixture entry");
        }
        directory
    }

    #[test]
    fn finds_versioned_xcode_bundles() {
        let directory = fixture_directory(
            "xcode-versioned",
            &["Xcode-26.2.app", "Xcode-27.0.0.app", "Xcodes.txt"],
        );
        assert_eq!(
            xcode_bundle_in(&directory),
            Some(directory.join("Xcode-27.0.0.app"))
        );

        std::fs::create_dir_all(directory.join("Xcode.app")).expect("create Xcode.app");
        assert_eq!(
            xcode_bundle_in(&directory),
            Some(directory.join("Xcode.app"))
        );

        let empty = fixture_directory("xcode-missing", &["Zed.app"]);
        assert_eq!(xcode_bundle_in(&empty), None);
    }

    #[test]
    fn prefers_xcode_workspace_over_project() {
        let directory = fixture_directory(
            "xcode-project",
            &["App.xcodeproj", "App.xcworkspace", "Sources"],
        );
        assert_eq!(
            xcode_project_in(&directory),
            Some(directory.join("App.xcworkspace"))
        );

        let project_only = fixture_directory("xcode-project-only", &["App.xcodeproj", "Sources"]);
        assert_eq!(
            xcode_project_in(&project_only),
            Some(project_only.join("App.xcodeproj"))
        );

        let folder = fixture_directory("xcode-folder", &["Sources"]);
        assert_eq!(xcode_project_in(&folder), None);
    }
}
