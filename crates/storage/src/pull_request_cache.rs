use harbor_domain::{
    CheckRun, DiffFile, PullRequest, PullRequestComment, PullRequestRef, PullRequestReview,
    ReviewThread, WorkflowRun,
};
use serde::{Serialize, de::DeserializeOwned};
use sqlx::{Row, Sqlite, Transaction};

use super::{AccountCache, PullRequestDetailSection, Result};

impl AccountCache {
    pub async fn save_pull_request_metadata(&self, pull_request: &PullRequest) -> Result<()> {
        self.save_pull_request_detail_section(
            &pull_request.reference(),
            &pull_request.head_sha,
            PullRequestDetailSection::Metadata,
            pull_request,
        )
        .await
    }

    pub async fn load_pull_request_metadata(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
    ) -> Result<Option<PullRequest>> {
        self.load_pull_request_detail_section(
            pull_request,
            head_sha,
            PullRequestDetailSection::Metadata,
        )
        .await
    }

    pub async fn save_pull_request_files(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        files: &[DiffFile],
    ) -> Result<()> {
        self.save_pull_request_detail_section(
            pull_request,
            head_sha,
            PullRequestDetailSection::Files,
            files,
        )
        .await
    }

    pub async fn load_pull_request_files(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
    ) -> Result<Option<Vec<DiffFile>>> {
        self.load_pull_request_detail_section(
            pull_request,
            head_sha,
            PullRequestDetailSection::Files,
        )
        .await
    }

    pub async fn save_pull_request_reviews(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        reviews: &[PullRequestReview],
        comments: &[PullRequestComment],
        threads: &[ReviewThread],
    ) -> Result<()> {
        let mut transaction = self.pool.begin().await?;

        Self::save_pull_request_detail_section_in_transaction(
            &mut transaction,
            &self.account,
            pull_request,
            head_sha,
            PullRequestDetailSection::Reviews,
            reviews,
        )
        .await?;
        Self::save_pull_request_detail_section_in_transaction(
            &mut transaction,
            &self.account,
            pull_request,
            head_sha,
            PullRequestDetailSection::PullRequestComments,
            comments,
        )
        .await?;
        Self::save_pull_request_detail_section_in_transaction(
            &mut transaction,
            &self.account,
            pull_request,
            head_sha,
            PullRequestDetailSection::ReviewThreads,
            threads,
        )
        .await?;
        transaction.commit().await?;

        Ok(())
    }

    pub async fn load_pull_request_reviews(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
    ) -> Result<
        Option<(
            Vec<PullRequestReview>,
            Vec<PullRequestComment>,
            Vec<ReviewThread>,
        )>,
    > {
        let reviews = self
            .load_pull_request_detail_section::<Vec<PullRequestReview>>(
                pull_request,
                head_sha,
                PullRequestDetailSection::Reviews,
            )
            .await?;
        let comments = self
            .load_pull_request_detail_section::<Vec<PullRequestComment>>(
                pull_request,
                head_sha,
                PullRequestDetailSection::PullRequestComments,
            )
            .await?;
        let threads = self
            .load_pull_request_detail_section::<Vec<ReviewThread>>(
                pull_request,
                head_sha,
                PullRequestDetailSection::ReviewThreads,
            )
            .await?;

        Ok(match (reviews, comments, threads) {
            (Some(reviews), Some(comments), Some(threads)) => Some((reviews, comments, threads)),
            _ => None,
        })
    }

    pub async fn save_pull_request_check_runs(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        check_runs: &[CheckRun],
    ) -> Result<()> {
        self.save_pull_request_detail_section(
            pull_request,
            head_sha,
            PullRequestDetailSection::CheckRuns,
            check_runs,
        )
        .await
    }

    pub async fn load_pull_request_check_runs(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
    ) -> Result<Option<Vec<CheckRun>>> {
        self.load_pull_request_detail_section(
            pull_request,
            head_sha,
            PullRequestDetailSection::CheckRuns,
        )
        .await
    }

    pub async fn save_pull_request_workflow_runs(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        workflow_runs: &[WorkflowRun],
    ) -> Result<()> {
        self.save_pull_request_detail_section(
            pull_request,
            head_sha,
            PullRequestDetailSection::WorkflowRuns,
            workflow_runs,
        )
        .await
    }

    pub async fn load_pull_request_workflow_runs(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
    ) -> Result<Option<Vec<WorkflowRun>>> {
        self.load_pull_request_detail_section(
            pull_request,
            head_sha,
            PullRequestDetailSection::WorkflowRuns,
        )
        .await
    }

    async fn save_pull_request_detail_section<T>(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        section: PullRequestDetailSection,
        value: &T,
    ) -> Result<()>
    where
        T: Serialize + ?Sized,
    {
        let mut transaction = self.pool.begin().await?;
        Self::save_pull_request_detail_section_in_transaction(
            &mut transaction,
            &self.account,
            pull_request,
            head_sha,
            section,
            value,
        )
        .await?;
        transaction.commit().await?;

        Ok(())
    }

    async fn save_pull_request_detail_section_in_transaction<T>(
        transaction: &mut Transaction<'_, Sqlite>,
        account: &str,
        pull_request: &PullRequestRef,
        head_sha: &str,
        section: PullRequestDetailSection,
        value: &T,
    ) -> Result<()>
    where
        T: Serialize + ?Sized,
    {
        sqlx::query(
            "INSERT INTO pull_request_detail_cache
                (owner, name, number, head_sha, section, data_json, fetched_at, account)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, unixepoch(), ?7)
             ON CONFLICT(account, owner, name, number, head_sha, section) DO UPDATE SET
                data_json = excluded.data_json,
                fetched_at = unixepoch()",
        )
        .bind(&pull_request.repo.owner)
        .bind(&pull_request.repo.name)
        .bind(pull_request.number as i64)
        .bind(head_sha)
        .bind(section.key())
        .bind(serde_json::to_string(value)?)
        .bind(account)
        .execute(&mut **transaction)
        .await?;
        // Detail is looked up by the pull request's current head, so rows for earlier heads
        // can never be read again.
        sqlx::query(
            "DELETE FROM pull_request_detail_cache
             WHERE account = ?1 AND owner = ?2 AND name = ?3 AND number = ?4 AND head_sha <> ?5",
        )
        .bind(account)
        .bind(&pull_request.repo.owner)
        .bind(&pull_request.repo.name)
        .bind(pull_request.number as i64)
        .bind(head_sha)
        .execute(&mut **transaction)
        .await?;

        Ok(())
    }

    async fn load_pull_request_detail_section<T>(
        &self,
        pull_request: &PullRequestRef,
        head_sha: &str,
        section: PullRequestDetailSection,
    ) -> Result<Option<T>>
    where
        T: DeserializeOwned,
    {
        let row = sqlx::query(
            "SELECT data_json
             FROM pull_request_detail_cache
             WHERE owner = ?1 AND name = ?2 AND number = ?3 AND head_sha = ?4 AND section = ?5 AND account = ?6",
        )
        .bind(&pull_request.repo.owner)
        .bind(&pull_request.repo.name)
        .bind(pull_request.number as i64)
        .bind(head_sha)
        .bind(section.key())
        .bind(&self.account)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let json = row.get::<String, _>("data_json");
        match serde_json::from_str(&json) {
            Ok(value) => Ok(Some(value)),
            Err(error) => {
                tracing::warn!(
                    repository = %pull_request.repo.full_name(),
                    number = pull_request.number,
                    section = section.key(),
                    %error,
                    "discarding invalid pull request detail cache row"
                );
                sqlx::query(
                    "DELETE FROM pull_request_detail_cache
                     WHERE owner = ?1 AND name = ?2 AND number = ?3 AND head_sha = ?4 AND section = ?5 AND account = ?6",
                )
                .bind(&pull_request.repo.owner)
                .bind(&pull_request.repo.name)
                .bind(pull_request.number as i64)
                .bind(head_sha)
                .bind(section.key())
                .bind(&self.account)
                .execute(&self.pool)
                .await?;
                Ok(None)
            }
        }
    }
}
