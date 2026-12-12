use http::header;
use octocrab::{Octocrab, auth::DeviceCodes};
use secrecy::{ExposeSecret, SecretString};

use crate::{GitHubError, Result};

use super::errors::map_octocrab_error;

pub(crate) struct GitHubDeviceFlow {
    client_id: String,
    codes: DeviceCodes,
}

impl GitHubDeviceFlow {
    pub(crate) fn user_code(&self) -> &str {
        &self.codes.user_code
    }

    pub(crate) fn verification_uri(&self) -> &str {
        &self.codes.verification_uri
    }

    /// Polls until the user approves the device code. Dropping the returned future stops
    /// polling, so a replaced sign-in never redeems its abandoned code.
    pub(crate) async fn poll_for_token(self) -> Result<String> {
        let runtime = oauth_runtime()?;
        let handle = runtime.spawn(async move {
            let client_id = SecretString::from(self.client_id);
            let crab = oauth_device_crab()?;
            let auth = self
                .codes
                .poll_until_available(&crab, &client_id)
                .await
                .map_err(map_octocrab_error)?;

            Ok(auth.access_token.expose_secret().to_string())
        });
        let mut poll = DevicePoll {
            runtime: Some(runtime),
            handle,
        };
        (&mut poll.handle)
            .await
            .map_err(|error| GitHubError::Transport(error.to_string()))?
    }
}

/// A device code poll and the runtime it runs on, stopped when dropped.
struct DevicePoll {
    runtime: Option<tokio::runtime::Runtime>,
    handle: tokio::task::JoinHandle<Result<String>>,
}

impl Drop for DevicePoll {
    fn drop(&mut self) {
        self.handle.abort();
        // The poll may be dropped on the UI thread, which must not wait for the runtime.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

pub(crate) async fn start_oauth_device_flow(client_id: String) -> Result<GitHubDeviceFlow> {
    smol::unblock(move || {
        let runtime = oauth_runtime()?;
        runtime.block_on(async move {
            let secret_client_id = SecretString::from(client_id.clone());
            let crab = oauth_device_crab()?;
            let codes = crab
                .authenticate_as_device(&secret_client_id, ["repo", "read:org"])
                .await
                .map_err(map_octocrab_error)?;

            Ok(GitHubDeviceFlow { client_id, codes })
        })
    })
    .await
}

fn oauth_runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("harbor-github-oauth")
        .worker_threads(1)
        .build()
        .map_err(|error| GitHubError::Transport(error.to_string()))
}

fn oauth_device_crab() -> Result<Octocrab> {
    Octocrab::builder()
        .base_uri("https://github.com")
        .map_err(map_octocrab_error)?
        .add_header(header::ACCEPT, "application/json".to_string())
        .build()
        .map_err(map_octocrab_error)
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;

    #[test]
    fn dropping_a_device_poll_stops_it() {
        let runtime = oauth_runtime().expect("build runtime");
        let (poll_alive, poll_stopped) = mpsc::channel::<()>();
        let handle = runtime.spawn(async move {
            let _poll_alive = poll_alive;
            std::future::pending::<Result<String>>().await
        });
        drop(DevicePoll {
            runtime: Some(runtime),
            handle,
        });

        // The channel disconnects once the poll's future is dropped.
        assert_eq!(
            poll_stopped.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
