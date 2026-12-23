use std::sync::Mutex;

use async_trait::async_trait;
use harbor_domain::{PullRequestEnrichment, ReviewDecision};
use harbor_github::{ConditionalFetch, HttpCacheValidator, Result};
use harbor_storage::StoredHttpCacheValidator;

use super::*;
use crate::test_support::{TemporaryStore, pull_request};

const CLOSED_VALIDATOR_KEY: &str = "rest-inbox:acme/app:closed";

#[derive(Debug, PartialEq)]
enum Call {
    Sections,
    Page(PullRequestListFilter),
    Search(PullRequestListFilter, String),
    LightPage(Option<HttpCacheValidator>),
    Enrich(Vec<String>),
}

#[derive(Default)]
struct FakeInboxSource {
    page: PullRequestPage,
    sections: OpenPullRequestSections,
    light_page: Option<ConditionalFetch<PullRequestPage>>,
    enrichments: Vec<PullRequestEnrichment>,
    enrichment_error: Option<GitHubError>,
    enrichment_never_finishes: bool,
    calls: Mutex<Vec<Call>>,
}

impl FakeInboxSource {
    fn record(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
    }

    fn calls(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    fn enrichment_started(&self) -> bool {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| matches!(call, Call::Enrich(_)))
    }
}

#[async_trait]
impl PullRequestInboxSource for FakeInboxSource {
    async fn list_repository_pull_request_page(
        &self,
        _repository: &RepoId,
        filter: PullRequestListFilter,
        _cursor: Option<PullRequestPageCursor>,
        _page_size: usize,
    ) -> Result<PullRequestPage> {
        self.record(Call::Page(filter));
        Ok(self.page.clone())
    }

    async fn search_repository_pull_request_page(
        &self,
        _repository: &RepoId,
        filter: PullRequestListFilter,
        query: &str,
        _cursor: Option<PullRequestPageCursor>,
        _page_size: usize,
    ) -> Result<PullRequestPage> {
        self.record(Call::Search(filter, query.to_string()));
        Ok(self.page.clone())
    }

    async fn count_repository_pull_requests(
        &self,
        _repository: &RepoId,
        _filter: PullRequestListFilter,
    ) -> Result<usize> {
        unreachable!("inbox refresh does not count pull requests")
    }

    async fn list_open_pull_request_sections(
        &self,
        _repository: &RepoId,
        _sections: InboxSections,
        _filter_query: &str,
        _page_size: usize,
    ) -> Result<OpenPullRequestSections> {
        self.record(Call::Sections);
        Ok(self.sections.clone())
    }

    async fn list_repository_pull_requests_light_page(
        &self,
        _repository: &RepoId,
        _filter: PullRequestListFilter,
        _cursor: Option<PullRequestPageCursor>,
        _page_size: usize,
        validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<PullRequestPage>> {
        self.record(Call::LightPage(validator));
        self.light_page
            .clone()
            .ok_or_else(|| GitHubError::Transport("no light page configured".into()))
    }

    async fn enrich_pull_requests_by_node_ids(
        &self,
        node_ids: &[String],
    ) -> Result<Vec<PullRequestEnrichment>> {
        self.record(Call::Enrich(node_ids.to_vec()));
        if self.enrichment_never_finishes {
            futures_lite::future::pending::<()>().await;
        }
        match &self.enrichment_error {
            Some(error) => Err(error.clone()),
            None => Ok(self.enrichments.clone()),
        }
    }

    async fn list_pull_requests_by_node_ids(&self, _: &[String]) -> Result<Vec<PullRequest>> {
        unreachable!("inbox refresh does not list pull requests by node id")
    }

    async fn list_viewer_pull_requests(&self) -> Result<harbor_github::ViewerPullRequests> {
        unreachable!("inbox refresh does not list the viewer's pull requests")
    }

    async fn list_involved_pull_requests(&self) -> Result<Vec<PullRequest>> {
        unreachable!("inbox refresh does not list involved pull requests")
    }

    async fn count_review_requests(&self) -> Result<usize> {
        unreachable!("inbox refresh does not count review requests")
    }
}

fn request(repository: &RepoId, mode: PullRequestInboxMode) -> PullRequestInboxRefreshRequest<'_> {
    PullRequestInboxRefreshRequest {
        store: None,
        repository,
        mode,
        sections: InboxSections::default(),
        filter_query: "",
        page_cursor: None,
        previous_pull_requests: &[],
    }
}

fn page(numbers: &[u64]) -> PullRequestPage {
    PullRequestPage {
        pull_requests: numbers.iter().copied().map(pull_request).collect(),
        total_count: Some(numbers.len()),
        next_cursor: None,
    }
}

fn validator(etag: &str) -> HttpCacheValidator {
    HttpCacheValidator {
        etag: Some(etag.to_string()),
        last_modified: None,
    }
}

fn stored_validator(etag: &str) -> StoredHttpCacheValidator {
    StoredHttpCacheValidator {
        etag: Some(etag.to_string()),
        last_modified: None,
    }
}

fn modified(refresh: PullRequestInboxRefresh) -> (Vec<PullRequest>, Option<String>) {
    let PullRequestInboxRefresh::Modified {
        pull_requests,
        enrichment_error,
        ..
    } = refresh
    else {
        panic!("expected a modified inbox refresh");
    };
    (pull_requests, enrichment_error)
}

#[test]
fn open_inbox_with_every_section_loads_sections_in_one_request() {
    futures_lite::future::block_on(async {
        let repository = RepoId::new("acme", "app");
        let source = FakeInboxSource {
            sections: OpenPullRequestSections {
                authored: page(&[7]),
                ..Default::default()
            },
            ..Default::default()
        };

        let refresh =
            refresh_pull_request_inbox(&source, request(&repository, PullRequestInboxMode::Open))
                .await
                .unwrap();

        let PullRequestInboxRefresh::Open(sections) = refresh else {
            panic!("expected open sections");
        };
        assert_eq!(sections, source.sections);
        assert_eq!(source.calls(), [Call::Sections]);
    });
}

#[test]
fn single_open_section_loads_only_its_filtered_page() {
    futures_lite::future::block_on(async {
        let repository = RepoId::new("acme", "app");
        let source = FakeInboxSource {
            page: page(&[7]),
            ..Default::default()
        };

        let refresh = refresh_pull_request_inbox(
            &source,
            PullRequestInboxRefreshRequest {
                sections: InboxSections {
                    review_requests: true,
                    authored: false,
                    others: false,
                },
                ..request(&repository, PullRequestInboxMode::Open)
            },
        )
        .await
        .unwrap();

        let PullRequestInboxRefresh::Open(sections) = refresh else {
            panic!("expected open sections");
        };
        assert_eq!(sections.review_requested, source.page);
        assert_eq!(sections.authored, PullRequestPage::default());
        assert_eq!(
            source.calls(),
            [Call::Page(PullRequestListFilter::NeedsReview)]
        );
    });
}

#[test]
fn filter_query_searches_instead_of_the_light_refresh() {
    futures_lite::future::block_on(async {
        let repository = RepoId::new("acme", "app");
        let source = FakeInboxSource {
            page: page(&[7, 8]),
            ..Default::default()
        };

        let refresh = refresh_pull_request_inbox(
            &source,
            PullRequestInboxRefreshRequest {
                filter_query: "bug",
                ..request(&repository, PullRequestInboxMode::Closed)
            },
        )
        .await
        .unwrap();

        let (pull_requests, enrichment_error) = modified(refresh);
        assert_eq!(pull_requests, source.page.pull_requests);
        assert_eq!(enrichment_error, None);
        assert_eq!(
            source.calls(),
            [Call::Search(
                PullRequestListFilter::Closed,
                "bug".to_string()
            )]
        );
    });
}

#[test]
fn light_refresh_sends_the_stored_validator_and_saves_the_not_modified_one() {
    futures_lite::future::block_on(async {
        let temporary = TemporaryStore::new("light-not-modified").await;
        let store = &temporary.store;
        store
            .save_http_cache_validator(CLOSED_VALIDATOR_KEY, &stored_validator("old"))
            .await
            .unwrap();
        let repository = RepoId::new("acme", "app");
        let previous = [pull_request(7)];
        let source = FakeInboxSource {
            light_page: Some(ConditionalFetch::NotModified {
                validator: Some(validator("new")),
            }),
            ..Default::default()
        };

        let refresh = refresh_pull_request_inbox(
            &source,
            PullRequestInboxRefreshRequest {
                store: Some(store),
                previous_pull_requests: &previous,
                ..request(&repository, PullRequestInboxMode::Closed)
            },
        )
        .await
        .unwrap();

        assert!(matches!(refresh, PullRequestInboxRefresh::NotModified));
        assert_eq!(source.calls(), [Call::LightPage(Some(validator("old")))]);
        assert_eq!(
            store
                .load_http_cache_validator(CLOSED_VALIDATOR_KEY)
                .await
                .unwrap(),
            Some(stored_validator("new"))
        );
    });
}

#[test]
fn light_refresh_saves_the_first_page_validator_and_applies_enrichment() {
    futures_lite::future::block_on(async {
        let temporary = TemporaryStore::new("light-modified").await;
        let store = &temporary.store;
        let repository = RepoId::new("acme", "app");
        let source = FakeInboxSource {
            light_page: Some(ConditionalFetch::Modified {
                value: page(&[7]),
                validator: Some(validator("first")),
            }),
            enrichments: vec![PullRequestEnrichment {
                node_id: "pr-7".to_string(),
                review_decision: Some(ReviewDecision::Approved),
                merge_state: None,
                checks_summary: Default::default(),
                merge_capabilities: Default::default(),
            }],
            ..Default::default()
        };

        let refresh = refresh_pull_request_inbox(
            &source,
            PullRequestInboxRefreshRequest {
                store: Some(store),
                ..request(&repository, PullRequestInboxMode::Closed)
            },
        )
        .await
        .unwrap();

        let (pull_requests, enrichment_error) = modified(refresh);
        assert_eq!(enrichment_error, None);
        assert_eq!(
            pull_requests[0].review_decision,
            Some(ReviewDecision::Approved)
        );
        assert_eq!(
            source.calls(),
            [
                Call::LightPage(None),
                Call::Enrich(vec!["pr-7".to_string()])
            ]
        );
        assert_eq!(
            store
                .load_http_cache_validator(CLOSED_VALIDATOR_KEY)
                .await
                .unwrap(),
            Some(stored_validator("first"))
        );
    });
}

#[test]
fn light_refresh_dropped_before_its_rows_are_ready_saves_no_validator() {
    futures_lite::future::block_on(async {
        let temporary = TemporaryStore::new("light-dropped").await;
        let store = &temporary.store;
        let repository = RepoId::new("acme", "app");
        let source = FakeInboxSource {
            light_page: Some(ConditionalFetch::Modified {
                value: page(&[7]),
                validator: Some(validator("first")),
            }),
            enrichment_never_finishes: true,
            ..Default::default()
        };

        let mut refresh = Box::pin(refresh_pull_request_inbox(
            &source,
            PullRequestInboxRefreshRequest {
                store: Some(store),
                ..request(&repository, PullRequestInboxMode::Closed)
            },
        ));
        while !source.enrichment_started() {
            assert!(
                futures_lite::future::poll_once(&mut refresh)
                    .await
                    .is_none()
            );
            futures_lite::future::yield_now().await;
        }
        drop(refresh);

        assert_eq!(
            store
                .load_http_cache_validator(CLOSED_VALIDATOR_KEY)
                .await
                .unwrap(),
            None
        );
    });
}

#[test]
fn light_refresh_keeps_rows_when_enrichment_fails() {
    futures_lite::future::block_on(async {
        let repository = RepoId::new("acme", "app");
        let source = FakeInboxSource {
            light_page: Some(ConditionalFetch::Modified {
                value: page(&[7]),
                validator: None,
            }),
            enrichment_error: Some(GitHubError::Transport("graphql offline".into())),
            ..Default::default()
        };

        let refresh =
            refresh_pull_request_inbox(&source, request(&repository, PullRequestInboxMode::Closed))
                .await
                .unwrap();

        let (pull_requests, enrichment_error) = modified(refresh);
        assert_eq!(pull_requests, page(&[7]).pull_requests);
        assert!(enrichment_error.is_some_and(|error| error.contains("graphql offline")));
    });
}
