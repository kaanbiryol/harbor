use harbor_domain::{
    CheckRun, DiffFile, PullRequest, PullRequestComment, PullRequestRef, PullRequestReview,
    ReviewThread, WorkflowRun,
};
use harbor_github::{PullRequestCiSource, PullRequestContentSource, Result};
use harbor_storage::{PullRequestDetailSection, SqliteStore, StorageError, detail_target_key};

#[derive(Clone, Debug, Default)]
pub struct CachedPullRequestDetail {
    pub metadata: Option<PullRequest>,
    pub files: Option<Vec<DiffFile>>,
    pub check_runs: Option<Vec<CheckRun>>,
    pub workflow_runs: Option<Vec<WorkflowRun>>,
    pub review_data: Option<(
        Vec<PullRequestReview>,
        Vec<PullRequestComment>,
        Vec<ReviewThread>,
    )>,
}

pub async fn load_cached_pull_request_detail(
    store: &SqliteStore,
    pull_request: &PullRequestRef,
    head_sha: &str,
) -> harbor_storage::Result<CachedPullRequestDetail> {
    Ok(CachedPullRequestDetail {
        metadata: store
            .load_pull_request_metadata(pull_request, head_sha)
            .await?,
        files: store
            .load_pull_request_files(pull_request, head_sha)
            .await?,
        check_runs: store
            .load_pull_request_check_runs(pull_request, head_sha)
            .await?,
        workflow_runs: store
            .load_pull_request_workflow_runs(pull_request, head_sha)
            .await?,
        review_data: store
            .load_pull_request_reviews(pull_request, head_sha)
            .await?,
    })
}

pub struct PullRequestDetailRefresh<T> {
    pub result: Result<T>,
    pub cache_error: Option<StorageError>,
}

async fn cache_detail_refresh<T>(
    store: Option<&SqliteStore>,
    pull_request: &PullRequestRef,
    section: PullRequestDetailSection,
    result: &Result<T>,
    save: impl AsyncFnOnce(&SqliteStore, &T) -> harbor_storage::Result<()>,
) -> Option<StorageError> {
    let store = store?;
    match result {
        Ok(value) => save(store, value).await.err(),
        Err(error) => store
            .record_sync_failure(
                &detail_target_key(pull_request, section),
                &error.to_string(),
            )
            .await
            .err(),
    }
}

pub async fn refresh_pull_request_metadata<S>(
    source: &S,
    store: Option<&SqliteStore>,
    pull_request: &PullRequestRef,
) -> PullRequestDetailRefresh<PullRequest>
where
    S: PullRequestContentSource + ?Sized,
{
    let result = source.get_pull_request(pull_request).await;
    let cache_error = cache_detail_refresh(
        store,
        pull_request,
        PullRequestDetailSection::Metadata,
        &result,
        async |store, pull_request| store.save_pull_request_metadata(pull_request).await,
    )
    .await;

    PullRequestDetailRefresh {
        result,
        cache_error,
    }
}

pub async fn refresh_pull_request_files<S>(
    source: &S,
    store: Option<&SqliteStore>,
    pull_request: &PullRequestRef,
    head_sha: &str,
) -> PullRequestDetailRefresh<Vec<DiffFile>>
where
    S: PullRequestContentSource + ?Sized,
{
    let result = source.list_pull_request_files(pull_request).await;
    let cache_error = cache_detail_refresh(
        store,
        pull_request,
        PullRequestDetailSection::Files,
        &result,
        async |store, files| {
            store
                .save_pull_request_files(pull_request, head_sha, files)
                .await
        },
    )
    .await;

    PullRequestDetailRefresh {
        result,
        cache_error,
    }
}

pub async fn refresh_pull_request_check_runs<S>(
    source: &S,
    store: Option<&SqliteStore>,
    pull_request: &PullRequestRef,
    head_sha: &str,
) -> PullRequestDetailRefresh<Vec<CheckRun>>
where
    S: PullRequestCiSource + ?Sized,
{
    let result = if head_sha.is_empty() {
        Ok(Vec::new())
    } else {
        source.list_check_runs(&pull_request.repo, head_sha).await
    };
    let cache_error = cache_detail_refresh(
        store,
        pull_request,
        PullRequestDetailSection::CheckRuns,
        &result,
        async |store, check_runs| {
            store
                .save_pull_request_check_runs(pull_request, head_sha, check_runs)
                .await
        },
    )
    .await;

    PullRequestDetailRefresh {
        result,
        cache_error,
    }
}

pub async fn refresh_pull_request_workflow_runs<S>(
    source: &S,
    store: Option<&SqliteStore>,
    pull_request: &PullRequestRef,
    head_sha: &str,
) -> PullRequestDetailRefresh<Vec<WorkflowRun>>
where
    S: PullRequestCiSource + ?Sized,
{
    let result = if head_sha.is_empty() {
        Ok(Vec::new())
    } else {
        source
            .list_workflow_runs_for_head(&pull_request.repo, head_sha)
            .await
    };
    let cache_error = cache_detail_refresh(
        store,
        pull_request,
        PullRequestDetailSection::WorkflowRuns,
        &result,
        async |store, workflow_runs| {
            store
                .save_pull_request_workflow_runs(pull_request, head_sha, workflow_runs)
                .await
        },
    )
    .await;

    PullRequestDetailRefresh {
        result,
        cache_error,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use harbor_domain::RepoId;
    use harbor_github::GitHubError;

    use super::*;
    use crate::test_support::{TemporaryStore, pull_request};

    struct FakeDetailSource {
        pull_request: PullRequest,
        files: Result<Vec<DiffFile>>,
        calls: Mutex<Vec<&'static str>>,
    }

    impl FakeDetailSource {
        fn new(files: Result<Vec<DiffFile>>) -> Self {
            Self {
                pull_request: pull_request(7),
                files,
                calls: Mutex::new(Vec::new()),
            }
        }

        fn record(&self, call: &'static str) {
            self.calls.lock().unwrap().push(call);
        }
    }

    #[async_trait]
    impl PullRequestContentSource for FakeDetailSource {
        async fn get_pull_request(&self, _pull_request: &PullRequestRef) -> Result<PullRequest> {
            self.record("pull_request");
            Ok(self.pull_request.clone())
        }

        async fn list_pull_request_files(
            &self,
            _pull_request: &PullRequestRef,
        ) -> Result<Vec<DiffFile>> {
            self.record("files");
            self.files.clone()
        }

        async fn list_commit_files(
            &self,
            _repository: &RepoId,
            _sha: &str,
        ) -> Result<Vec<DiffFile>> {
            unreachable!("detail refresh does not load commit files")
        }
    }

    #[async_trait]
    impl PullRequestCiSource for FakeDetailSource {
        async fn list_check_runs(
            &self,
            _repository: &RepoId,
            _head_sha: &str,
        ) -> Result<Vec<CheckRun>> {
            self.record("check_runs");
            Ok(Vec::new())
        }

        async fn list_workflow_runs_for_head(
            &self,
            _repository: &RepoId,
            _head_sha: &str,
        ) -> Result<Vec<WorkflowRun>> {
            self.record("workflow_runs");
            Ok(Vec::new())
        }
    }

    #[test]
    fn metadata_refresh_caches_the_pull_request() {
        futures_lite::future::block_on(async {
            let temporary = TemporaryStore::new("detail-metadata").await;
            let store = &temporary.store;
            let repository = RepoId::new("acme", "app");
            let source = FakeDetailSource::new(Ok(Vec::new()));

            let refresh =
                refresh_pull_request_metadata(&source, Some(store), &repository.pull_request(7))
                    .await;

            assert_eq!(refresh.result.unwrap(), source.pull_request);
            assert!(refresh.cache_error.is_none());
            let cached =
                load_cached_pull_request_detail(store, &repository.pull_request(7), "abc123")
                    .await
                    .unwrap();
            assert_eq!(cached.metadata, Some(source.pull_request));
        });
    }

    #[test]
    fn failed_files_refresh_marks_the_section_stale() {
        futures_lite::future::block_on(async {
            let temporary = TemporaryStore::new("detail-files-failure").await;
            let store = &temporary.store;
            let repository = RepoId::new("acme", "app");
            let source = FakeDetailSource::new(Err(GitHubError::Transport("offline".into())));

            let refresh = refresh_pull_request_files(
                &source,
                Some(store),
                &repository.pull_request(7),
                "abc123",
            )
            .await;

            assert!(refresh.result.is_err());
            assert!(refresh.cache_error.is_none());
            let state = store
                .sync_target_state(&detail_target_key(
                    &repository.pull_request(7),
                    PullRequestDetailSection::Files,
                ))
                .await
                .unwrap()
                .unwrap();
            assert!(state.stale);
            assert!(
                state
                    .last_error
                    .is_some_and(|error| error.contains("offline"))
            );
            let cached =
                load_cached_pull_request_detail(store, &repository.pull_request(7), "abc123")
                    .await
                    .unwrap();
            assert_eq!(cached.files, None);
        });
    }

    #[test]
    fn ci_refresh_without_head_sha_skips_the_requests() {
        futures_lite::future::block_on(async {
            let repository = RepoId::new("acme", "app");
            let source = FakeDetailSource::new(Ok(Vec::new()));

            let check_runs =
                refresh_pull_request_check_runs(&source, None, &repository.pull_request(7), "")
                    .await;
            let workflow_runs =
                refresh_pull_request_workflow_runs(&source, None, &repository.pull_request(7), "")
                    .await;

            assert_eq!(check_runs.result.unwrap(), Vec::new());
            assert_eq!(workflow_runs.result.unwrap(), Vec::new());
            assert!(source.calls.lock().unwrap().is_empty());
        });
    }
}
