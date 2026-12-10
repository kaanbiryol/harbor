use harbor_domain::notifications::NotificationThread;
use harbor_github::{ConditionalFetch, GitHubError, GitHubNotificationApi, HttpCacheValidator};

/// Lets an unchanged inbox answer 304 without counting against the rate limit.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NotificationInboxValidator(Option<HttpCacheValidator>);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NotificationInboxFetch {
    Updated(Vec<NotificationThread>),
    NotModified,
    /// The sign-in cannot read notifications, such as a fine-grained token.
    Unavailable,
}

/// Reads the notification inbox and returns the validator for the next read.
pub async fn fetch_notification_inbox(
    github_api: &(impl GitHubNotificationApi + ?Sized),
    validator: NotificationInboxValidator,
) -> harbor_github::Result<(NotificationInboxFetch, NotificationInboxValidator)> {
    match github_api.list_notifications(validator.0.clone()).await {
        Ok(ConditionalFetch::Modified {
            value,
            validator: next,
        }) => Ok((
            NotificationInboxFetch::Updated(value),
            NotificationInboxValidator(next),
        )),
        Ok(ConditionalFetch::NotModified { validator: next }) => Ok((
            NotificationInboxFetch::NotModified,
            next.map_or(validator, |next| NotificationInboxValidator(Some(next))),
        )),
        Err(GitHubError::Http {
            status: 403 | 404, ..
        }) => Ok((
            NotificationInboxFetch::Unavailable,
            NotificationInboxValidator::default(),
        )),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use harbor_domain::notifications::NotificationThreadAction;

    use super::*;

    struct FakeNotifications {
        response: Mutex<Option<harbor_github::Result<ConditionalFetch<Vec<NotificationThread>>>>>,
    }

    #[async_trait]
    impl GitHubNotificationApi for FakeNotifications {
        async fn list_notifications(
            &self,
            _validator: Option<HttpCacheValidator>,
        ) -> harbor_github::Result<ConditionalFetch<Vec<NotificationThread>>> {
            self.response
                .lock()
                .expect("response lock")
                .take()
                .expect("one response per test")
        }

        async fn update_notification_thread(
            &self,
            _thread_id: &str,
            _action: NotificationThreadAction,
        ) -> harbor_github::Result<()> {
            Ok(())
        }

        async fn mark_all_notifications_read(
            &self,
            _last_read_at: chrono::DateTime<chrono::Utc>,
        ) -> harbor_github::Result<()> {
            Ok(())
        }
    }

    async fn fetch(
        response: harbor_github::Result<ConditionalFetch<Vec<NotificationThread>>>,
        validator: NotificationInboxValidator,
    ) -> harbor_github::Result<(NotificationInboxFetch, NotificationInboxValidator)> {
        let api = FakeNotifications {
            response: Mutex::new(Some(response)),
        };
        fetch_notification_inbox(&api, validator).await
    }

    fn validator(etag: &str) -> HttpCacheValidator {
        HttpCacheValidator {
            etag: Some(etag.to_string()),
            last_modified: None,
        }
    }

    #[test]
    fn not_modified_keeps_the_previous_validator_when_github_sends_none() {
        let previous = NotificationInboxValidator(Some(validator("one")));
        let (fetch, next) = futures_lite::future::block_on(fetch(
            Ok(ConditionalFetch::NotModified { validator: None }),
            previous.clone(),
        ))
        .expect("fetch");

        assert_eq!(fetch, NotificationInboxFetch::NotModified);
        assert_eq!(next, previous);
    }

    #[test]
    fn forbidden_inbox_is_unavailable_and_clears_the_validator() {
        let (fetch, next) = futures_lite::future::block_on(fetch(
            Err(GitHubError::Http {
                status: 403,
                message: "forbidden".to_string(),
            }),
            NotificationInboxValidator(Some(validator("one"))),
        ))
        .expect("fetch");

        assert_eq!(fetch, NotificationInboxFetch::Unavailable);
        assert_eq!(next, NotificationInboxValidator::default());
    }

    #[test]
    fn other_errors_propagate() {
        let result = futures_lite::future::block_on(fetch(
            Err(GitHubError::ConnectionUnavailable),
            NotificationInboxValidator::default(),
        ));

        assert!(matches!(result, Err(GitHubError::ConnectionUnavailable)));
    }
}
