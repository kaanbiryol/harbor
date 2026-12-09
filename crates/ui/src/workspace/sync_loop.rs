use std::time::Duration;

use gpui::{App, Context};
use harbor_sync::{SyncDecision, SyncReason, SyncTarget};

use crate::{actions::PanelTab, pull_request_detail::PullRequestDetailView, workspace::AppView};

const IDLE_SYNC_LOOP_DELAY: Duration = Duration::from_secs(60);

impl AppView {
    pub(crate) fn ensure_sync_loop(&mut self, cx: &mut Context<Self>) {
        if self.tasks.sync_task_running() {
            return;
        }

        self.tasks.set_sync_task(cx.spawn(async move |this, cx| {
            loop {
                let delay = match this.update(cx, |view, cx| view.next_sync_delay(cx)) {
                    Ok(delay) => delay,
                    Err(error) => {
                        tracing::warn!(%error, "failed to read next sync delay");
                        break;
                    }
                };

                cx.background_executor().timer(delay).await;

                if let Err(error) = this.update(cx, |view, cx| {
                    view.run_scheduled_involved_pull_request_check(cx);
                    view.run_scheduled_active_inbox_sync(cx);
                    view.run_scheduled_selected_pull_request_sync(cx);
                }) {
                    tracing::warn!(%error, "failed to run scheduled sync");
                    break;
                }
            }
        }));
    }

    pub(crate) fn mark_sync_attempt(&mut self, target: SyncTarget) {
        self.sync_runtime.mark_attempt(target);
    }

    pub(crate) fn mark_sync_success(&mut self, target: SyncTarget) {
        self.sync_runtime.mark_success(target);
    }

    pub(crate) fn mark_sync_failure(&mut self, target: SyncTarget) {
        self.sync_runtime.mark_failure(target);
    }

    pub(crate) fn mark_active_inbox_stale(&mut self) {
        self.sync_runtime
            .mark_stale(self.pull_request_inbox.mode().active_sync_target());
    }

    fn run_scheduled_active_inbox_sync(&mut self, cx: &mut Context<Self>) {
        let Some(repository) = self.repository_state.configured_repo_cloned() else {
            return;
        };
        if self.pull_request_inbox.load.is_loading()
            || self.pull_request_inbox.page_load.is_loading()
        {
            return;
        }

        let decision = self.active_inbox_sync_decision(SyncReason::Scheduled);
        if matches!(decision, SyncDecision::RunNow) {
            let Some(key) = self.current_pull_request_inbox_key() else {
                return;
            };
            if self.pull_request_inbox.mode().active_sync_target() == SyncTarget::ActiveInbox {
                tracing::info!(
                    repository = %repository.full_name(),
                    mode = self.pull_request_inbox.mode().key(),
                    activity_state = ?self.sync_runtime.activity_state(),
                    "github graphql source: scheduled active inbox refresh"
                );
            }
            self.spawn_pull_request_inbox_refresh(key, false, cx);
        }
    }

    fn run_scheduled_involved_pull_request_check(&mut self, cx: &mut Context<Self>) {
        if self.involved_pull_request_check_decision() == SyncDecision::RunNow {
            self.check_involved_pull_requests(cx);
        }
    }

    fn involved_pull_request_check_decision(&self) -> SyncDecision {
        if !self.github_api.has_auth() {
            return SyncDecision::Wait(IDLE_SYNC_LOOP_DELAY);
        }
        self.sync_decision(SyncTarget::InvolvedPullRequests, SyncReason::Scheduled)
    }

    fn next_sync_delay(&self, cx: &App) -> Duration {
        let involved_delay = self.involved_pull_request_check_decision().loop_delay();
        if !self.repository_state.has_configured_repo() {
            return IDLE_SYNC_LOOP_DELAY.min(involved_delay);
        }

        let active_inbox_delay = self
            .active_inbox_sync_decision(SyncReason::Scheduled)
            .loop_delay();
        let selected_delay = self.next_selected_pull_request_sync_delay(cx);

        active_inbox_delay.min(selected_delay).min(involved_delay)
    }

    fn active_inbox_sync_decision(&self, reason: SyncReason) -> SyncDecision {
        // First-page refreshes replace the cursor chain while the user is browsing it.
        if self.pull_request_inbox.pagination.current_page() > 1 {
            return SyncDecision::Wait(IDLE_SYNC_LOOP_DELAY);
        }
        self.sync_decision(self.pull_request_inbox.mode().active_sync_target(), reason)
    }

    fn sync_decision(&self, target: SyncTarget, reason: SyncReason) -> SyncDecision {
        let interval = if target == SyncTarget::InvolvedPullRequests {
            self.preferences.value.notifications.check_interval
        } else if self.sync_runtime.is_background() {
            self.preferences.value.background_refresh
        } else {
            self.preferences.value.focused_refresh
        };
        if interval.duration().is_none() {
            return SyncDecision::Wait(IDLE_SYNC_LOOP_DELAY);
        }
        self.sync_runtime.decision(target, reason)
    }

    pub(crate) fn active_inbox_focus_catch_up_due(&self) -> bool {
        matches!(
            self.active_inbox_sync_decision(SyncReason::FocusGained),
            SyncDecision::RunNow
        )
    }

    fn run_scheduled_selected_pull_request_sync(&mut self, cx: &mut Context<Self>) {
        let (busy, active_tab) = {
            let detail = self.detail.read(cx);
            (detail.is_sync_busy(), detail.active_tab)
        };
        if self.selected_pull_request().is_none() || busy {
            return;
        }

        if self.sync_decision(
            SyncTarget::SelectedPullRequestMetadata,
            SyncReason::Scheduled,
        ) == SyncDecision::RunNow
        {
            self.mark_sync_attempt(SyncTarget::SelectedPullRequestMetadata);
            self.update_detail(cx, |detail, cx| {
                detail.refresh_selected_pull_request_metadata_only(cx)
            });
            return;
        }

        let target = active_panel_sync_target(active_tab);

        let Some(target) = target else {
            return;
        };

        if self.sync_decision(target, SyncReason::Scheduled) != SyncDecision::RunNow {
            return;
        }

        self.mark_sync_attempt(target);
        self.update_detail(cx, |detail, cx| detail.run_scheduled_panel_sync(target, cx));
    }

    fn next_selected_pull_request_sync_delay(&self, cx: &App) -> Duration {
        if self.selected_pull_request().is_none() {
            return IDLE_SYNC_LOOP_DELAY;
        }

        let mut delay = self
            .sync_decision(
                SyncTarget::SelectedPullRequestMetadata,
                SyncReason::Scheduled,
            )
            .loop_delay();

        let active_panel_target = active_panel_sync_target(self.detail.read(cx).active_tab);

        if let Some(target) = active_panel_target {
            delay = delay.min(
                self.sync_decision(target, SyncReason::Scheduled)
                    .loop_delay(),
            );
        }

        delay
    }
}

fn active_panel_sync_target(tab: PanelTab) -> Option<SyncTarget> {
    match tab {
        PanelTab::Overview => Some(SyncTarget::SelectedPullRequestReviews),
        PanelTab::Checks => Some(SyncTarget::SelectedPullRequestChecks),
        PanelTab::Actions | PanelTab::Logs => Some(SyncTarget::SelectedPullRequestWorkflows),
        PanelTab::Diff | PanelTab::Commits => None,
    }
}

impl PullRequestDetailView {
    fn is_sync_busy(&self) -> bool {
        self.selected.detail.details_load.is_loading()
            || self.selected.detail.files_load.is_loading()
            || self.selected.detail.checks_load.is_loading()
            || self.selected.detail.workflows_load.is_loading()
            || self.review_state.reviews_loading()
    }

    fn run_scheduled_panel_sync(&mut self, target: SyncTarget, cx: &mut Context<Self>) {
        match target {
            SyncTarget::SelectedPullRequestReviews => {
                self.review_state.mark_reviews_stale();
            }
            SyncTarget::SelectedPullRequestChecks => {
                self.selected.detail.checks_load.reset();
            }
            SyncTarget::SelectedPullRequestWorkflows => {
                self.selected.detail.workflows_load.reset();
            }
            SyncTarget::ActiveInbox
            | SyncTarget::ActiveInboxLight
            | SyncTarget::SelectedPullRequestMetadata
            | SyncTarget::InvolvedPullRequests => {}
        }
        self.load_active_panel_data_if_needed(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use harbor_domain::preferences::RefreshInterval;
    use harbor_sync::ActivityState;

    #[gpui::test]
    fn manual_refresh_disables_scheduled_and_focus_refresh_even_when_stale(
        cx: &mut TestAppContext,
    ) {
        cx.update(crate::gpui_component::init);
        let (view, cx) = cx.add_window_view(AppView::new_without_startup_tasks);
        view.update(cx, |view, cx| {
            view.update_preferences(
                |preferences| {
                    preferences.focused_refresh = RefreshInterval::Manual;
                    preferences.background_refresh = RefreshInterval::Manual;
                },
                cx,
            );
            view.sync_runtime
                .mark_stale(SyncTarget::SelectedPullRequestMetadata);
            for activity in [ActivityState::Focused, ActivityState::Background] {
                view.sync_runtime.set_activity(activity);
                for reason in [SyncReason::Scheduled, SyncReason::FocusGained] {
                    assert!(matches!(
                        view.sync_decision(SyncTarget::SelectedPullRequestMetadata, reason),
                        SyncDecision::Wait(_)
                    ));
                }
            }
            view.update_preferences(
                |preferences| preferences.background_refresh = RefreshInterval::OneMinute,
                cx,
            );
            assert_eq!(
                view.sync_decision(
                    SyncTarget::SelectedPullRequestMetadata,
                    SyncReason::Scheduled
                ),
                SyncDecision::RunNow
            );
        });
    }

    #[gpui::test]
    fn changing_refresh_interval_updates_the_active_policy(cx: &mut TestAppContext) {
        cx.update(crate::gpui_component::init);
        let (view, cx) = cx.add_window_view(AppView::new_without_startup_tasks);
        view.update(cx, |view, cx| {
            view.sync_runtime.set_activity(ActivityState::Focused);
            view.mark_sync_success(SyncTarget::SelectedPullRequestMetadata);
            view.update_preferences(
                |preferences| preferences.focused_refresh = RefreshInterval::FifteenMinutes,
                cx,
            );
            let SyncDecision::Wait(delay) = view.sync_decision(
                SyncTarget::SelectedPullRequestMetadata,
                SyncReason::Scheduled,
            ) else {
                panic!("fresh metadata should wait");
            };
            assert!(delay > Duration::from_secs(890) && delay <= Duration::from_secs(900));
        });
    }
}
