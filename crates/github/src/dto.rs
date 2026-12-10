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
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{GitHubError, Result};

pub(crate) fn from_json<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|error| GitHubError::Mapping(error.to_string()))
}

#[derive(Debug, Deserialize)]
struct GraphQlResponse<T> {
    data: Option<T>,
}

/// Takes `data` out of a GraphQL response. The transport has already turned a response that
/// GitHub rejected into an error, so its `errors` are not looked at again.
fn graphql_data<T: DeserializeOwned>(value: Value) -> Result<T> {
    from_json::<GraphQlResponse<T>>(value)?
        .data
        .ok_or_else(|| GitHubError::Mapping("missing GraphQL response data".to_string()))
}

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

#[derive(Debug, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
struct GraphQlConnection<T> {
    #[serde(default)]
    nodes: Vec<Option<T>>,
    #[serde(default, rename = "pageInfo")]
    page_info: GraphQlPageInfo,
}

impl<T> Default for GraphQlConnection<T> {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            page_info: GraphQlPageInfo::default(),
        }
    }
}
