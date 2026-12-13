use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

use smol::io::AsyncWriteExt;

use super::errors::map_spawn_error;
use crate::{GitHubError, Result};

const GH_EXECUTABLE: &str = "gh";
const HARBOR_GH_PATH_ENV: &str = "HARBOR_GH_PATH";
const MACOS_GH_PATHS: &[&str] = &[
    "/opt/homebrew/bin/gh",
    "/usr/local/bin/gh",
    "/opt/local/bin/gh",
];

fn gh_command() -> Command {
    Command::new(resolve_gh_executable())
}

pub(super) fn run_gh_command(
    args: Vec<String>,
    input: Option<String>,
    timeout: Duration,
) -> Result<Output> {
    let mut command = gh_command();
    command.args(args);
    run_command(command, input, timeout)
}

/// Runs `command` to completion, or kills it at `timeout` so a hung `gh` cannot hold its
/// request slot forever.
fn run_command(command: Command, input: Option<String>, timeout: Duration) -> Result<Output> {
    let mut command = smol::process::Command::from(command);
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Dropping the child, at the deadline or after a failed stdin write, kills and reaps it.
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(map_spawn_error)?;
    let stdin = child.stdin.take();

    let output = async move {
        if let (Some(input), Some(mut stdin)) = (input, stdin) {
            stdin
                .write_all(input.as_bytes())
                .await
                .map_err(|error| GitHubError::Transport(error.to_string()))?;
        }
        child
            .output()
            .await
            .map_err(|error| GitHubError::Transport(error.to_string()))
    };
    let deadline = async {
        smol::Timer::after(timeout).await;
        Err(GitHubError::Transport(format!(
            "gh command timed out after {} seconds",
            timeout.as_secs()
        )))
    };

    smol::block_on(smol::future::or(output, deadline))
}

fn resolve_gh_executable() -> PathBuf {
    resolve_gh_executable_with(
        env::var_os(HARBOR_GH_PATH_ENV).as_deref(),
        env::var_os("PATH").as_deref(),
        fallback_gh_paths(),
        is_executable_file,
    )
}

fn fallback_gh_paths() -> Vec<PathBuf> {
    let mut paths = MACOS_GH_PATHS.iter().map(PathBuf::from).collect::<Vec<_>>();

    if let Some(home) = env::var_os("HOME")
        && !home.is_empty()
    {
        append_home_fallback_paths(&mut paths, &PathBuf::from(home));
    }

    paths
}

fn append_home_fallback_paths(paths: &mut Vec<PathBuf>, home: &Path) {
    paths.push(home.join(".local/share/mise/shims/gh"));
    paths.push(home.join(".local/share/rtx/shims/gh"));
    paths.push(home.join(".asdf/shims/gh"));
    paths.push(home.join(".nix-profile/bin/gh"));
}

fn resolve_gh_executable_with<I, F>(
    configured_path: Option<&OsStr>,
    path_value: Option<&OsStr>,
    fallback_paths: I,
    is_executable: F,
) -> PathBuf
where
    I: IntoIterator,
    I::Item: AsRef<Path>,
    F: Fn(&Path) -> bool,
{
    if let Some(path) = configured_path
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }

    if let Some(path) = path_value {
        for directory in env::split_paths(path) {
            let candidate = directory.join(GH_EXECUTABLE);
            if is_executable(&candidate) {
                return candidate;
            }
        }
    }

    for candidate in fallback_paths {
        let candidate = candidate.as_ref();
        if is_executable(candidate) {
            return candidate.to_path_buf();
        }
    }

    PathBuf::from(GH_EXECUTABLE)
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };

    if !metadata.is_file() {
        return false;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        metadata.permissions().mode() & 0o111 != 0
    }

    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, thread, time::Instant};

    use super::*;

    /// A shell that records its process id in `pid_file` before running `script`.
    fn fake_gh(pid_file: &Path, script: &str) -> Command {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(format!(r#"echo $$ > "$0"; {script}"#))
            .arg(pid_file);
        command
    }

    /// Waits until the process recorded in `pid_file` has been reaped. A zombie still answers
    /// `kill -0`, so this also fails for a child that was killed but never waited on.
    fn assert_process_reaped(pid_file: &Path) {
        let pid = fs::read_to_string(pid_file).unwrap();
        let pid = pid.trim();
        fs::remove_file(pid_file).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
        {
            assert!(Instant::now() < deadline, "process {pid} is still around");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn hung_gh_command_is_killed_at_its_deadline() {
        let pid_file = env::temp_dir().join(format!("harbor-hung-gh-{}", std::process::id()));
        let started_at = Instant::now();

        let result = run_command(
            fake_gh(&pid_file, "exec sleep 30"),
            None,
            Duration::from_millis(500),
        );

        match result {
            Err(GitHubError::Transport(message)) => assert!(message.contains("timed out")),
            other => panic!("expected a timeout, got {other:?}"),
        }
        assert!(started_at.elapsed() < Duration::from_secs(10));
        assert_process_reaped(&pid_file);
    }

    #[test]
    fn gh_command_that_stops_reading_its_input_is_reaped() {
        let pid_file =
            env::temp_dir().join(format!("harbor-closed-stdin-gh-{}", std::process::id()));

        let result = run_command(
            fake_gh(&pid_file, "exit 0"),
            Some("x".repeat(1 << 20)),
            Duration::from_secs(10),
        );

        assert!(matches!(result, Err(GitHubError::Transport(_))));
        assert_process_reaped(&pid_file);
    }

    #[test]
    fn resolves_gh_from_path_before_fallbacks() {
        let path = env::join_paths(["/usr/bin", "/custom/bin"]).unwrap();
        let fallback = [PathBuf::from("/opt/homebrew/bin/gh")];

        let resolved = resolve_gh_executable_with(None, Some(&path), fallback, |path| {
            path == Path::new("/custom/bin/gh") || path == Path::new("/opt/homebrew/bin/gh")
        });

        assert_eq!(resolved, PathBuf::from("/custom/bin/gh"));
    }

    #[test]
    fn resolves_gh_from_macos_fallbacks_when_path_is_missing_it() {
        let path = env::join_paths(["/usr/bin", "/bin"]).unwrap();
        let fallback = [PathBuf::from("/opt/homebrew/bin/gh")];

        let resolved = resolve_gh_executable_with(None, Some(&path), fallback, |path| {
            path == Path::new("/opt/homebrew/bin/gh")
        });

        assert_eq!(resolved, PathBuf::from("/opt/homebrew/bin/gh"));
    }

    #[test]
    fn configured_gh_path_takes_priority() {
        let path = env::join_paths(["/usr/bin", "/custom/bin"]).unwrap();
        let fallback = [PathBuf::from("/opt/homebrew/bin/gh")];

        let resolved = resolve_gh_executable_with(
            Some(OsStr::new("/configured/gh")),
            Some(&path),
            fallback,
            |_| true,
        );

        assert_eq!(resolved, PathBuf::from("/configured/gh"));
    }

    #[test]
    fn falls_back_to_gh_command_name_when_unresolved() {
        let path = env::join_paths(["/usr/bin", "/bin"]).unwrap();
        let fallback = [PathBuf::from("/opt/homebrew/bin/gh")];

        let resolved = resolve_gh_executable_with(None, Some(&path), fallback, |_| false);

        assert_eq!(resolved, PathBuf::from("gh"));
    }

    #[test]
    fn fallback_paths_include_version_manager_shims() {
        let mut paths = Vec::new();
        append_home_fallback_paths(&mut paths, Path::new("/Users/octocat"));

        assert!(paths.contains(&PathBuf::from("/Users/octocat/.local/share/mise/shims/gh")));
        assert!(paths.contains(&PathBuf::from("/Users/octocat/.asdf/shims/gh")));
    }
}
