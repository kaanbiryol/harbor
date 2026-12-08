#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitHubAuthSource {
    OAuth,
    GhCli,
}

impl GitHubAuthSource {
    pub(crate) fn storage_value(self) -> &'static str {
        match self {
            Self::OAuth => "oauth",
            Self::GhCli => "gh_cli",
        }
    }

    pub(in crate::workspace) fn from_storage_value(value: &str) -> Option<Self> {
        match value.trim() {
            "oauth" => Some(Self::OAuth),
            "gh_cli" => Some(Self::GhCli),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::OAuth => "GitHub OAuth",
            Self::GhCli => "GitHub CLI",
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_source_round_trips_storage_values() {
        assert_eq!(
            GitHubAuthSource::from_storage_value(GitHubAuthSource::OAuth.storage_value()),
            Some(GitHubAuthSource::OAuth)
        );
        assert_eq!(
            GitHubAuthSource::from_storage_value(GitHubAuthSource::GhCli.storage_value()),
            Some(GitHubAuthSource::GhCli)
        );
    }

    #[test]
    fn auth_source_rejects_unknown_storage_values() {
        assert_eq!(GitHubAuthSource::from_storage_value(""), None);
        assert_eq!(GitHubAuthSource::from_storage_value("github"), None);
    }
}
