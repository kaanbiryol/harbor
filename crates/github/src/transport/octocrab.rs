use std::{future::Future, io::Read, pin::Pin, sync::Arc, time::Duration};

use async_trait::async_trait;
use http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use http_body_util::BodyExt;
use octocrab::{Octocrab, service::middleware::retry::RetryConfig};
use serde_json::Value;
use url::form_urlencoded;

use crate::{
    ConditionalFetch, GitHubError, GitHubRateLimitStatus, GitHubTransport, HttpCacheValidator,
    Result,
};

use super::{
    coordinator::{GitHubRequest, GitHubRequestKind, RequestCoordinator},
    errors::{map_http_failure, map_octocrab_error},
    graphql_read_key,
    response::workflow_log_text_from_zip,
    rest_get_read_key,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

type OctocrabBuilder = octocrab::OctocrabBuilder<
    octocrab::NoSvc,
    octocrab::DefaultOctocrabBuilderConfig,
    octocrab::NoAuth,
    octocrab::NotLayerReady,
>;

#[derive(Clone)]
pub struct OctocrabTransport {
    client: Octocrab,
    coordinator: Arc<RequestCoordinator>,
    runtime: Arc<tokio::runtime::Runtime>,
}

impl std::fmt::Debug for OctocrabTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("OctocrabTransport")
    }
}

impl OctocrabTransport {
    pub fn with_token(token: impl Into<String>) -> Result<Self> {
        Self::with_builder(Octocrab::builder().personal_token(token.into()))
    }

    fn with_builder(builder: OctocrabBuilder) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("harbor-github")
            .worker_threads(2)
            .build()
            .map_err(|error| GitHubError::Transport(error.to_string()))?;
        let client = runtime.block_on(async {
            builder
                // octocrab's default resends every failed request three times, mutations
                // included, and GitHub may already have applied the first attempt.
                .add_retry_config(RetryConfig::None)
                .set_connect_timeout(Some(CONNECT_TIMEOUT))
                // octocrab's client never asks for compression, and a large pull request's
                // file list is several megabytes of JSON that gzip shrinks about fourfold.
                .add_header(header::ACCEPT_ENCODING, "gzip".to_string())
                .build()
                .map_err(map_octocrab_error)
        })?;

        Ok(Self {
            client,
            coordinator: Arc::new(RequestCoordinator::default()),
            runtime: Arc::new(runtime),
        })
    }

    async fn rest_write(&self, method: Method, path: &str, body: Value) -> Result<Value> {
        let request = GitHubRequest::rest(GitHubRequestKind::Mutation, method.as_str(), path);
        let path = path.to_string();
        let body = Arc::new(body);
        let client = self.client.clone();
        let runtime = self.runtime.clone();
        self.coordinator
            .run_octocrab_json(runtime, request, None, move || {
                let method = method.clone();
                let path = path.clone();
                let body = body.clone();
                let client = client.clone();
                Box::pin(async move {
                    let response = match method {
                        Method::PUT => client._put(path, Some(&*body)).await,
                        Method::PATCH => client._patch(path, Some(&*body)).await,
                        Method::DELETE => client._delete(path, Some(&*body)).await,
                        _ => client._post(path, Some(&*body)).await,
                    }
                    .map_err(map_octocrab_error)?;
                    octocrab_response(response).await
                })
            })
            .await
    }
}

pub(super) type OctocrabRequestFuture =
    Pin<Box<dyn Future<Output = Result<OctocrabResponse>> + Send>>;

pub(super) struct OctocrabResponse {
    pub(super) status: StatusCode,
    pub(super) headers: HeaderMap,
    pub(super) body: Vec<u8>,
}

impl OctocrabResponse {
    pub(super) fn into_success(self) -> Result<Self> {
        if self.status.is_success() {
            Ok(self)
        } else {
            Err(map_http_failure(self.status, &self.headers, &self.body))
        }
    }
}

#[async_trait]
impl GitHubTransport for OctocrabTransport {
    async fn rest_get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let uri = path_with_query(path, query);
        let read_key = rest_get_read_key(path, query);
        let client = self.client.clone();
        let runtime = self.runtime.clone();
        self.coordinator
            .run_octocrab_json(
                runtime,
                GitHubRequest::rest(GitHubRequestKind::Read, "GET", path),
                Some(read_key),
                move || {
                    let client = client.clone();
                    let uri = uri.clone();
                    Box::pin(async move {
                        let response = client._get(uri).await.map_err(map_octocrab_error)?;
                        octocrab_response(response).await
                    })
                },
            )
            .await
    }

    async fn rest_get_conditional(
        &self,
        path: &str,
        query: &[(&str, &str)],
        validator: Option<&HttpCacheValidator>,
    ) -> Result<ConditionalFetch<Value>> {
        let uri = path_with_query(path, query);
        let headers = conditional_headers(validator)?;
        let client = self.client.clone();
        let runtime = self.runtime.clone();
        self.coordinator
            .run_octocrab_conditional_json(
                runtime,
                GitHubRequest::rest(GitHubRequestKind::Read, "GET", path),
                move || {
                    let client = client.clone();
                    let uri = uri.clone();
                    let headers = headers.clone();
                    Box::pin(async move {
                        let response = client
                            ._get_with_headers(uri, Some(headers))
                            .await
                            .map_err(map_octocrab_error)?;
                        octocrab_response(response).await
                    })
                },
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
        let suffix = attempt
            .map(|attempt| format!("/attempts/{attempt}"))
            .unwrap_or_default();
        let path = format!("/repos/{owner}/{repo}/actions/runs/{run_id}{suffix}/logs");
        let client = self.client.clone();
        let runtime = self.runtime.clone();
        self.coordinator
            .run_octocrab_text(
                runtime,
                GitHubRequest::rest(GitHubRequestKind::Read, "GET", &path),
                move || {
                    let client = client.clone();
                    let path = path.clone();
                    Box::pin(async move {
                        let response = client._get(path).await.map_err(map_octocrab_error)?;
                        let response = client
                            .follow_location_to_data(response)
                            .await
                            .map_err(map_octocrab_error)?;
                        octocrab_response(response).await
                    })
                },
                workflow_log_text_from_zip,
            )
            .await
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        let request = GitHubRequest::graphql(query);
        let read_key =
            (request.kind == GitHubRequestKind::Read).then(|| graphql_read_key(query, &variables));
        let body = Arc::new(serde_json::json!({
            "query": query,
            "variables": variables,
        }));
        let client = self.client.clone();
        let runtime = self.runtime.clone();
        self.coordinator
            .run_octocrab_json(runtime, request, read_key, move || {
                let client = client.clone();
                let body = body.clone();
                Box::pin(async move {
                    let response = client
                        ._post("/graphql", Some(&*body))
                        .await
                        .map_err(map_octocrab_error)?;
                    octocrab_response(response).await
                })
            })
            .await
    }

    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        self.coordinator.latest_rate_limit()
    }

    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        self.coordinator.latest_rate_limits()
    }
}

async fn octocrab_response(
    response: http::Response<http_body_util::combinators::BoxBody<bytes::Bytes, octocrab::Error>>,
) -> Result<OctocrabResponse> {
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .map_err(map_octocrab_error)?
        .to_bytes();
    let body = decoded_body(&headers, &body)?;

    Ok(OctocrabResponse {
        status,
        headers,
        body,
    })
}

fn decoded_body(headers: &HeaderMap, body: &[u8]) -> Result<Vec<u8>> {
    let gzipped = headers
        .get(header::CONTENT_ENCODING)
        .is_some_and(|encoding| encoding.as_bytes().eq_ignore_ascii_case(b"gzip"));
    if !gzipped {
        return Ok(body.to_vec());
    }
    let mut decoded = Vec::new();
    flate2::read::GzDecoder::new(body)
        .read_to_end(&mut decoded)
        .map_err(|error| {
            GitHubError::Transport(format!("failed to decompress GitHub response: {error}"))
        })?;
    Ok(decoded)
}

fn conditional_headers(validator: Option<&HttpCacheValidator>) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();

    if let Some(etag) = validator.and_then(|validator| validator.etag.as_deref()) {
        headers.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_str(etag)
                .map_err(|error| GitHubError::Transport(error.to_string()))?,
        );
    }
    if let Some(last_modified) = validator.and_then(|validator| validator.last_modified.as_deref())
    {
        headers.insert(
            header::IF_MODIFIED_SINCE,
            HeaderValue::from_str(last_modified)
                .map_err(|error| GitHubError::Transport(error.to_string()))?,
        );
    }

    Ok(headers)
}

fn path_with_query(path: &str, query: &[(&str, &str)]) -> String {
    if query.is_empty() {
        return path.to_string();
    }

    let mut encoded = form_urlencoded::Serializer::new(String::new());
    for (key, value) in query {
        encoded.append_pair(key, value);
    }

    let separator = if path.contains('?') { '&' } else { '?' };
    format!("{path}{separator}{}", encoded.finish())
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
        sync::Mutex,
        thread,
    };

    use serde_json::json;

    use super::*;

    type CannedResponse = (u16, &'static str);

    /// Answers requests on a loopback port with canned responses in order, repeating the last.
    struct LoopbackServer {
        base_uri: String,
        request_lines: Arc<Mutex<Vec<String>>>,
    }

    impl LoopbackServer {
        fn start(status: u16, body: &'static str) -> Self {
            Self::start_with_responses(vec![(status, body)])
        }

        fn start_with_responses(responses: Vec<CannedResponse>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base_uri = format!("http://{}", listener.local_addr().unwrap());
            let request_lines = Arc::new(Mutex::new(Vec::new()));
            let responses = Arc::new(responses);
            thread::spawn({
                let request_lines = request_lines.clone();
                move || {
                    for stream in listener.incoming().flatten() {
                        let request_lines = request_lines.clone();
                        let responses = responses.clone();
                        thread::spawn(move || serve(stream, &responses, &request_lines));
                    }
                }
            });

            Self {
                base_uri,
                request_lines,
            }
        }

        fn transport(&self) -> OctocrabTransport {
            let builder = Octocrab::builder()
                .personal_token("token".to_string())
                .base_uri(self.base_uri.as_str())
                .unwrap();
            OctocrabTransport::with_builder(builder).unwrap()
        }

        fn request_lines(&self) -> Vec<String> {
            self.request_lines.lock().unwrap().clone()
        }
    }

    fn serve(
        mut stream: TcpStream,
        responses: &[CannedResponse],
        request_lines: &Mutex<Vec<String>>,
    ) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        loop {
            let mut request_line = String::new();
            if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
                return;
            }
            let mut content_length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header == "\r\n" {
                    break;
                }
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = value.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; content_length]).unwrap();
            let request_index = {
                let mut request_lines = request_lines.lock().unwrap();
                request_lines.push(request_line.trim_end().to_string());
                request_lines.len() - 1
            };
            let (status, body) = responses[request_index.min(responses.len() - 1)];

            write!(
                stream,
                "HTTP/1.1 {status} Status\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    }

    #[test]
    fn reads_retry_once_after_a_gateway_error_but_not_after_a_client_error() {
        let flaky = LoopbackServer::start_with_responses(vec![
            (502, r#"{"message":"Bad Gateway"}"#),
            (200, r#"{"id":1}"#),
        ]);
        let missing = LoopbackServer::start(404, r#"{"message":"Not Found"}"#);

        let recovered = smol::block_on(flaky.transport().rest_get("/repos/acme/app", &[]));
        let not_found = smol::block_on(missing.transport().rest_get("/repos/acme/gone", &[]));

        assert_eq!(recovered.unwrap(), json!({ "id": 1 }));
        assert_eq!(
            flaky.request_lines(),
            [
                "GET /repos/acme/app HTTP/1.1",
                "GET /repos/acme/app HTTP/1.1"
            ]
        );
        assert!(matches!(
            not_found,
            Err(GitHubError::Http { status: 404, .. })
        ));
        assert_eq!(missing.request_lines(), ["GET /repos/acme/gone HTTP/1.1"]);
    }

    #[test]
    fn failed_mutations_are_sent_once() {
        let server = LoopbackServer::start(502, r#"{"message":"Bad Gateway"}"#);

        let rest = smol::block_on(
            server
                .transport()
                .rest_post("/repos/acme/app/issues/7/comments", json!({})),
        );
        // A second transport, so the pause between mutations does not slow the test down.
        let graphql = smol::block_on(server.transport().graphql(
            "mutation HarborAddReaction($input: AddReactionInput!) { addReaction(input: $input) { reaction { id } } }",
            json!({ "input": {} }),
        ));

        assert!(matches!(rest, Err(GitHubError::Http { status: 502, .. })));
        assert!(matches!(
            graphql,
            Err(GitHubError::Http { status: 502, .. })
        ));
        assert_eq!(
            server.request_lines(),
            [
                "POST /repos/acme/app/issues/7/comments HTTP/1.1",
                "POST /graphql HTTP/1.1"
            ]
        );
    }

    #[test]
    fn graphql_errors_fail_mutations_and_keep_partial_query_data() {
        let body = r#"{"data":{"nodes":[null]},"errors":[{"type":"NOT_FOUND","path":["nodes",0],"message":"Could not resolve to a node"}]}"#;
        let server = LoopbackServer::start(200, body);
        let transport = server.transport();

        let mutation = smol::block_on(transport.graphql(
            "mutation HarborResolveReviewThread($input: ResolveReviewThreadInput!) { resolveReviewThread(input: $input) { thread { id } } }",
            json!({ "input": {} }),
        ));
        let query = smol::block_on(transport.graphql(
            "query HarborPullRequestEnrichment($ids: [ID!]!) { nodes(ids: $ids) { id } }",
            json!({ "ids": ["PR_1"] }),
        ));

        match mutation {
            Err(GitHubError::Http { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "Could not resolve to a node");
            }
            other => panic!("expected the mutation to fail, got {other:?}"),
        }
        assert_eq!(query.unwrap()["data"], json!({ "nodes": [null] }));
    }

    #[test]
    fn graphql_queries_fail_when_a_root_field_did_not_load() {
        let server = LoopbackServer::start(
            200,
            r#"{"data":{"repository":null,"rateLimit":{"cost":1,"remaining":4999,"limit":5000,"used":1}},"errors":[{"type":"NOT_FOUND","path":["repository"],"message":"Could not resolve to a Repository"}]}"#,
        );

        let query = smol::block_on(server.transport().graphql(
            "query HarborPullRequestReviewThreads($owner: String!) { repository(owner: $owner, name: \"app\") { id } rateLimit { cost } }",
            json!({ "owner": "acme" }),
        ));

        match query {
            Err(GitHubError::Http { status, message }) => {
                assert_eq!(status, 200);
                assert_eq!(message, "Could not resolve to a Repository");
            }
            other => panic!("expected the query to fail, got {other:?}"),
        }
    }

    #[test]
    fn appends_encoded_query_to_path() {
        assert_eq!(path_with_query("/user", &[]), "/user");
        assert_eq!(
            path_with_query(
                "/search",
                &[("q", "is:pr label:\"needs review\""), ("page", "2")]
            ),
            "/search?q=is%3Apr+label%3A%22needs+review%22&page=2"
        );
        assert_eq!(
            path_with_query("/pulls?state=open", &[("page", "2")]),
            "/pulls?state=open&page=2"
        );
    }

    #[test]
    fn decodes_gzipped_bodies_and_passes_others_through() {
        let body = br#"{"id":1}"#;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(body).unwrap();
        let gzipped = encoder.finish().unwrap();
        let mut gzip_headers = HeaderMap::new();
        gzip_headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));

        assert_eq!(decoded_body(&gzip_headers, &gzipped).unwrap(), body);
        assert_eq!(decoded_body(&HeaderMap::new(), body).unwrap(), body);
        assert!(decoded_body(&gzip_headers, body).is_err());
    }

    #[test]
    fn builds_conditional_headers_from_validator() {
        assert!(conditional_headers(None).unwrap().is_empty());

        let validator = HttpCacheValidator {
            etag: Some("\"abc\"".to_string()),
            last_modified: Some("Wed, 01 May 2026 10:00:00 GMT".to_string()),
        };
        let headers = conditional_headers(Some(&validator)).unwrap();
        assert_eq!(headers[header::IF_NONE_MATCH], "\"abc\"");
        assert_eq!(
            headers[header::IF_MODIFIED_SINCE],
            "Wed, 01 May 2026 10:00:00 GMT"
        );

        let invalid = HttpCacheValidator {
            etag: Some("line\nbreak".to_string()),
            last_modified: None,
        };
        assert!(matches!(
            conditional_headers(Some(&invalid)),
            Err(GitHubError::Transport(_))
        ));
    }
}
