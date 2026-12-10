use std::collections::VecDeque;

use futures::future::join_all;
use harbor_domain::{
    PullRequestComment, PullRequestRef, PullRequestReview, ReactionContent, ReviewCommentId,
    ReviewCommentRange, ReviewSide, ReviewThread, ReviewThreadId,
};
use serde_json::{Map, Value, json};

use crate::{GitHubError, GitHubTransport, Result, dto};

use super::{
    GitHubClient, SubmitPullRequestReviewEvent,
    queries::{
        ADD_PULL_REQUEST_REVIEW_MUTATION, ADD_PULL_REQUEST_REVIEW_THREAD_MUTATION,
        ADD_PULL_REQUEST_REVIEW_THREAD_REPLY_MUTATION, ADD_REACTION_MUTATION,
        DELETE_REVIEW_COMMENT_MUTATION, REMOVE_REACTION_MUTATION, RESOLVE_REVIEW_THREAD_MUTATION,
        REVIEW_THREADS_QUERY, SUBMIT_PULL_REQUEST_REVIEW_MUTATION,
        UNRESOLVE_REVIEW_THREAD_MUTATION, UPDATE_REVIEW_COMMENT_MUTATION,
        review_thread_comments_query,
    },
};

const REVIEW_THREAD_COMMENT_CONCURRENT_REQUESTS: usize = 8;
const REVIEW_THREADS_PER_COMMENT_REQUEST: usize = 8;
// Every thread with a reply needs another comment page, since the first page carries only its
// opening comment. Threads share requests, and the budget counts requests, so it covers about
// 500 threads with replies.
pub(super) const REVIEW_THREAD_COMMENT_EXTRA_PAGE_LIMIT: usize = 64;
pub(super) const REVIEW_THREAD_PAGE_LIMIT: usize = 20;
// GitHub answers in about 3s for 100 threads but 1s for 5, so larger pages finish a big pull
// request in far fewer sequential round trips.
const REVIEW_THREAD_PAGE_SIZE: usize = 100;
const REVIEW_THREAD_INITIAL_COMMENT_PAGE_SIZE: usize = 1;
const REVIEW_THREAD_COMMENT_PAGE_SIZE: usize = 50;

impl<T> GitHubClient<T>
where
    T: GitHubTransport,
{
    pub async fn list_pull_request_reviews(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestReview>> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/reviews",
            repository.owner, repository.name
        );
        self.rest_get_pages(&path, &[], usize::MAX, dto::pull_request_reviews_from_value)
            .await
    }

    pub async fn pull_request_review_comment_count(
        &self,
        pull_request: &PullRequestRef,
        review_id: &str,
    ) -> Result<usize> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/reviews/{review_id}/comments",
            repository.owner, repository.name
        );
        let comments = self
            .rest_get_pages(&path, &[], usize::MAX, |response| match response {
                Value::Array(comments) => Ok(comments),
                _ => Err(GitHubError::Mapping(
                    "pull request review comments response was not an array".to_string(),
                )),
            })
            .await?;

        Ok(comments.len())
    }

    pub async fn list_pull_request_comments(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PullRequestComment>> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/issues/{number}/comments",
            repository.owner, repository.name
        );
        self.rest_get_pages(
            &path,
            &[],
            usize::MAX,
            dto::pull_request_comments_from_value,
        )
        .await
    }

    pub async fn create_pull_request_comment(
        &self,
        pull_request: &PullRequestRef,
        body: &str,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/issues/{number}/comments",
            repository.owner, repository.name
        );
        self.transport
            .rest_post(&path, json!({ "body": body }))
            .await?;

        Ok(())
    }

    /// Loads every review thread. `on_page` receives the threads loaded so far after each
    /// page except the last, so a large pull request can show its first threads early.
    pub async fn list_review_threads(
        &self,
        pull_request: &PullRequestRef,
        on_page: &(dyn Fn(&[ReviewThread]) + Sync),
    ) -> Result<Vec<ReviewThread>> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let mut threads = Vec::new();
        let mut after = None;
        let mut comment_requests_made = 0;
        let mut thread_pages_loaded = 0;

        loop {
            if thread_pages_loaded >= REVIEW_THREAD_PAGE_LIMIT {
                return Err(GitHubError::RequestBudget(format!(
                    "stopped loading review threads after {REVIEW_THREAD_PAGE_LIMIT} pages"
                )));
            }
            thread_pages_loaded += 1;

            let response = self
                .transport
                .graphql(
                    REVIEW_THREADS_QUERY,
                    json!({
                        "owner": repository.owner,
                        "repo": repository.name,
                        "number": number,
                        "after": after,
                        "threadPageSize": REVIEW_THREAD_PAGE_SIZE,
                        "commentPageSize": REVIEW_THREAD_INITIAL_COMMENT_PAGE_SIZE,
                    }),
                )
                .await?;
            let page = dto::review_threads_page_from_graphql_value(response)?;
            threads.extend(page.threads);
            self.append_review_thread_comment_pages(
                &mut threads,
                page.comment_cursors,
                &mut comment_requests_made,
            )
            .await?;

            if !page.has_next_page {
                break;
            }
            on_page(&threads);

            after = Some(page.end_cursor.ok_or_else(|| {
                GitHubError::Mapping("review threads page was missing an end cursor".to_string())
            })?);
        }

        Ok(threads)
    }

    async fn append_review_thread_comment_pages(
        &self,
        threads: &mut [ReviewThread],
        cursors: Vec<dto::ReviewThreadCommentCursor>,
        requests_made: &mut usize,
    ) -> Result<()> {
        let mut pending = VecDeque::from(cursors);

        while !pending.is_empty() {
            let remaining_budget =
                REVIEW_THREAD_COMMENT_EXTRA_PAGE_LIMIT.saturating_sub(*requests_made);
            if remaining_budget == 0 {
                tracing::warn!(
                    pending_comment_pages = pending.len(),
                    comment_requests = *requests_made,
                    "stopped paginating review thread comments; rendering partial review threads"
                );
                return Ok(());
            }

            let request_count = pending
                .len()
                .div_ceil(REVIEW_THREADS_PER_COMMENT_REQUEST)
                .min(REVIEW_THREAD_COMMENT_CONCURRENT_REQUESTS)
                .min(remaining_budget);
            let batch_size = pending
                .len()
                .min(request_count * REVIEW_THREADS_PER_COMMENT_REQUEST);
            let batch = pending.drain(..batch_size).collect::<Vec<_>>();
            *requests_made += request_count;
            let pages = join_all(
                batch
                    .chunks(REVIEW_THREADS_PER_COMMENT_REQUEST)
                    .map(|cursors| self.review_thread_comment_pages(cursors)),
            )
            .await
            .into_iter()
            .collect::<Result<Vec<_>>>()?;

            for (mut cursor, page) in batch.into_iter().zip(pages.into_iter().flatten()) {
                let thread = threads
                    .iter_mut()
                    .find(|thread| thread.id == cursor.thread_id)
                    .ok_or_else(|| {
                        GitHubError::Mapping(format!(
                            "review thread {} was missing from its GraphQL page",
                            cursor.thread_id
                        ))
                    })?;
                thread.comments.extend(page.comments);
                thread.comments_complete = !page.has_next_page;

                if page.has_next_page {
                    cursor.after = Some(page.end_cursor.ok_or_else(|| {
                        GitHubError::Mapping(
                            "review thread comments page was missing an end cursor".into(),
                        )
                    })?);
                    pending.push_back(cursor);
                }
            }
        }

        Ok(())
    }

    /// The next comment page of each thread in `cursors`, in the same order.
    async fn review_thread_comment_pages(
        &self,
        cursors: &[dto::ReviewThreadCommentCursor],
    ) -> Result<Vec<dto::ReviewThreadCommentsPage>> {
        let mut variables = Map::new();
        variables.insert(
            "commentPageSize".to_string(),
            json!(REVIEW_THREAD_COMMENT_PAGE_SIZE),
        );
        for (index, cursor) in cursors.iter().enumerate() {
            let after = cursor.after.as_deref().ok_or_else(|| {
                GitHubError::Mapping("review thread comments page was missing an end cursor".into())
            })?;
            variables.insert(format!("thread{index}"), json!(cursor.thread_id));
            variables.insert(format!("after{index}"), json!(after));
        }
        let mut response = self
            .transport
            .graphql(
                &review_thread_comments_query(cursors.len()),
                Value::Object(variables),
            )
            .await?;

        cursors
            .iter()
            .enumerate()
            .map(|(index, cursor)| {
                // Each alias holds what a query for that thread alone returns as its `node`.
                let node = response
                    .pointer_mut(&format!("/data/thread{index}"))
                    .map(Value::take)
                    .unwrap_or(Value::Null);
                dto::review_thread_comments_page_from_graphql_value(
                    json!({ "data": { "node": node } }),
                    cursor,
                )
            })
            .collect()
    }

    pub async fn create_pull_request_review_comment(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        range: &ReviewCommentRange,
        body: &str,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/comments",
            repository.owner, repository.name
        );
        self.transport
            .rest_post(&path, rest_review_comment_body(head_sha, range, body))
            .await?;

        Ok(())
    }

    pub async fn start_pull_request_review(
        &self,
        pull_request_node_id: &str,
        head_sha: &str,
        range: &ReviewCommentRange,
        body: &str,
    ) -> Result<String> {
        let response = self
            .transport
            .graphql(
                ADD_PULL_REQUEST_REVIEW_MUTATION,
                json!({
                    "input": {
                        "pullRequestId": pull_request_node_id,
                        "commitOID": head_sha,
                        "threads": [graphql_review_thread_input(range, body)]
                    }
                }),
            )
            .await?;

        graphql_string_at(
            response,
            "/data/addPullRequestReview/pullRequestReview/id",
            "created pull request review id",
        )
    }

    pub async fn add_pending_review_thread(
        &self,
        pull_request_review_node_id: &str,
        range: &ReviewCommentRange,
        body: &str,
    ) -> Result<()> {
        let mut input = graphql_review_thread_input(range, body);
        input.insert(
            "pullRequestReviewId".to_string(),
            Value::String(pull_request_review_node_id.to_string()),
        );

        self.transport
            .graphql(
                ADD_PULL_REQUEST_REVIEW_THREAD_MUTATION,
                json!({ "input": input }),
            )
            .await?;

        Ok(())
    }

    pub async fn add_review_thread_reply(
        &self,
        review_thread_node_id: &ReviewThreadId,
        pull_request_review_node_id: Option<&str>,
        body: &str,
    ) -> Result<()> {
        let input = add_review_thread_reply_input(
            review_thread_node_id.as_str(),
            pull_request_review_node_id,
            body,
        );

        self.transport
            .graphql(
                ADD_PULL_REQUEST_REVIEW_THREAD_REPLY_MUTATION,
                json!({ "input": input }),
            )
            .await?;

        Ok(())
    }

    pub async fn resolve_review_thread(
        &self,
        review_thread_node_id: &ReviewThreadId,
    ) -> Result<()> {
        self.transport
            .graphql(
                RESOLVE_REVIEW_THREAD_MUTATION,
                json!({
                    "input": {
                        "threadId": review_thread_node_id.as_str(),
                    }
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn unresolve_review_thread(
        &self,
        review_thread_node_id: &ReviewThreadId,
    ) -> Result<()> {
        self.transport
            .graphql(
                UNRESOLVE_REVIEW_THREAD_MUTATION,
                json!({
                    "input": {
                        "threadId": review_thread_node_id.as_str(),
                    }
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn update_review_comment(
        &self,
        review_comment_node_id: &ReviewCommentId,
        body: &str,
    ) -> Result<()> {
        self.transport
            .graphql(
                UPDATE_REVIEW_COMMENT_MUTATION,
                json!({
                    "input": {
                        "pullRequestReviewCommentId": review_comment_node_id.as_str(),
                        "body": body,
                    }
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn delete_review_comment(
        &self,
        review_comment_node_id: &ReviewCommentId,
    ) -> Result<()> {
        self.transport
            .graphql(
                DELETE_REVIEW_COMMENT_MUTATION,
                json!({
                    "input": {
                        "id": review_comment_node_id.as_str(),
                    }
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn add_review_comment_reaction(
        &self,
        review_comment_node_id: &ReviewCommentId,
        content: ReactionContent,
    ) -> Result<()> {
        self.transport
            .graphql(
                ADD_REACTION_MUTATION,
                json!({
                    "input": {
                        "subjectId": review_comment_node_id.as_str(),
                        "content": graphql_reaction_content(content),
                    }
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn remove_review_comment_reaction(
        &self,
        review_comment_node_id: &ReviewCommentId,
        content: ReactionContent,
    ) -> Result<()> {
        self.transport
            .graphql(
                REMOVE_REACTION_MUTATION,
                json!({
                    "input": {
                        "subjectId": review_comment_node_id.as_str(),
                        "content": graphql_reaction_content(content),
                    }
                }),
            )
            .await?;

        Ok(())
    }

    pub async fn submit_pull_request_review(
        &self,
        pull_request_review_node_id: &str,
        event: SubmitPullRequestReviewEvent,
        body: Option<&str>,
    ) -> Result<()> {
        let input = submit_pull_request_review_input(pull_request_review_node_id, event, body);

        self.transport
            .graphql(
                SUBMIT_PULL_REQUEST_REVIEW_MUTATION,
                json!({ "input": input }),
            )
            .await?;

        Ok(())
    }

    pub async fn approve_pull_request(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        body: Option<&str>,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/reviews",
            repository.owner, repository.name
        );
        let mut request = json!({ "event": "APPROVE", "commit_id": head_sha });
        if let Some(body) = body.filter(|body| !body.trim().is_empty()) {
            request["body"] = json!(body);
        }
        self.transport.rest_post(&path, request).await?;

        Ok(())
    }

    pub async fn request_pull_request_changes(
        &self,
        pull_request: &PullRequestRef,
        body: &str,
    ) -> Result<()> {
        let (repository, number) = (&pull_request.repo, pull_request.number);
        let path = format!(
            "/repos/{}/{}/pulls/{number}/reviews",
            repository.owner, repository.name
        );
        self.transport
            .rest_post(&path, json!({ "event": "REQUEST_CHANGES", "body": body }))
            .await?;

        Ok(())
    }
}

fn graphql_reaction_content(content: ReactionContent) -> &'static str {
    match content {
        ReactionContent::ThumbsUp => "THUMBS_UP",
        ReactionContent::ThumbsDown => "THUMBS_DOWN",
        ReactionContent::Laugh => "LAUGH",
        ReactionContent::Confused => "CONFUSED",
        ReactionContent::Heart => "HEART",
        ReactionContent::Hooray => "HOORAY",
        ReactionContent::Rocket => "ROCKET",
        ReactionContent::Eyes => "EYES",
    }
}

fn rest_review_comment_body(head_sha: &str, range: &ReviewCommentRange, body: &str) -> Value {
    let mut payload = Map::new();
    payload.insert("body".to_string(), Value::String(body.to_string()));
    payload.insert("commit_id".to_string(), Value::String(head_sha.to_string()));
    payload.insert("path".to_string(), Value::String(range.path.clone()));
    payload.insert("line".to_string(), json!(range.line));
    payload.insert(
        "side".to_string(),
        Value::String(review_side(range.side).to_string()),
    );

    if let Some(start_line) = range.start_line {
        payload.insert("start_line".to_string(), json!(start_line));
    }

    if let Some(start_side) = range.start_side {
        payload.insert(
            "start_side".to_string(),
            Value::String(review_side(start_side).to_string()),
        );
    }

    Value::Object(payload)
}

fn graphql_review_thread_input(range: &ReviewCommentRange, body: &str) -> Map<String, Value> {
    let mut input = Map::new();
    input.insert("body".to_string(), Value::String(body.to_string()));
    input.insert("path".to_string(), Value::String(range.path.clone()));
    input.insert("line".to_string(), json!(range.line));
    input.insert(
        "side".to_string(),
        Value::String(review_side(range.side).to_string()),
    );

    if let Some(start_line) = range.start_line {
        input.insert("startLine".to_string(), json!(start_line));
    }

    if let Some(start_side) = range.start_side {
        input.insert(
            "startSide".to_string(),
            Value::String(review_side(start_side).to_string()),
        );
    }

    input
}

fn add_review_thread_reply_input(
    review_thread_node_id: &str,
    pull_request_review_node_id: Option<&str>,
    body: &str,
) -> Map<String, Value> {
    let mut input = Map::new();
    input.insert(
        "pullRequestReviewThreadId".to_string(),
        Value::String(review_thread_node_id.to_string()),
    );
    input.insert("body".to_string(), Value::String(body.to_string()));

    if let Some(pull_request_review_node_id) = pull_request_review_node_id {
        input.insert(
            "pullRequestReviewId".to_string(),
            Value::String(pull_request_review_node_id.to_string()),
        );
    }

    input
}

fn submit_pull_request_review_input(
    pull_request_review_node_id: &str,
    event: SubmitPullRequestReviewEvent,
    body: Option<&str>,
) -> Map<String, Value> {
    let mut input = Map::new();
    input.insert(
        "pullRequestReviewId".to_string(),
        Value::String(pull_request_review_node_id.to_string()),
    );
    input.insert(
        "event".to_string(),
        Value::String(submit_pull_request_review_event(event).to_string()),
    );
    if let Some(body) = body.filter(|body| !body.trim().is_empty()) {
        input.insert("body".to_string(), Value::String(body.to_string()));
    }

    input
}

fn review_side(side: ReviewSide) -> &'static str {
    match side {
        ReviewSide::Left => "LEFT",
        ReviewSide::Right => "RIGHT",
    }
}

fn submit_pull_request_review_event(event: SubmitPullRequestReviewEvent) -> &'static str {
    match event {
        SubmitPullRequestReviewEvent::Approve => "APPROVE",
        SubmitPullRequestReviewEvent::Comment => "COMMENT",
        SubmitPullRequestReviewEvent::RequestChanges => "REQUEST_CHANGES",
    }
}

fn graphql_string_at(value: Value, pointer: &str, label: &str) -> Result<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| GitHubError::Mapping(format!("missing {label}")))
}
