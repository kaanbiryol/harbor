use harbor_domain::{PullRequestMetadataOptions, RepoId};

use crate::{GitHubTransport, RepositoryList, Result, dto};

use super::{GitHubClient, REST_PAGE_SIZE, REST_PAGE_SIZE_QUERY};

impl<T> GitHubClient<T>
where
    T: GitHubTransport,
{
    pub async fn current_user(&self) -> Result<String> {
        let response = self.transport.rest_get("/user", &[]).await?;

        dto::current_user_login_from_value(response)
    }

    pub async fn list_repositories(&self) -> Result<RepositoryList> {
        let response = self
            .transport
            .rest_get(
                "/user/repos",
                &[
                    ("affiliation", "owner,collaborator,organization_member"),
                    ("per_page", REST_PAGE_SIZE_QUERY),
                    ("sort", "updated"),
                ],
            )
            .await?;
        let repositories = dto::repositories_from_value(response)?;
        let possibly_limited = repositories.len() == REST_PAGE_SIZE;

        Ok(RepositoryList {
            repositories,
            possibly_limited,
        })
    }

    pub async fn get_repository(&self, repository: &RepoId) -> Result<RepoId> {
        let path = format!("/repos/{}/{}", repository.owner, repository.name);
        let response = self.transport.rest_get(&path, &[]).await?;

        dto::repository_from_value(response)
    }

    pub async fn list_pull_request_metadata_options(
        &self,
        repository: &RepoId,
    ) -> Result<PullRequestMetadataOptions> {
        let collaborators_path = format!(
            "/repos/{}/{}/collaborators",
            repository.owner, repository.name
        );
        let assignees_path = format!("/repos/{}/{}/assignees", repository.owner, repository.name);
        let labels_path = format!("/repos/{}/{}/labels", repository.owner, repository.name);
        let reviewers = self
            .transport
            .rest_get(&collaborators_path, &[("per_page", "100")])
            .await?;
        let assignees = self
            .transport
            .rest_get(&assignees_path, &[("per_page", "100")])
            .await?;
        let labels = self
            .transport
            .rest_get(&labels_path, &[("per_page", "100")])
            .await?;

        Ok(PullRequestMetadataOptions {
            reviewers: dto::reviewers_from_value(reviewers)?,
            assignees: dto::people_from_value(assignees)?,
            labels: dto::labels_from_value(labels)?,
        })
    }
}
