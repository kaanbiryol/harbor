#[cfg(test)]
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::Value;

use crate::{ConditionalFetch, GitHubRateLimitStatus, HttpCacheValidator, Result};
#[cfg(test)]
use crate::{GitHubApiFamily, GitHubError};

mod coordinator;
mod errors;
mod gh_cli;
mod gh_command;
mod oauth;
mod octocrab;
mod response;

#[cfg(test)]
use coordinator::{
    MUTATION_REQUEST_INTERVAL, RequestCoordinator, RequestCoordinatorState,
    mutation_interval_remaining,
};
#[cfg(test)]
use errors::{graphql_error, map_failed_status};
pub use gh_cli::GhCliTransport;
pub(crate) use oauth::start_oauth_device_flow;
pub use octocrab::OctocrabTransport;
#[cfg(test)]
use response::parse_json_output;

#[async_trait]
pub trait GitHubTransport: Send + Sync {
    async fn rest_get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value>;
    async fn rest_get_conditional(
        &self,
        path: &str,
        query: &[(&str, &str)],
        _validator: Option<&HttpCacheValidator>,
    ) -> Result<ConditionalFetch<Value>> {
        let value = self.rest_get(path, query).await?;
        Ok(ConditionalFetch::Modified {
            value,
            validator: None,
        })
    }
    async fn rest_post(&self, path: &str, body: Value) -> Result<Value>;
    async fn rest_put(&self, path: &str, body: Value) -> Result<Value>;
    async fn rest_patch(&self, path: &str, body: Value) -> Result<Value>;
    async fn rest_delete(&self, path: &str, body: Value) -> Result<Value>;
    async fn workflow_run_log(
        &self,
        owner: &str,
        repo: &str,
        run_id: u64,
        attempt: Option<u64>,
    ) -> Result<String>;
    async fn graphql(&self, query: &str, variables: Value) -> Result<Value>;

    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        None
    }

    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        self.latest_rate_limit().into_iter().collect()
    }
}

#[derive(Clone, Debug)]
pub enum GitHubTransportSource {
    Token(OctocrabTransport),
    GhCli(GhCliTransport),
}

#[async_trait]
impl GitHubTransport for GitHubTransportSource {
    async fn rest_get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        match self {
            Self::Token(transport) => transport.rest_get(path, query).await,
            Self::GhCli(transport) => transport.rest_get(path, query).await,
        }
    }

    async fn rest_get_conditional(
        &self,
        path: &str,
        query: &[(&str, &str)],
        validator: Option<&HttpCacheValidator>,
    ) -> Result<ConditionalFetch<Value>> {
        match self {
            Self::Token(transport) => transport.rest_get_conditional(path, query, validator).await,
            Self::GhCli(transport) => transport.rest_get_conditional(path, query, validator).await,
        }
    }

    async fn rest_post(&self, path: &str, body: Value) -> Result<Value> {
        match self {
            Self::Token(transport) => transport.rest_post(path, body).await,
            Self::GhCli(transport) => transport.rest_post(path, body).await,
        }
    }

    async fn rest_put(&self, path: &str, body: Value) -> Result<Value> {
        match self {
            Self::Token(transport) => transport.rest_put(path, body).await,
            Self::GhCli(transport) => transport.rest_put(path, body).await,
        }
    }

    async fn rest_patch(&self, path: &str, body: Value) -> Result<Value> {
        match self {
            Self::Token(transport) => transport.rest_patch(path, body).await,
            Self::GhCli(transport) => transport.rest_patch(path, body).await,
        }
    }

    async fn rest_delete(&self, path: &str, body: Value) -> Result<Value> {
        match self {
            Self::Token(transport) => transport.rest_delete(path, body).await,
            Self::GhCli(transport) => transport.rest_delete(path, body).await,
        }
    }

    async fn workflow_run_log(
        &self,
        owner: &str,
        repo: &str,
        run_id: u64,
        attempt: Option<u64>,
    ) -> Result<String> {
        match self {
            Self::Token(transport) => {
                transport
                    .workflow_run_log(owner, repo, run_id, attempt)
                    .await
            }
            Self::GhCli(transport) => {
                transport
                    .workflow_run_log(owner, repo, run_id, attempt)
                    .await
            }
        }
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        match self {
            Self::Token(transport) => transport.graphql(query, variables).await,
            Self::GhCli(transport) => transport.graphql(query, variables).await,
        }
    }

    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        match self {
            Self::Token(transport) => transport.latest_rate_limit(),
            Self::GhCli(transport) => transport.latest_rate_limit(),
        }
    }

    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        match self {
            Self::Token(transport) => transport.latest_rate_limits(),
            Self::GhCli(transport) => transport.latest_rate_limits(),
        }
    }
}

fn rest_get_read_key(path: &str, query: &[(&str, &str)]) -> String {
    let mut key = format!("rest-get:{path}");

    for (name, value) in query {
        key.push('\n');
        key.push_str(name);
        key.push('=');
        key.push_str(value);
    }

    key
}

fn rest_operation_name(method: &str, path: &str) -> String {
    format!("{method} {path}")
}

fn graphql_read_key(query: &str, variables: &Value) -> String {
    format!("graphql:{query}\n{}", variables)
}

fn graphql_operation_name(query: &str) -> String {
    let mut saw_operation_keyword = false;
    for token in query
        .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .filter(|token| !token.is_empty())
    {
        if saw_operation_keyword {
            return token.to_string();
        }

        if matches!(token, "query" | "mutation" | "subscription") {
            saw_operation_keyword = true;
        }
    }

    if is_graphql_mutation(query) {
        "GraphQL mutation".to_string()
    } else {
        "GraphQL query".to_string()
    }
}

/// A document's operation keyword is its first token once whitespace and `#` comments are
/// skipped. Reading a mutation as a query would dedupe it and skip its pacing.
fn is_graphql_mutation(query: &str) -> bool {
    let mut document = query.trim_start();
    while let Some(comment) = document.strip_prefix('#') {
        document = comment
            .split_once('\n')
            .map_or("", |(_, rest)| rest)
            .trim_start();
    }

    document.strip_prefix("mutation").is_some_and(|rest| {
        !rest.starts_with(|character: char| character.is_ascii_alphanumeric() || character == '_')
    })
}

/// The `gh api graphql` flag and field for a scalar variable. Lists and objects have no field
/// syntax, so variables holding one are sent as a JSON request body instead.
fn graphql_field_arg(key: &str, value: &Value) -> Option<[String; 2]> {
    let (flag, value) = match value {
        Value::Null => ("--field", "null".to_string()),
        Value::Bool(value) => ("--field", value.to_string()),
        Value::Number(value) => ("--field", value.to_string()),
        Value::String(value) => ("--raw-field", value.clone()),
        Value::Array(_) | Value::Object(_) => return None,
    };

    Some([flag.to_string(), format!("{key}={value}")])
}

#[cfg(test)]
mod tests;
