pub use harbor_domain::preferences::GitHubAuthSource;

pub(crate) struct AuthUiState {
    pub(crate) status: GitHubAuthStatus,
    pub(crate) cli_availability: GitHubCliAvailability,
    pub(crate) popover_open: bool,
}

impl Default for AuthUiState {
    fn default() -> Self {
        Self {
            status: GitHubAuthStatus::Loading,
            cli_availability: GitHubCliAvailability::Checking,
            popover_open: false,
        }
    }
}

/// Where a sign-in was started, which decides where its progress and failures show.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SignInSurface {
    /// The sign-in gate, shown while nothing is signed in.
    Gate,
    /// Settings, switching method while the current session stays active.
    Settings,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum GitHubCliAvailability {
    Checking,
    Available,
    Unavailable {
        reason: &'static str,
        retryable: bool,
    },
}

impl GitHubCliAvailability {
    pub(crate) fn unavailable_reason(&self) -> Option<&'static str> {
        match self {
            Self::Checking => Some("Checking GitHub CLI…"),
            Self::Available => None,
            Self::Unavailable { reason, .. } => Some(reason),
        }
    }

    pub(crate) fn can_use(&self) -> bool {
        matches!(self, Self::Available) || self.can_retry()
    }

    pub(crate) fn can_retry(&self) -> bool {
        matches!(
            self,
            Self::Unavailable {
                retryable: true,
                ..
            }
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum GitHubAuthStatus {
    Loading,
    SignedOut,
    MissingClientId,
    SigningIn {
        user_code: String,
        verification_uri: String,
    },
    SignedIn {
        login: Option<String>,
        source: GitHubAuthSource,
    },
    Failed(String),
}

impl GitHubAuthStatus {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Loading => "GitHub",
            Self::SignedOut | Self::MissingClientId | Self::Failed(_) => "Sign in",
            Self::SigningIn { .. } => "Waiting",
            Self::SignedIn { .. } => "GitHub",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AuthSwitchStatus {
    CheckingGitHubCli,
    StartingOAuth,
    WaitingOAuth {
        user_code: String,
        verification_uri: String,
    },
    Failed(String),
}

impl AuthSwitchStatus {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::CheckingGitHubCli => "Checking GitHub CLI",
            Self::StartingOAuth => "Starting GitHub OAuth",
            Self::WaitingOAuth { .. } => "Waiting for GitHub OAuth",
            Self::Failed(_) => "Auth switch failed",
        }
    }

    pub(crate) fn message(&self) -> String {
        match self {
            Self::CheckingGitHubCli => "Checking your authenticated gh session.".to_string(),
            Self::StartingOAuth => "Starting GitHub device login.".to_string(),
            Self::WaitingOAuth { .. } => {
                "Enter the device code in your browser. Your current GitHub session remains active until this completes.".to_string()
            }
            Self::Failed(error) => error.clone(),
        }
    }
}
