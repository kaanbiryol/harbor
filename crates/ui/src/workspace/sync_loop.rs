use std::time::Duration;

use gpui::{App, Context};
use harbor_sync::{SyncDecision, SyncReason, SyncTarget};

use crate::{
    actions::PanelTab,
    workspace::{AppView, MainView},
};

const IDLE_SYNC_LOOP_DELAY: Duration = Duration::from_secs(60);

/// A refresh of the workspace itself, as opposed to one of the selected pull request.
struct WorkspaceSync {
    target: SyncTarget,
    decision: SyncDecision,
    run: fn(&mut AppView, &mut Context<AppView>),
}

impl AppView {
    pub(in crate::workspace) fn ensure_sync_loop(&mut self, cx: &mut Context<Self>) {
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
                    view.retry_account_lookup(cx);
                    for sync in view.workspace_syncs() {
                        view.run_scheduled_sync(sync.target, cx);
                    }
                    view.run_scheduled_selected_pull_request_sync(cx);
                }) {
                    tracing::warn!(%error, "failed to run scheduled sync");
                    break;
                }
            }
        }));
    }

    pub(in crate::workspace) fn mark_sync_attempt(&mut self, target: SyncTarget) {
        self.sync_runtime.mark_attempt(target);
    }

    pub(in crate::workspace) fn mark_sync_success(&mut self, target: SyncTarget) {
        self.sync_runtime.mark_success(target);
    }

    pub(in crate::workspace) fn mark_sync_failure(&mut self, target: SyncTarget) {
        self.sync_runtime.mark_failure(target);
    }

    /// Drops the running inbox load. Its sync attempt is forgotten too: nothing else would
    /// clear it, and it would stop every later scheduled refresh of the inbox.
    pub(in crate::workspace) fn cancel_pull_request_list_task(&mut self) {
        self.tasks.cancel_pull_request_list_task();
        for target in [SyncTarget::ActiveInbox, SyncTarget::ActiveInboxLight] {
            self.sync_runtime.mark_cancelled(target);
        }
    }

    pub(in crate::workspace) fn mark_active_inbox_stale(&mut self) {
        self.sync_runtime
            .mark_stale(self.pull_request_inbox.mode().active_sync_target());
    }

    /// Every refresh the loop runs for the workspace, which also decide when it wakes up next.
    fn workspace_syncs(&self) -> [WorkspaceSync; 5] {
        [
            WorkspaceSync {
                target: SyncTarget::InvolvedPullRequests,
                decision: self.involved_pull_request_check_decision(),
                run: Self::check_involved_pull_requests,
            },
            WorkspaceSync {
                target: self.pull_request_inbox.mode().active_sync_target(),
                decision: self.active_inbox_sync_decision(SyncReason::Scheduled),
                run: Self::sync_active_inbox,
            },
            WorkspaceSync {
                target: SyncTarget::RepositoryActions,
                decision: self.repository_actions_sync_decision(),
                run: Self::refresh_repository_workflow_runs,
            },
            WorkspaceSync {
                target: SyncTarget::ForYou,
                decision: self.for_you_sync_decision(),
                run: Self::refresh_for_you,
            },
            WorkspaceSync {
                target: SyncTarget::InProgress,
                decision: self.in_progress_sync_decision(),
                run: Self::refresh_in_progress,
            },
        ]
    }

    /// Refreshes one of the `workspace_syncs` if it is due.
    pub(in crate::workspace) fn run_scheduled_sync(
        &mut self,
        target: SyncTarget,
        cx: &mut Context<Self>,
    ) {
        let due = self
            .workspace_syncs()
            .into_iter()
            .find(|sync| sync.target == target && sync.decision == SyncDecision::RunNow);
        if let Some(sync) = due {
            (sync.run)(self, cx);
        }
    }

    fn next_sync_delay(&self, cx: &App) -> Duration {
        self.workspace_syncs()
            .iter()
            .map(|sync| sync.decision.loop_delay())
            .fold(
                self.next_selected_pull_request_sync_delay(cx),
                Duration::min,
            )
    }

    fn sync_active_inbox(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_pull_request_inbox_key() else {
            return;
        };
        if self.pull_request_inbox.mode().active_sync_target() == SyncTarget::ActiveInbox {
            tracing::info!(
                repository = %key.repository().full_name(),
                mode = self.pull_request_inbox.mode().key(),
                activity_state = ?self.sync_runtime.activity_state(),
                "github graphql source: scheduled active inbox refresh"
            );
        }
        self.spawn_pull_request_inbox_refresh(key, cx);
        let repositories = self
            .repository_state
            .sidebar_repositories()
            .cloned()
            .collect();
        self.prefetch_repository_signals(repositories, cx);
    }

    fn involved_pull_request_check_decision(&self) -> SyncDecision {
        if !self.github_api.has_auth() {
            return SyncDecision::Wait(IDLE_SYNC_LOOP_DELAY);
        }
        self.sync_decision(SyncTarget::InvolvedPullRequests, SyncReason::Scheduled)
    }

    fn repository_actions_sync_decision(&self) -> SyncDecision {
        // A refresh replaces the pages the user loaded with the first one.
        if !self.is_main_view_open(MainView::Actions)
            || self.repository_actions.repository().is_none()
            || self.repository_actions.has_appended_runs()
            || self.repository_actions.more_runs_load.is_loading()
        {
            return SyncDecision::Wait(IDLE_SYNC_LOOP_DELAY);
        }
        self.sync_decision(SyncTarget::RepositoryActions, SyncReason::Scheduled)
    }

    fn for_you_sync_decision(&self) -> SyncDecision {
        // The sidebar counts these whatever is on screen.
        if !self.github_api.has_auth() {
            return SyncDecision::Wait(IDLE_SYNC_LOOP_DELAY);
        }
        self.sync_decision(SyncTarget::ForYou, SyncReason::Scheduled)
    }

    fn in_progress_sync_decision(&self) -> SyncDecision {
        if !self.github_api.has_auth() || self.refreshable_in_progress_node_ids().is_empty() {
            return SyncDecision::Wait(IDLE_SYNC_LOOP_DELAY);
        }
        self.sync_decision(SyncTarget::InProgress, SyncReason::Scheduled)
    }

    fn active_inbox_sync_decision(&self, reason: SyncReason) -> SyncDecision {
        if self.pull_request_inbox.load.is_loading()
            || self.pull_request_inbox.page_load.is_loading()
        {
            return SyncDecision::SkipInFlight;
        }
        // First-page refreshes replace the cursor chain while the user is browsing it.
        if !self.repository_state.has_configured_repo()
            || self.pull_request_inbox.pagination().current_page() > 1
        {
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

    pub(in crate::workspace) fn active_inbox_focus_catch_up_due(&self) -> bool {
        matches!(
            self.active_inbox_sync_decision(SyncReason::FocusGained),
            SyncDecision::RunNow
        )
    }

    fn run_scheduled_selected_pull_request_sync(&mut self, cx: &mut Context<Self>) {
        let (busy, active_tab) = {
            let detail = self.detail.read(cx);
            (detail.is_sync_busy(), detail.active_tab())
        };
        if !self.has_selected_pull_request() || busy {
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
        if !self.has_selected_pull_request() {
            return IDLE_SYNC_LOOP_DELAY;
        }

        let mut delay = self
            .sync_decision(
                SyncTarget::SelectedPullRequestMetadata,
                SyncReason::Scheduled,
            )
            .loop_delay();

        let active_panel_target = active_panel_sync_target(self.detail.read(cx).active_tab());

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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use gpui::TestAppContext;
    use harbor_domain::{PullRequestEnrichment, preferences::RefreshInterval};
    use harbor_github::ConditionalFetch;
    use harbor_sync::ActivityState;

    use crate::{
        test_fixtures::{patched_diff_file, pull_request, pull_request_numbered},
        test_support::{assert_calls_unordered, github_error},
        workspace::{
            PullRequestInboxMode, SelectionChange,
            test_support::{FakeGitHubApi, init_workspace_service_test, init_workspace_with_inbox},
        },
    };

    const METADATA: SyncTarget = SyncTarget::SelectedPullRequestMetadata;

    #[gpui::test]
    async fn scheduled_sync_refreshes_the_selection_then_its_active_panel(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        api.push_pull_request_detail(Ok(pull_request()));
        api.push_files(Ok(vec![patched_diff_file()]));
        api.push_check_runs(Ok(Vec::new()));
        let (view, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

        view.update(cx, |view, cx| {
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Checks)
            });
            view.run_scheduled_selected_pull_request_sync(cx);
        });
        cx.run_until_parked();
        assert_eq!(api.calls(), vec!["get_pull_request"]);

        view.update(cx, |view, cx| {
            assert!(matches!(
                view.sync_decision(METADATA, SyncReason::Scheduled),
                SyncDecision::Wait(_)
            ));
            view.run_scheduled_selected_pull_request_sync(cx);
        });
        cx.run_until_parked();

        assert_calls_unordered(
            api.calls(),
            vec![
                "get_pull_request",
                "list_pull_request_files",
                "list_pull_request_file_viewed_states",
                "list_check_runs",
            ],
        );
        view.read_with(cx, |view, _| {
            assert!(matches!(
                view.sync_decision(SyncTarget::SelectedPullRequestChecks, SyncReason::Scheduled),
                SyncDecision::Wait(_)
            ));
        });
    }

    #[gpui::test]
    async fn restoring_a_cached_inbox_frees_the_dropped_inbox_sync(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        let (view, cx) = init_workspace_with_inbox(cx, api, vec![pull_request()]);

        view.update(cx, |view, cx| {
            view.set_configured_repository(pull_request().repo, cx);
            view.pull_request_inbox.set_mode(PullRequestInboxMode::Open);
            let key = view
                .current_pull_request_inbox_key()
                .expect("configured repository should produce an inbox key");
            view.cache_current_pull_request_inbox_snapshot(cx);
            let target = view.pull_request_inbox.mode().active_sync_target();
            view.mark_sync_attempt(target);

            assert!(view.restore_pull_request_inbox_snapshot(key, cx));

            assert!(!matches!(
                view.sync_decision(target, SyncReason::Scheduled),
                SyncDecision::SkipInFlight
            ));
        });
    }

    #[gpui::test]
    async fn inbox_reload_frees_the_dropped_pull_request_sync(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        let (view, cx) = init_workspace_with_inbox(cx, api, vec![pull_request()]);

        view.update(cx, |view, cx| {
            view.mark_sync_attempt(METADATA);
            view.update_detail(cx, |detail, cx| detail.reset_for_inbox_reload(cx));
        });
        cx.run_until_parked();

        view.read_with(cx, |view, _| {
            assert_ne!(
                view.sync_decision(METADATA, SyncReason::Scheduled),
                SyncDecision::SkipInFlight
            );
        });
    }

    #[gpui::test]
    async fn failed_scheduled_sync_backs_off_instead_of_retrying(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        api.push_pull_request_detail(Err(github_error("server error")));
        let (view, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

        view.update(cx, |view, cx| {
            view.run_scheduled_selected_pull_request_sync(cx)
        });
        cx.run_until_parked();
        view.update(cx, |view, cx| {
            assert!(matches!(
                view.sync_decision(METADATA, SyncReason::Scheduled),
                SyncDecision::Backoff(_)
            ));
            view.update_detail(cx, |detail, _| {
                detail.set_active_tab_for_test(PanelTab::Commits)
            });
            view.run_scheduled_selected_pull_request_sync(cx);
        });
        cx.run_until_parked();

        assert_eq!(api.calls(), vec!["get_pull_request"]);
    }

    #[gpui::test]
    async fn scheduled_sync_does_not_start_twice_while_one_is_in_flight(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        let detail = api.pending_detail();
        let (view, cx) = init_workspace_with_inbox(cx, api.clone(), vec![pull_request()]);

        view.update(cx, |view, cx| {
            view.run_scheduled_selected_pull_request_sync(cx)
        });
        cx.run_until_parked();
        view.update(cx, |view, cx| {
            assert_eq!(
                view.sync_decision(METADATA, SyncReason::Scheduled),
                SyncDecision::SkipInFlight
            );
            view.run_scheduled_selected_pull_request_sync(cx);
        });
        cx.run_until_parked();
        assert_eq!(api.calls(), vec!["get_pull_request"]);

        detail
            .send(Ok(pull_request()))
            .expect("the metadata request should still be waiting");
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(matches!(
                view.sync_decision(METADATA, SyncReason::Scheduled),
                SyncDecision::Wait(_)
            ));
        });
    }

    #[gpui::test]
    async fn selecting_another_pull_request_forgets_an_unfinished_sync(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        let _detail = api.pending_detail();
        let (view, cx) = init_workspace_with_inbox(
            cx,
            api.clone(),
            vec![pull_request(), pull_request_numbered(8)],
        );

        view.update(cx, |view, cx| {
            view.run_scheduled_selected_pull_request_sync(cx)
        });
        cx.run_until_parked();
        view.update(cx, |view, cx| {
            view.change_selection(SelectionChange::Show(pull_request_numbered(8)), cx);

            // Otherwise the new selection would never refresh: nothing is left to finish
            // the attempt made for the old one.
            assert!(view.sync_runtime.sync_state(METADATA).is_none());
        });
    }

    #[gpui::test]
    async fn scheduled_inbox_sync_refreshes_once_and_records_the_result(cx: &mut TestAppContext) {
        let api = Arc::new(FakeGitHubApi::default());
        let pull_request = pull_request();
        api.push_light_pull_requests(Ok(ConditionalFetch::Modified {
            value: vec![pull_request.clone()],
            validator: None,
        }));
        api.push_pull_request_enrichments(Ok(vec![PullRequestEnrichment {
            node_id: pull_request.node_id.clone(),
            review_decision: pull_request.review_decision,
            merge_state: pull_request.merge_state,
            checks_summary: pull_request.checks_summary,
            merge_capabilities: pull_request.merge_capabilities,
        }]));
        let (view, cx) = init_workspace_service_test(cx, api.clone());

        view.update(cx, |view, cx| {
            view.set_configured_repository(pull_request.repo.clone(), cx);
            view.pull_request_inbox
                .set_mode(PullRequestInboxMode::Closed);
            view.set_inbox_rows(vec![pull_request], cx);
            view.run_scheduled_sync(SyncTarget::ActiveInboxLight, cx);
            view.run_scheduled_sync(SyncTarget::ActiveInboxLight, cx);
        });
        cx.run_until_parked();

        assert_eq!(
            api.calls(),
            vec![
                "list_repository_pull_requests_light",
                "enrich_pull_requests_by_node_ids"
            ]
        );
        view.read_with(cx, |view, _| {
            assert!(matches!(
                view.active_inbox_sync_decision(SyncReason::Scheduled),
                SyncDecision::Wait(_)
            ));
        });
    }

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
