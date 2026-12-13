use std::sync::Arc;

use async_trait::async_trait;
use http::Method;
use serde_json::Value;

use crate::{
    ConditionalFetch, GitHubError, GitHubRateLimitStatus, GitHubTransport, HttpCacheValidator,
    Result,
};

use super::{
    coordinator::{GitHubRequest, GitHubRequestKind, REQUEST_TIMEOUT, RequestCoordinator},
    errors::map_gh_auth_status_failure,
    gh_command::run_gh_command,
    graphql_field_arg, graphql_read_key, rest_get_read_key,
};

#[derive(Clone)]
pub struct GhCliTransport {
    coordinator: Arc<RequestCoordinator>,
}

impl std::fmt::Debug for GhCliTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("GhCliTransport")
    }
}

impl Default for GhCliTransport {
    fn default() -> Self {
        Self {
            coordinator: Arc::new(RequestCoordinator::default()),
        }
    }
}

impl GhCliTransport {
    pub async fn preflight(&self) -> Result<()> {
        smol::unblock(|| {
            let output = run_gh_command(
                vec!["auth".to_string(), "status".to_string()],
                None,
                REQUEST_TIMEOUT,
            )?;

            if output.status.success() {
                Ok(())
            } else {
                Err(map_gh_auth_status_failure(&output.stdout, &output.stderr))
            }
        })
        .await
    }

    async fn rest_write(&self, method: Method, path: &str, body: Value) -> Result<Value> {
        let args = vec![
            "api".to_string(),
            "--include".to_string(),
            "--method".to_string(),
            method.to_string(),
            path.to_string(),
            "--input".to_string(),
            "-".to_string(),
        ];

        self.coordinator
            .run_json(
                GitHubRequest::rest(GitHubRequestKind::Mutation, method.as_str(), path),
                None,
                args,
                Some(body.to_string()),
            )
            .await
    }
}

#[async_trait]
impl GitHubTransport for GhCliTransport {
    async fn rest_get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let read_key = rest_get_read_key(path, query);
        self.coordinator
            .run_json(
                GitHubRequest::rest(GitHubRequestKind::Read, "GET", path),
                Some(read_key),
                rest_get_args(path, query, None),
                None,
            )
            .await
    }

    async fn rest_get_conditional(
        &self,
        path: &str,
        query: &[(&str, &str)],
        validator: Option<&HttpCacheValidator>,
    ) -> Result<ConditionalFetch<Value>> {
        self.coordinator
            .run_conditional_json(
                GitHubRequest::rest(GitHubRequestKind::Read, "GET", path),
                rest_get_args(path, query, validator),
                None,
            )
            .await
    }

    async fn rest_post(&self, path: &str, body: Value) -> Result<Value> {
        self.rest_write(Method::POST, path, body).await
    }

    async fn rest_put(&self, path: &str, body: Value) -> Result<Value> {
        self.rest_write(Method::PUT, path, body).await
    }

    async fn rest_patch(&self, path: &str, body: Value) -> Result<Value> {
        self.rest_write(Method::PATCH, path, body).await
    }

    async fn rest_delete(&self, path: &str) -> Result<Value> {
        self.rest_write(Method::DELETE, path, Value::Object(Default::default()))
            .await
    }

    async fn workflow_run_log(
        &self,
        owner: &str,
        repo: &str,
        run_id: u64,
        attempt: Option<u64>,
    ) -> Result<String> {
        let mut args = vec![
            "run".to_string(),
            "view".to_string(),
            run_id.to_string(),
            "--repo".to_string(),
            format!("{owner}/{repo}"),
            "--log".to_string(),
        ];

        if let Some(attempt) = attempt {
            args.extend(["--attempt".to_string(), attempt.to_string()]);
        }
        self.coordinator.run_text(args).await
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        let request = GitHubRequest::graphql(query);
        let read_key =
            (request.kind == GitHubRequestKind::Read).then(|| graphql_read_key(query, &variables));
        let (args, input) = graphql_args(query, &variables)?;

        self.coordinator
            .run_json(request, read_key, args, input)
            .await
    }

    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        self.coordinator.latest_rate_limit()
    }

    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        self.coordinator.latest_rate_limits()
    }
}

/// The `gh api graphql` arguments and, when a variable has no field syntax, the JSON request
/// body that carries the query and its variables instead.
fn graphql_args(query: &str, variables: &Value) -> Result<(Vec<String>, Option<String>)> {
    let mut args = vec![
        "api".to_string(),
        "graphql".to_string(),
        "--include".to_string(),
    ];
    let fields = match variables {
        Value::Null => Some(Vec::new()),
        Value::Object(variables) => variables
            .iter()
            .map(|(key, value)| graphql_field_arg(key, value))
            .collect::<Option<Vec<_>>>(),
        _ => {
            return Err(GitHubError::Transport(
                "graphql variables must be a JSON object".to_string(),
            ));
        }
    };
    let Some(fields) = fields else {
        args.extend(["--input".to_string(), "-".to_string()]);
        let body = serde_json::json!({
            "query": query,
            "variables": variables,
        });
        return Ok((args, Some(body.to_string())));
    };

    args.extend(["--raw-field".to_string(), format!("query={query}")]);
    args.extend(fields.into_iter().flatten());
    Ok((args, None))
}

fn rest_get_args(
    path: &str,
    query: &[(&str, &str)],
    validator: Option<&HttpCacheValidator>,
) -> Vec<String> {
    let mut args = vec![
        "api".to_string(),
        "--include".to_string(),
        "--method".to_string(),
        "GET".to_string(),
        path.to_string(),
    ];

    if let Some(etag) = validator.and_then(|validator| validator.etag.as_deref()) {
        args.push("--header".to_string());
        args.push(format!("If-None-Match: {etag}"));
    }
    if let Some(last_modified) = validator.and_then(|validator| validator.last_modified.as_deref())
    {
        args.push("--header".to_string());
        args.push(format!("If-Modified-Since: {last_modified}"));
    }

    for (key, value) in query {
        args.push("--raw-field".to_string());
        args.push(format!("{key}={value}"));
    }

    args
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn sends_scalar_graphql_variables_as_fields() {
        let (args, input) = graphql_args(
            "query Q { viewer { login } }",
            &json!({ "after": null, "first": 20, "includeLabels": true, "owner": "@acme" }),
        )
        .unwrap();

        assert_eq!(
            args,
            [
                "api",
                "graphql",
                "--include",
                "--raw-field",
                "query=query Q { viewer { login } }",
                "--field",
                "after=null",
                "--field",
                "first=20",
                "--field",
                "includeLabels=true",
                "--raw-field",
                "owner=@acme",
            ]
        );
        assert_eq!(input, None);
    }

    #[test]
    fn sends_list_and_object_graphql_variables_as_a_request_body() {
        let query = "mutation M($input: AddReactionInput!) { addReaction(input: $input) { reaction { id } } }";
        for variables in [
            json!({ "input": { "subjectId": "comment-1" } }),
            json!({ "first": 20, "ids": ["PR_1", "PR_2"] }),
        ] {
            let (args, input) = graphql_args(query, &variables).unwrap();

            assert_eq!(args, ["api", "graphql", "--include", "--input", "-"]);
            assert_eq!(
                serde_json::from_str::<Value>(&input.unwrap()).unwrap(),
                json!({ "query": query, "variables": variables })
            );
        }
    }

    #[test]
    fn accepts_missing_graphql_variables_and_rejects_non_objects() {
        let (args, input) = graphql_args("{ viewer { login } }", &Value::Null).unwrap();
        assert_eq!(
            args,
            [
                "api",
                "graphql",
                "--include",
                "--raw-field",
                "query={ viewer { login } }"
            ]
        );
        assert_eq!(input, None);

        assert!(matches!(
            graphql_args("{ viewer { login } }", &json!(["PR_1"])),
            Err(GitHubError::Transport(_))
        ));
    }

    #[test]
    fn builds_rest_get_arguments() {
        assert_eq!(
            rest_get_args("/user", &[], None),
            ["api", "--include", "--method", "GET", "/user"]
        );

        let validator = HttpCacheValidator {
            etag: Some("\"abc\"".to_string()),
            last_modified: Some("Wed, 01 May 2026 10:00:00 GMT".to_string()),
        };
        assert_eq!(
            rest_get_args(
                "/repos/acme/app/pulls",
                &[("state", "open"), ("per_page", "20")],
                Some(&validator),
            ),
            [
                "api",
                "--include",
                "--method",
                "GET",
                "/repos/acme/app/pulls",
                "--header",
                "If-None-Match: \"abc\"",
                "--header",
                "If-Modified-Since: Wed, 01 May 2026 10:00:00 GMT",
                "--raw-field",
                "state=open",
                "--raw-field",
                "per_page=20",
            ]
        );
    }
}
