use harbor_domain::{Label, PullRequestPerson, RepoId};
use serde::Deserialize;
use serde_json::Value;

use super::{ApiUser, from_json, pull_requests::ApiLabel};
use crate::Result;

#[derive(Debug, Deserialize)]
struct ApiRepository {
    name: String,
    owner: ApiRepositoryOwner,
}

#[derive(Debug, Deserialize)]
struct ApiRepositoryOwner {
    login: String,
}

#[derive(Debug, Deserialize)]
struct ApiCollaborator {
    #[serde(flatten)]
    user: ApiUser,
    #[serde(default)]
    permissions: Option<ApiPermissions>,
}

#[derive(Debug, Deserialize)]
struct ApiPermissions {
    #[serde(default)]
    push: bool,
}

pub fn current_user_login_from_value(value: Value) -> Result<String> {
    let user: ApiUser = from_json(value)?;

    Ok(user.into_domain().login)
}

pub fn repositories_from_value(value: Value) -> Result<Vec<RepoId>> {
    let repositories: Vec<ApiRepository> = from_json(value)?;

    Ok(repositories
        .into_iter()
        .map(repo_id_from_api_repository)
        .collect())
}

pub fn repository_from_value(value: Value) -> Result<RepoId> {
    let repository: ApiRepository = from_json(value)?;

    Ok(repo_id_from_api_repository(repository))
}

fn repo_id_from_api_repository(repository: ApiRepository) -> RepoId {
    RepoId::new(repository.owner.login, repository.name)
}

pub fn people_from_value(value: Value) -> Result<Vec<PullRequestPerson>> {
    let people: Vec<ApiUser> = from_json(value)?;
    Ok(people.into_iter().map(ApiUser::into_domain).collect())
}

/// One entry per collaborator, `None` for those who cannot review, so that paging can tell
/// whether the page was full.
pub fn reviewers_from_value(value: Value) -> Result<Vec<Option<PullRequestPerson>>> {
    let collaborators: Vec<ApiCollaborator> = from_json(value)?;
    Ok(collaborators
        .into_iter()
        .map(|collaborator| {
            collaborator
                .permissions
                .is_some_and(|permissions| permissions.push)
                .then(|| collaborator.user.into_domain())
        })
        .collect())
}

pub fn labels_from_value(value: Value) -> Result<Vec<Label>> {
    let labels: Vec<ApiLabel> = from_json(value)?;
    Ok(labels.into_iter().map(ApiLabel::into_domain).collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::repositories_from_value;

    #[test]
    fn maps_repository_list() {
        let value = json!([
            {
                "name": "app",
                "owner": { "login": "acme" }
            },
            {
                "name": "tools",
                "owner": { "login": "octo" }
            }
        ]);

        let repositories = repositories_from_value(value).unwrap();

        assert_eq!(repositories.len(), 2);
        assert_eq!(repositories[0].full_name(), "acme/app");
        assert_eq!(repositories[1].full_name(), "octo/tools");
    }
}
