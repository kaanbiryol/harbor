//! Remembers the places the viewer went through, so they can step back and forward like in a
//! browser.

use gpui::{App, Context, ScrollStrategy, Window};
use harbor_domain::{PullRequest, PullRequestRef, RepoId};

use crate::{
    actions::{NavigateBack, NavigateForward, PanelTab},
    gpui_component::WindowExt,
    workspace::{AppView, MainView, PullRequestInboxMode},
};

const MAX_VISITS: usize = 100;

#[derive(Clone, Debug, Eq, PartialEq)]
enum Location {
    ForYou,
    PullRequests {
        repository: RepoId,
        mode: PullRequestInboxMode,
    },
    Actions {
        repository: RepoId,
    },
    PullRequest {
        reference: PullRequestRef,
        tab: PanelTab,
    },
}

#[derive(Clone)]
struct Visit {
    location: Location,
    /// Kept to reopen a pull request that is not one of the inbox rows.
    pull_request: Option<Box<PullRequest>>,
}

#[derive(Default)]
pub(crate) struct LocationHistory {
    visits: Vec<Visit>,
    current: usize,
}

impl LocationHistory {
    fn is_at(&self, location: &Location) -> bool {
        self.visits
            .get(self.current)
            .is_some_and(|visit| &visit.location == location)
    }

    /// Adds a visit after the current one, dropping what was ahead of it.
    fn push(&mut self, visit: Visit) {
        self.visits.truncate(self.current + 1);
        self.visits.push(visit);
        if self.visits.len() > MAX_VISITS {
            self.visits.remove(0);
        }
        self.current = self.visits.len() - 1;
    }

    fn step(&mut self, delta: isize) -> Option<Visit> {
        let target = self.current.checked_add_signed(delta)?;
        let visit = self.visits.get(target)?.clone();
        self.current = target;
        Some(visit)
    }

    fn replace_current(&mut self, visit: Visit) {
        if let Some(current) = self.visits.get_mut(self.current) {
            *current = visit;
        }
    }
}

impl AppView {
    /// Adds what is on screen to the history when it is a new place. Runs after every update
    /// of the workspace or the detail view, so no way of getting somewhere has to report it.
    pub(in crate::workspace) fn record_location(&mut self, cx: &App) {
        // The inbox shown while its pull request loads is only passed through.
        let passing_through = self
            .account
            .notification_state
            .pending_pull_request
            .is_some()
            && self.pull_request_inbox.load.is_loading();
        if !passing_through {
            self.push_current_location(cx);
        }
    }

    fn push_current_location(&mut self, cx: &App) {
        if let Some(location) = self.current_location(cx)
            && !self.account.location_history.is_at(&location)
        {
            let visit = self.visit(location, cx);
            self.account.location_history.push(visit);
        }
    }

    fn current_location(&self, cx: &App) -> Option<Location> {
        if self.github_auth_gate_visible() {
            return None;
        }
        if self.is_pull_request_open() {
            return Some(Location::PullRequest {
                reference: self.selected_pull_request.clone()?,
                tab: self.detail.read(cx).active_tab(),
            });
        }
        Some(match self.main_view {
            MainView::ForYou => Location::ForYou,
            MainView::PullRequests => Location::PullRequests {
                repository: self.repository_state.configured_repo_cloned()?,
                mode: self.pull_request_inbox.mode(),
            },
            MainView::Actions => Location::Actions {
                repository: self.repository_state.configured_repo_cloned()?,
            },
        })
    }

    fn visit(&self, location: Location, cx: &App) -> Visit {
        let pull_request = matches!(location, Location::PullRequest { .. })
            .then(|| self.selected_pull_request(cx).cloned().map(Box::new))
            .flatten();
        Visit {
            location,
            pull_request,
        }
    }

    pub(in crate::workspace) fn navigate_back(
        &mut self,
        _: &NavigateBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_location(-1, window, cx);
    }

    pub(in crate::workspace) fn navigate_forward(
        &mut self,
        _: &NavigateForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_location(1, window, cx);
    }

    fn step_location(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.github_auth_gate_visible() || window.has_active_dialog(cx) {
            return;
        }
        self.push_current_location(cx);
        let Some(visit) = self.account.location_history.step(delta) else {
            return;
        };

        // It would open over the place gone to once its inbox loads.
        self.account.notification_state.pending_pull_request = None;
        self.close_transient_ui(cx);
        window.focus(&self.focus_handle, cx);
        self.show_visit(visit, cx);
        // Had the place come out differently, recording it would drop everything ahead of it.
        if let Some(location) = self.current_location(cx) {
            let visit = self.visit(location, cx);
            self.account.location_history.replace_current(visit);
        }
        cx.notify();
    }

    fn show_visit(&mut self, visit: Visit, cx: &mut Context<Self>) {
        if visit.pull_request.is_none() {
            self.pull_request_inbox.set_visible(true);
        }
        match visit.location {
            // What was done to a pull request may have taken it off the list.
            Location::ForYou if self.main_view == MainView::ForYou => self.refresh_for_you(cx),
            Location::ForYou => self.show_main_view(MainView::ForYou, cx),
            Location::PullRequests { repository, mode } => {
                self.show_main_view(MainView::PullRequests, cx);
                if self.repository_state.configured_repo() != Some(&repository)
                    || self.pull_request_inbox.mode() != mode
                {
                    self.load_repository_pull_requests_from_cache(repository, mode, cx);
                }
                self.scroll_selected_pull_request_into_view(ScrollStrategy::Center);
            }
            Location::Actions { repository } => {
                if self.repository_state.configured_repo() != Some(&repository) {
                    self.load_pull_requests(repository, cx);
                }
                self.show_main_view(MainView::Actions, cx);
            }
            Location::PullRequest { reference, tab } => {
                let Some(pull_request) = visit.pull_request else {
                    return;
                };
                self.switch_to_repository_of(&pull_request, cx);
                let pull_request = self
                    .pull_request_inbox
                    .row(&reference.repo, reference.number)
                    .cloned()
                    .unwrap_or(*pull_request);
                self.open_pull_request_value(pull_request, cx);
                self.select_panel_tab(tab, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions_visit(name: usize) -> Visit {
        Visit {
            location: Location::Actions {
                repository: RepoId::new("acme", name.to_string()),
            },
            pull_request: None,
        }
    }

    #[test]
    fn history_forgets_the_oldest_visits() {
        let mut history = LocationHistory::default();
        for name in 0..=MAX_VISITS {
            history.push(actions_visit(name));
        }

        let mut oldest = None;
        while let Some(visit) = history.step(-1) {
            oldest = Some(visit.location);
        }
        assert_eq!(oldest, Some(actions_visit(1).location));
        assert_eq!(history.visits.len(), MAX_VISITS);
    }
}
