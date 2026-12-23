use super::*;

#[async_trait]
impl PullRequestInboxSource for FakeGitHubApi {
    async fn list_repository_pull_request_page(
        &self,
        _repository: &RepoId,
        filter: PullRequestListFilter,
        cursor: Option<PullRequestPageCursor>,
        _page_size: usize,
    ) -> Result<PullRequestPage> {
        self.record_call("list_repository_pull_requests");
        self.pull_request_page_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .push((filter, cursor));
        pop_result(&self.pull_request_pages, "list_repository_pull_requests").await
    }

    async fn search_repository_pull_request_page(
        &self,
        _repository: &RepoId,
        filter: PullRequestListFilter,
        query: &str,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
    ) -> Result<PullRequestPage> {
        self.record_call("search_repository_pull_requests");
        self.pull_request_search_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .push((filter, query.to_string(), cursor, page_size));
        pop_result(
            &self.pull_request_search_pages,
            "search_repository_pull_requests",
        )
        .await
    }

    async fn count_repository_pull_requests(
        &self,
        _repository: &RepoId,
        _filter: PullRequestListFilter,
    ) -> Result<usize> {
        self.respond(&self.pull_request_counts, "count_repository_pull_requests")
            .await
    }

    async fn list_open_pull_request_sections(
        &self,
        _repository: &RepoId,
        visibility: InboxSections,
        filter_query: &str,
        _page_size: usize,
    ) -> Result<OpenPullRequestSections> {
        self.record_call("list_open_pull_request_sections");
        self.open_inbox_requests
            .lock()
            .expect("fake inbox requests mutex")
            .push((visibility, filter_query.to_string()));
        let mut sections = pop_result(
            &self.open_pull_request_sections,
            "list_open_pull_request_sections",
        )
        .await?;
        if !visibility.review_requests {
            sections.review_requested = page_from_pull_requests(Vec::new());
        }
        if !visibility.authored {
            sections.authored = page_from_pull_requests(Vec::new());
        }
        if !visibility.others {
            sections.others = page_from_pull_requests(Vec::new());
        }
        Ok(sections)
    }

    async fn list_repository_pull_requests_light_page(
        &self,
        _repository: &RepoId,
        _filter: PullRequestListFilter,
        cursor: Option<PullRequestPageCursor>,
        page_size: usize,
        validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<PullRequestPage>> {
        self.record_call("list_repository_pull_requests_light");
        self.light_pull_request_requests
            .lock()
            .expect("fake GitHub API request mutex should not be poisoned")
            .push((cursor, page_size, validator.is_some()));
        pop_result(
            &self.light_pull_request_pages,
            "list_repository_pull_requests_light",
        )
        .await
    }

    async fn enrich_pull_requests_by_node_ids(
        &self,
        _node_ids: &[String],
    ) -> Result<Vec<PullRequestEnrichment>> {
        self.respond(
            &self.pull_request_enrichments,
            "enrich_pull_requests_by_node_ids",
        )
        .await
    }

    async fn list_pull_requests_by_node_ids(
        &self,
        _node_ids: &[String],
    ) -> Result<Vec<PullRequest>> {
        self.respond(
            &self.pull_requests_by_node_id,
            "list_pull_requests_by_node_ids",
        )
        .await
    }

    async fn list_viewer_pull_requests(&self) -> Result<ViewerPullRequests> {
        self.respond(&self.viewer_pull_requests, "list_viewer_pull_requests")
            .await
    }

    async fn list_involved_pull_requests(&self) -> Result<Vec<PullRequest>> {
        self.respond(&self.involved_pull_requests, "list_involved_pull_requests")
            .await
    }

    async fn count_review_requests(&self) -> Result<usize> {
        self.respond(&self.review_request_counts, "count_review_requests")
            .await
    }

    // Unqueued checks answer "not modified" so tests that don't care about mentions need no
    // setup and keep their recorded call lists.
}

#[async_trait]
impl GitHubAuthApi for FakeGitHubApi {
    fn latest_rate_limits(&self) -> Vec<GitHubRateLimitStatus> {
        Vec::new()
    }

    fn latest_rate_limit(&self) -> Option<GitHubRateLimitStatus> {
        None
    }

    async fn gh_cli_preflight(&self) -> Result<()> {
        self.respond(&self.gh_cli_preflight_results, "gh_cli_preflight")
            .await
    }

    async fn start_device_sign_in(&self, _client_id: String) -> Result<GitHubDeviceSignIn> {
        self.respond(&self.device_sign_ins, "start_device_sign_in")
            .await
    }

    fn configure_token(&self, _token: String) -> Result<()> {
        self.record_call("configure_token");
        self.signed_out.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn configure_gh_cli(&self) -> Result<()> {
        self.record_call("configure_gh_cli");
        self.signed_out.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn clear_auth(&self) -> Result<()> {
        self.record_call("clear_auth");
        self.signed_out.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn has_auth(&self) -> bool {
        !self.signed_out.load(Ordering::Relaxed)
    }
}

#[async_trait]
impl GitHubRepositoryApi for FakeGitHubApi {
    async fn list_repositories(&self) -> Result<RepositoryList> {
        self.respond(&self.repositories, "list_repositories").await
    }

    async fn get_repository(&self, _repository: &RepoId) -> Result<RepoId> {
        self.respond(&self.repository_lookups, "get_repository")
            .await
    }

    async fn list_pull_request_metadata_options(
        &self,
        _repository: &RepoId,
    ) -> Result<PullRequestMetadataOptions> {
        self.respond(&self.metadata_options, "list_pull_request_metadata_options")
            .await
    }

    async fn current_user(&self) -> Result<String> {
        self.respond(&self.current_user, "current_user").await
    }
}

#[async_trait]
impl GitHubNotificationApi for FakeGitHubApi {
    async fn list_notifications(
        &self,
        _validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<Vec<NotificationThread>>> {
        let queued = !self
            .notification_threads
            .lock()
            .expect("fake notification queue")
            .is_empty();
        if !queued {
            return Ok(ConditionalFetch::NotModified { validator: None });
        }
        self.respond(&self.notification_threads, "list_notifications")
            .await
    }

    async fn update_notification_thread(
        &self,
        thread_id: &str,
        action: NotificationThreadAction,
    ) -> Result<()> {
        self.record_call(&format!(
            "update_notification_thread:{thread_id}:{action:?}"
        ));
        Ok(())
    }

    async fn mark_all_notifications_read(
        &self,
        last_read_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<()> {
        self.record_call(&format!(
            "mark_all_notifications_read:{}",
            last_read_at.to_rfc3339()
        ));
        Ok(())
    }
}
