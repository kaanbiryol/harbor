use gpui::Context;

use crate::workspace::AppView;

/// What the main screen shows. An open pull request covers it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum MainView {
    /// The viewer's pull requests that wait on them, across repositories.
    ForYou,
    /// The current repository's pull request inbox.
    #[default]
    PullRequests,
    /// The current repository's workflows and their runs.
    Actions,
}

impl MainView {
    pub(crate) const ALL: [Self; 3] = [Self::ForYou, Self::PullRequests, Self::Actions];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::ForYou => "For you",
            Self::PullRequests => "Pull requests",
            Self::Actions => "Actions",
        }
    }
}

impl AppView {
    /// Whether `main_view` is on screen, and not covered by an open pull request.
    pub(in crate::workspace) fn is_main_view_open(&self, main_view: MainView) -> bool {
        self.main_view == main_view && !self.is_pull_request_open()
    }

    pub(in crate::workspace) fn show_main_view(
        &mut self,
        main_view: MainView,
        cx: &mut Context<Self>,
    ) {
        if self.github_auth_gate_visible() || self.main_view == main_view {
            return;
        }

        self.close_transient_ui(cx);
        self.main_view = main_view;
        match main_view {
            MainView::ForYou => self.refresh_for_you(cx),
            MainView::PullRequests => {}
            MainView::Actions => {
                if let Some(repository) = self.current_repository().cloned() {
                    self.switch_repository_actions(repository, cx);
                }
            }
        }
        cx.notify();
    }
}
