use chrono::{DateTime, SecondsFormat, Utc};
use harbor_domain::notifications::{NotificationThread, NotificationThreadAction};
use serde_json::json;

use crate::{ConditionalFetch, GitHubTransport, HttpCacheValidator, Result, dto};

use super::GitHubClient;

impl<T> GitHubClient<T>
where
    T: GitHubTransport,
{
    /// The most recent threads in the viewer's notification inbox, read ones included. A
    /// matching `validator` makes GitHub answer 304, which does not count against the rate limit.
    pub async fn list_notifications(
        &self,
        validator: Option<HttpCacheValidator>,
    ) -> Result<ConditionalFetch<Vec<NotificationThread>>> {
        let query = [("all", "true"), ("per_page", "50")];
        self.transport
            .rest_get_conditional("/notifications", &query, validator.as_ref())
            .await?
            .try_map(dto::notification_threads_from_value)
    }

    pub async fn update_notification_thread(
        &self,
        thread_id: &str,
        action: NotificationThreadAction,
    ) -> Result<()> {
        let path = format!("/notifications/threads/{thread_id}");
        match action {
            NotificationThreadAction::MarkRead => self.transport.rest_patch(&path, json!({})).await,
            NotificationThreadAction::MarkDone => {
                self.transport.rest_delete(&path, json!({})).await
            }
            NotificationThreadAction::Unsubscribe => {
                self.transport
                    .rest_delete(&format!("{path}/subscription"), json!({}))
                    .await
            }
        }?;
        Ok(())
    }

    /// Marks the notifications updated up to `last_read_at` as read; GitHub would otherwise
    /// also mark the ones that arrived after the list was loaded.
    pub async fn mark_all_notifications_read(&self, last_read_at: DateTime<Utc>) -> Result<()> {
        self.transport
            .rest_put(
                "/notifications",
                json!({
                    "read": true,
                    "last_read_at": last_read_at.to_rfc3339_opts(SecondsFormat::Secs, true),
                }),
            )
            .await?;
        Ok(())
    }
}
