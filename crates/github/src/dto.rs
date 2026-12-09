mod checks;
mod notifications;
mod pull_requests;
mod repositories;
mod reviews;
mod workflows;

pub use checks::*;
pub use notifications::*;
pub use pull_requests::*;
pub use repositories::*;
pub use reviews::*;
pub use workflows::*;

use harbor_domain::PullRequestPerson;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct ApiUser {
    login: String,
    #[serde(default, alias = "avatarUrl")]
    avatar_url: Option<String>,
}

impl ApiUser {
    fn into_domain(self) -> PullRequestPerson {
        PullRequestPerson {
            login: self.login,
            avatar_url: self.avatar_url,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct GraphQlPageInfo {
    #[serde(default, rename = "hasNextPage")]
    has_next_page: bool,
    #[serde(default, rename = "endCursor")]
    end_cursor: Option<String>,
}
