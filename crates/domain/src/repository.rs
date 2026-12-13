use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct RepoId {
    pub owner: String,
    pub name: String,
}

impl RepoId {
    pub fn new(owner: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            name: name.into(),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        let (owner, name) = value.split_once('/')?;

        if owner.is_empty()
            || name.is_empty()
            || name.contains('/')
            || owner.chars().any(char::is_whitespace)
            || name.chars().any(char::is_whitespace)
        {
            None
        } else {
            Some(Self::new(owner, name))
        }
    }

    pub fn matches_ignore_ascii_case(&self, other: &Self) -> bool {
        self.owner.eq_ignore_ascii_case(&other.owner) && self.name.eq_ignore_ascii_case(&other.name)
    }

    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    pub fn pull_request(&self, number: u64) -> PullRequestRef {
        PullRequestRef {
            repo: self.clone(),
            number,
        }
    }
}

/// Where a pull request lives on GitHub: its repository and its number there.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct PullRequestRef {
    pub repo: RepoId,
    pub number: u64,
}

impl PullRequestRef {
    /// Whether this names `pull_request`, whatever its head or state.
    pub fn refers_to(&self, pull_request: &crate::PullRequest) -> bool {
        self.number == pull_request.number && self.repo == pull_request.repo
    }

    /// Reads a pasted `github.com/<owner>/<repo>/pull/<number>` link, with or without a scheme
    /// and with any trailing tab, query or fragment.
    pub fn parse_link(value: &str) -> Option<Self> {
        let value = value.trim();
        let value = value
            .strip_prefix("https://")
            .or_else(|| value.strip_prefix("http://"))
            .unwrap_or(value);
        let value = value.strip_prefix("www.").unwrap_or(value);
        let path = value.strip_prefix("github.com/")?;
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let mut segments = path.split('/');
        let (owner, name, pull, number) = (
            segments.next()?,
            segments.next()?,
            segments.next()?,
            segments.next()?,
        );
        let number = number.parse::<u64>().ok().filter(|number| *number > 0)?;
        if pull != "pull" || owner.is_empty() || name.is_empty() {
            return None;
        }
        Some(RepoId::new(owner, name).pull_request(number))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Repository {
    pub id: RepoId,
    pub default_branch: String,
    pub private: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pull_request_links() {
        let expected = Some(RepoId::new("acme", "app").pull_request(42));
        for link in [
            "https://github.com/acme/app/pull/42",
            "  github.com/acme/app/pull/42/files ",
            "http://www.github.com/acme/app/pull/42?w=1",
            "https://github.com/acme/app/pull/42#discussion_r1",
        ] {
            assert_eq!(PullRequestRef::parse_link(link), expected, "{link}");
        }
        for text in [
            "acme/app#42",
            "https://github.com/acme/app/issues/42",
            "https://github.com/acme/app/pull/0",
            "https://gitlab.com/acme/app/pull/42",
            "fix login bug",
        ] {
            assert_eq!(PullRequestRef::parse_link(text), None, "{text}");
        }
    }
}
