use futures::{StreamExt, stream};
use gpui::{AppContext, Context, ScrollStrategy};
use harbor_domain::CheckStatus;
use harbor_logs::{
    all_jobs_skipped, failed_step_sections, filter_log_lines, first_failed_section,
    joined_log_text, parse_workflow_log, parse_workflow_log_with_jobs, widest_line_position,
};
use std::sync::Arc;

use super::WorkflowLogView;

impl WorkflowLogView {
    pub(crate) fn select_workflow_log_section(
        &mut self,
        run_id: u64,
        section: Option<(String, Option<String>)>,
        cx: &mut Context<Self>,
    ) {
        if !self.runs.as_slice().iter().any(|run| run.id == run_id) {
            return;
        }
        if self.selected_workflow_run_for_logs().map(|run| run.id) != Some(run_id) {
            self.state.clear_content();
        }
        self.state.selected_run = Some(run_id);
        self.state.selected_section = section;
        if self
            .state
            .chunk()
            .is_some_and(|chunk| chunk.run_id == run_id)
        {
            self.filter_workflow_logs(cx);
        } else {
            self.load_selected_workflow_logs(cx);
        }
    }

    pub(crate) fn load_workflow_log_navigation(&mut self, cx: &mut Context<Self>) {
        if self.state.navigation_task.is_some() {
            return;
        }
        let repo = self.repository.clone();
        let selected_run = self.selected_workflow_run_for_logs().map(|run| run.id);
        if let Some(run_id) = selected_run
            && self
                .state
                .chunk()
                .is_some_and(|chunk| chunk.run_id == run_id)
            && !self.state.navigation_jobs.contains_key(&run_id)
        {
            let jobs = self.state.jobs.clone();
            self.state.navigation_jobs.insert(run_id, Ok(jobs));
        }
        let runs = self
            .runs
            .as_slice()
            .iter()
            .filter(|run| Some(run.id) != selected_run)
            .filter(|run| !self.state.navigation_jobs.contains_key(&run.id))
            .map(|run| (run.id, run.run_attempt))
            .collect::<Vec<_>>();
        if runs.is_empty() {
            return;
        }
        let github_api = self.github_api.clone();
        self.state.navigation_task = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let mut requests = stream::iter(runs)
                .map(|(run_id, attempt)| {
                    let github_api = github_api.clone();
                    let repo = repo.clone();
                    executor.spawn(async move {
                        let jobs = github_api
                            .list_workflow_jobs_for_run(&repo, run_id, attempt)
                            .await
                            .map(Arc::new)
                            .map_err(|error| error.to_string());
                        (run_id, jobs)
                    })
                })
                .buffer_unordered(4);
            while let Some((run_id, jobs)) = requests.next().await {
                this.update(cx, |view, cx| {
                    view.state.navigation_jobs.insert(run_id, jobs);
                    cx.notify();
                })
                .unwrap_or_else(
                    |error| tracing::debug!(%error, "failed to update log check navigation"),
                );
            }
            this.update(cx, |view, _| view.state.navigation_task = None)
                .unwrap_or_else(|error| tracing::debug!(%error, "log navigation closed"));
        }));
    }

    /// A finished run's logs do not change unless it is run again, so a refresh of the runs
    /// reloads only logs that are not final yet.
    pub(crate) fn refresh_selected_workflow_logs(&mut self, cx: &mut Context<Self>) {
        let logs_are_final = self.selected_workflow_run_for_logs().is_some_and(|run| {
            run.status == CheckStatus::Completed
                && self
                    .state
                    .chunk()
                    .is_some_and(|chunk| chunk.run_id == run.id && chunk.run_finished)
                && !self.state.has_error()
        });
        if !logs_are_final {
            self.load_selected_workflow_logs(cx);
        }
    }

    pub(crate) fn load_selected_workflow_logs(&mut self, cx: &mut Context<Self>) {
        let repo = self.repository.clone();
        let Some(run) = self.selected_workflow_run_for_logs().cloned() else {
            let message = "No workflow run is available for the selected PR head";
            self.state.apply_log_failure(message);
            self.status = message.to_string();
            self.publish(cx);
            cx.notify();
            return;
        };

        if self.state.is_loading() {
            self.status = format!("Already loading logs for {}", run.label());
            self.publish(cx);
            cx.notify();
            return;
        }

        let refresh = self
            .state
            .chunk()
            .is_some_and(|chunk| chunk.run_id == run.id);
        if !refresh {
            let section = if self.state.selected_run == Some(run.id) {
                self.state.selected_section.take()
            } else {
                None
            };
            self.state.clear_content();
            self.state.selected_run = Some(run.id);
            self.state.selected_section = section;
        }
        self.state.start_loading();
        self.status = format!("Loading logs for {}", run.label());
        self.publish(cx);
        cx.notify();
        let run_id = run.id;
        let run_label = run.label().to_string();
        let run_attempt = run.run_attempt;
        let run_finished = run.status == CheckStatus::Completed;
        let github_api = self.github_api.clone();

        self.state.set_task(cx.spawn(async move |this, cx| {
            let jobs_result = cx
                .background_spawn({
                    let github_api = github_api.clone();
                    let repo = repo.clone();
                    async move {
                        github_api
                            .list_workflow_jobs_for_run(&repo, run_id, run.run_attempt)
                            .await
                            .map(Arc::new)
                    }
                })
                .await;
            let jobs_for_logs = jobs_result.as_ref().cloned().unwrap_or_default();
            let jobs_loaded = jobs_result.is_ok();
            let all_skipped = jobs_result
                .as_ref()
                .is_ok_and(|jobs| all_jobs_skipped(jobs));
            this.update(cx, move |view, cx| {
                if view.selected_workflow_run_for_logs().map(|run| run.id) != Some(run_id) {
                    return;
                }
                match jobs_result {
                    Ok(jobs) => {
                        view.state.navigation_jobs.insert(run_id, Ok(jobs.clone()));
                        view.state.jobs = jobs;
                    }
                    Err(error) => {
                        view.state
                            .navigation_jobs
                            .insert(run_id, Err(error.to_string()));
                        let message = format!("Failed to load workflow jobs: {error}");
                        view.state.apply_jobs_failure(message.clone());
                        view.publish_error(message, cx);
                    }
                }
                cx.notify();
            })
            .unwrap_or_else(|error| tracing::debug!(%error, "failed to update workflow jobs"));
            let log_result = cx
                .background_spawn(async move {
                    if all_skipped {
                        return Ok(parse_workflow_log(run_id, ""));
                    }
                    github_api
                        .workflow_run_log(&repo, run_id, run.run_attempt)
                        .await
                        .map(|text| parse_workflow_log_with_jobs(run_id, &text, &jobs_for_logs))
                })
                .await;

            this.update(cx, move |view, cx| {
                if view.selected_workflow_run_for_logs().map(|run| run.id) != Some(run_id) {
                    return;
                }

                match log_result {
                    Ok(mut chunk) => {
                        chunk.run_attempt = run_attempt;
                        // Logs parsed without their jobs lack step sections, so they load again.
                        chunk.run_finished = run_finished && jobs_loaded;
                        view.state.apply_log_success(chunk);
                        if !refresh && view.state.selected_section.is_none() {
                            view.state.selected_section = first_failed_section(&view.state.jobs);
                        }
                        view.filter_workflow_logs_with_scroll(!refresh, cx);
                        if jobs_loaded {
                            view.status = format!("Loaded logs for {run_label}");
                        } else {
                            view.status = format!("Loaded logs for {run_label}, but jobs failed");
                        }
                    }
                    Err(error) => {
                        let message = workflow_log_error_message(&error);
                        view.state.apply_log_failure(message.clone());
                        view.publish_error(message, cx);
                        cx.notify();
                        return;
                    }
                }

                view.publish(cx);
                cx.notify();
            })
            .unwrap_or_else(|error| tracing::debug!(%error, "failed to update workflow log state"));
        }));
    }
}

impl WorkflowLogView {
    pub(crate) fn select_next_failed_step(&mut self, cx: &mut Context<Self>) {
        let failures = failed_step_sections(&self.state.jobs);
        let current = failures
            .iter()
            .position(|section| Some(section) == self.state.selected_section.as_ref());
        if let Some(section) =
            failures.get(current.map_or(0, |index| (index + 1) % failures.len().max(1)))
        {
            self.state.selected_section = Some(section.clone());
            self.filter_workflow_logs(cx);
        }
    }

    pub(crate) fn scroll_to_next_error(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.state;
        let next = state
            .chunk()
            .and_then(|chunk| {
                let is_error =
                    |index: &usize| chunk.error_line_indices.binary_search(index).is_ok();
                state
                    .visible_lines
                    .iter()
                    .enumerate()
                    .skip(state.next_failure)
                    .find(|(_, index)| is_error(index))
                    .or_else(|| {
                        state
                            .visible_lines
                            .iter()
                            .enumerate()
                            .find(|(_, index)| is_error(index))
                    })
            })
            .map(|(position, _)| position);
        if let Some(position) = next {
            state.next_failure = position + 1;
            state
                .list_scroll
                .scroll_to_item(position, ScrollStrategy::Top);
        }
        cx.notify();
    }

    pub(crate) fn filter_workflow_logs(&mut self, cx: &mut Context<Self>) {
        self.filter_workflow_logs_with_scroll(true, cx);
    }

    fn filter_workflow_logs_with_scroll(&mut self, reset_scroll: bool, cx: &mut Context<Self>) {
        let state = &mut self.state;
        let Some(chunk) = state.shared_chunk() else {
            return;
        };
        let section = state.selected_section.clone();
        let query = state
            .search_input
            .as_ref()
            .map(|input| input.read(cx).value().to_lowercase())
            .unwrap_or_default();
        state.is_filtering = true;
        state.next_failure = 0;
        state.filter_task = Some(cx.spawn(async move |this, cx| {
            let (indices, widest_line) = cx
                .background_spawn(async move {
                    let indices = filter_log_lines(&chunk, section.as_ref(), &query);
                    let widest = widest_line_position(&chunk, &indices);
                    (indices, widest)
                })
                .await;
            this.update(cx, |view, cx| {
                let state = &mut view.state;
                state.visible_lines = Arc::new(indices);
                state.widest_line = widest_line;
                state.is_filtering = false;
                if reset_scroll {
                    state
                        .list_scroll
                        .0
                        .borrow()
                        .base_handle
                        .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                    state.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                cx.notify();
            })
            .unwrap_or_else(|error| tracing::debug!(%error, "failed to filter workflow logs"));
        }));
        cx.notify();
    }
}

impl WorkflowLogView {
    pub(crate) fn export_workflow_logs(&mut self, download: bool, cx: &mut Context<Self>) {
        let state = &self.state;
        let Some(chunk) = state.shared_chunk() else {
            return;
        };
        let indices = state.visible_lines.clone();
        let path_request = download
            .then(|| cx.prompt_for_new_path(std::path::Path::new("."), Some("workflow.log")));
        cx.spawn(async move |this, cx| {
            let path = if let Some(request) = path_request {
                match request.await {
                    Ok(Ok(Some(path))) => Some(path),
                    Ok(Ok(None)) => return,
                    error => {
                        this.update(cx, |view, cx| {
                            view.publish_error(
                                format!("Could not choose a log export path: {error:?}"),
                                cx,
                            );
                            cx.notify();
                        })
                        .unwrap_or_else(
                            |error| tracing::debug!(%error, "failed to report log export error"),
                        );
                        return;
                    }
                }
            } else {
                None
            };
            let result = cx
                .background_spawn(async move {
                    let text = joined_log_text(&chunk, &indices);
                    if let Some(path) = path {
                        std::fs::write(path, text).map(|()| None)
                    } else {
                        Ok(Some(text))
                    }
                })
                .await;
            this.update(cx, |view, cx| {
                match result {
                    Ok(Some(text)) => {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        view.status = "Logs copied".into();
                    }
                    Ok(None) => view.status = "Logs downloaded".into(),
                    Err(error) => {
                        view.publish_error(format!("Failed to download logs: {error}"), cx);
                        cx.notify();
                        return;
                    }
                }
                view.publish(cx);
                cx.notify();
            })
            .unwrap_or_else(|error| tracing::debug!(%error, "failed to report log export"));
        })
        .detach();
    }
}

fn workflow_log_error_message(error: &harbor_github::GitHubError) -> String {
    use harbor_github::GitHubError;
    match error {
        GitHubError::Unauthenticated | GitHubError::UnauthenticatedCli => {
            "Sign in to GitHub to load workflow logs.".into()
        }
        GitHubError::RateLimited(_) | GitHubError::SecondaryRateLimited(_) => {
            "GitHub rate limit reached. Try loading logs again in a few minutes.".into()
        }
        GitHubError::Http {
            status: 404 | 410, ..
        } => "Logs for this run are no longer available. GitHub deletes workflow logs after the repository's retention period.".into(),
        GitHubError::Http { status: 403, .. } => {
            "You don't have access to this run's logs. Check repository and Actions permissions.".into()
        }
        GitHubError::Http {
            status: 500..=599, ..
        } => "GitHub couldn't return logs for this run. Try again in a moment.".into(),
        GitHubError::Http { message, .. } | GitHubError::Transport(message) => {
            format!("Couldn't load workflow logs: {message}")
        }
        _ => format!("Couldn't load workflow logs: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::workflow_log_error_message;
    use harbor_github::GitHubError;

    #[test]
    fn explains_expired_logs_instead_of_raw_server_error() {
        let message = workflow_log_error_message(&GitHubError::Http {
            status: 410,
            message: "Server Error (HTTP 410)".into(),
        });
        assert!(message.starts_with("Logs for this run are no longer available"));
        assert!(!message.contains("transport"));
    }

    #[test]
    fn keeps_unrecognized_detail_without_transport_prefix() {
        let message =
            workflow_log_error_message(&GitHubError::Transport("connection reset".into()));
        assert_eq!(message, "Couldn't load workflow logs: connection reset");
    }
}
