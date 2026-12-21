use std::{collections::HashMap, path::PathBuf};

use crate::gpui_component::input::InputState;
use gpui::Entity;
use harbor_domain::RepoId;

pub(crate) struct RepositoryUiState {
    repositories: Vec<RepoId>,
    /// In the order the sidebar lists them, which only the user's drags change.
    pinned_repositories: Vec<RepoId>,
    pub(crate) repository_switcher_selection: usize,
    pub(crate) repository_search_input: Entity<InputState>,
    configured_repo: Option<RepoId>,
    repository_local_paths: HashMap<RepoId, PathBuf>,
    is_loading_repositories: bool,
    /// Why the repository list or the repository asked for cannot be shown: storage that
    /// failed to open, or a failed load or lookup. Other failures go to the error log.
    repository_error: Option<String>,
    repository_notice: Option<String>,
}

impl RepositoryUiState {
    pub(crate) fn new(repository_search_input: Entity<InputState>, is_loading: bool) -> Self {
        Self {
            repositories: Vec::new(),
            pinned_repositories: Vec::new(),
            repository_switcher_selection: 0,
            repository_search_input,
            configured_repo: None,
            repository_local_paths: HashMap::new(),
            is_loading_repositories: is_loading,
            repository_error: None,
            repository_notice: None,
        }
    }

    pub(crate) fn repositories(&self) -> &[RepoId] {
        &self.repositories
    }

    pub(crate) fn is_pinned(&self, repository: &RepoId) -> bool {
        self.pinned_repositories.contains(repository)
    }

    pub(crate) fn pinned_repositories(&self) -> impl Iterator<Item = &RepoId> {
        self.pinned_repositories.iter()
    }

    /// The repositories the inbox sidebar lists: the pinned ones, then the open one when it is
    /// not pinned.
    pub(crate) fn sidebar_repositories(&self) -> impl Iterator<Item = &RepoId> {
        self.pinned_repositories().chain(
            self.configured_repo
                .iter()
                .filter(|repository| !self.is_pinned(repository)),
        )
    }

    pub(crate) fn configured_repo(&self) -> Option<&RepoId> {
        self.configured_repo.as_ref()
    }

    pub(crate) fn configured_repo_cloned(&self) -> Option<RepoId> {
        self.configured_repo.clone()
    }

    pub(crate) fn has_configured_repo(&self) -> bool {
        self.configured_repo.is_some()
    }

    pub(crate) fn local_path(&self, repository: &RepoId) -> Option<&PathBuf> {
        self.repository_local_paths.get(repository)
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.is_loading_repositories
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.repository_error.as_deref()
    }

    pub(crate) fn notice(&self) -> Option<&str> {
        self.repository_notice.as_deref()
    }

    pub(crate) fn start_loading(&mut self) {
        self.is_loading_repositories = true;
    }

    pub(crate) fn finish_loading(&mut self) {
        self.is_loading_repositories = false;
    }

    pub(crate) fn set_error(&mut self, error: impl Into<String>) {
        self.repository_error = Some(error.into());
        self.repository_notice = None;
    }

    pub(crate) fn clear_error(&mut self) {
        self.repository_error = None;
    }

    pub(crate) fn set_notice(&mut self, notice: impl Into<String>) {
        self.repository_error = None;
        self.repository_notice = Some(notice.into());
    }

    pub(crate) fn clear_notice(&mut self) {
        self.repository_notice = None;
    }

    pub(crate) fn clear(&mut self) {
        self.is_loading_repositories = false;
        self.repositories.clear();
        self.pinned_repositories.clear();
        self.configured_repo = None;
        self.repository_local_paths.clear();
        self.repository_switcher_selection = 0;
        self.repository_error = None;
        self.repository_notice = None;
    }

    pub(crate) fn select_repository(&mut self, repository: RepoId) {
        self.configured_repo = Some(repository);
    }

    pub(crate) fn remember_repository(&mut self, repository: RepoId) {
        self.repositories.retain(|existing| existing != &repository);
        self.repositories.insert(0, repository);
    }

    pub(crate) fn replace_fetched_repositories(&mut self, repositories: Vec<RepoId>) {
        let pinned = self.pinned_repositories().cloned().collect::<Vec<_>>();
        self.repositories = pinned;
        for repository in repositories {
            if !self.repositories.contains(&repository) {
                self.repositories.push(repository);
            }
        }
    }

    pub(crate) fn set_pinned(&mut self, repository: RepoId, pinned: bool) {
        if pinned {
            if !self.is_pinned(&repository) {
                self.pinned_repositories.push(repository.clone());
            }
            self.remember_repository(repository);
        } else {
            self.pinned_repositories
                .retain(|existing| existing != &repository);
        }
    }

    /// Restores the stored pins, given in sidebar order.
    pub(crate) fn restore_pinned(&mut self, repositories: Vec<RepoId>) {
        for repository in repositories.iter().rev() {
            self.remember_repository(repository.clone());
        }
        self.pinned_repositories = repositories;
    }

    /// Moves a pinned repository to where `target` sits. Returns whether the order changed.
    pub(crate) fn move_pinned_repository(&mut self, repository: &RepoId, target: &RepoId) -> bool {
        let from = self
            .pinned_repositories
            .iter()
            .position(|existing| existing == repository);
        let to = self
            .pinned_repositories
            .iter()
            .position(|existing| existing == target);
        match (from, to) {
            (Some(from), Some(to)) if from < to => {
                self.pinned_repositories[from..=to].rotate_left(1);
                true
            }
            (Some(from), Some(to)) if from > to => {
                self.pinned_repositories[to..=from].rotate_right(1);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn set_local_path(&mut self, repository: RepoId, path: PathBuf) {
        self.repository_local_paths.insert(repository, path);
    }
}
