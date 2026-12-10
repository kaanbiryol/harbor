use harbor_domain::{PullRequest, RepoId};
use harbor_github::{ConditionalFetch, GitHubError, HttpCacheValidator, PullRequestPageCursor};
use harbor_storage::AccountCache;

use super::{
    PULL_REQUEST_INBOX_PAGE_SIZE, PullRequestInboxMode, PullRequestInboxPageInfo,
    PullRequestInboxRefresh, PullRequestInboxSource,
    enrichment::{
        apply_pull_request_enrichments, merge_light_pull_request_rows,
        pull_request_enrichment_node_ids,
    },
    http_cache::{
        github_validator_from_storage, http_validator_key, storage_validator_from_github,
    },
};

pub(super) async fn refresh_light_pull_request_inbox<S>(
    source: &S,
    store: Option<&AccountCache>,
    repository: &RepoId,
    mode: PullRequestInboxMode,
    page_cursor: Option<PullRequestPageCursor>,
    previous_pull_requests: &[PullRequest],
) -> std::result::Result<PullRequestInboxRefresh, GitHubError>
where
    S: PullRequestInboxSource + ?Sized,
{
    let is_first_page = page_cursor.is_none();
    let validator_key = http_validator_key(repository, mode);
    let validator = if is_first_page && !previous_pull_requests.is_empty() {
        match store {
            Some(store) => match store.load_http_cache_validator(&validator_key).await {
                Ok(validator) => validator.map(github_validator_from_storage),
                Err(error) => {
                    tracing::warn!(
                        repository = %repository.full_name(),
                        mode = mode.key(),
                        %error,
                        "failed to load inbox http cache validator, fetching without it"
                    );
                    None
                }
            },
            None => None,
        }
    } else {
        None
    };

    let fetch = source
        .list_repository_pull_requests_light_page(
            repository,
            mode.list_filter(),
            page_cursor,
            PULL_REQUEST_INBOX_PAGE_SIZE,
            validator,
        )
        .await?;

    let (page, validator) = match fetch {
        ConditionalFetch::NotModified { validator } => {
            if let (Some(store), Some(validator)) = (store, validator) {
                save_validator(store, repository, mode, &validator_key, validator).await;
            }
            return Ok(PullRequestInboxRefresh::NotModified);
        }
        ConditionalFetch::Modified { value, validator } => (value, validator),
    };

    let page_info = PullRequestInboxPageInfo::from_page(&page);
    let mut pull_requests = page.pull_requests;

    merge_light_pull_request_rows(previous_pull_requests, &mut pull_requests);

    let node_ids = pull_request_enrichment_node_ids(&pull_requests);
    let enrichment_error = if node_ids.is_empty() {
        None
    } else {
        tracing::info!(
            repository = %repository.full_name(),
            mode = mode.key(),
            pull_request_count = node_ids.len(),
            "github graphql source: pull request row enrichment"
        );
        match source.enrich_pull_requests_by_node_ids(&node_ids).await {
            Ok(enrichments) => {
                apply_pull_request_enrichments(&mut pull_requests, enrichments);
                None
            }
            Err(error) => Some(error.to_string()),
        }
    };

    // Saved last: a refresh dropped before its rows are shown must not leave a validator that
    // makes the next refresh report the old rows as unchanged.
    if is_first_page && let (Some(store), Some(validator)) = (store, validator) {
        save_validator(store, repository, mode, &validator_key, validator).await;
    }

    Ok(PullRequestInboxRefresh::Modified {
        pull_requests,
        page_info,
        enrichment_error,
    })
}

async fn save_validator(
    store: &AccountCache,
    repository: &RepoId,
    mode: PullRequestInboxMode,
    validator_key: &str,
    validator: HttpCacheValidator,
) {
    if let Err(error) = store
        .save_http_cache_validator(validator_key, &storage_validator_from_github(validator))
        .await
    {
        tracing::warn!(
            repository = %repository.full_name(),
            mode = mode.key(),
            %error,
            "failed to save inbox http cache validator"
        );
    }
}
