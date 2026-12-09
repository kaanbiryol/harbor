use std::collections::HashSet;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ChangedFilesUiState {
    pub(crate) collapsed_file_tree_folders: HashSet<String>,
    pub(crate) expanded_diff_file_paths: HashSet<String>,
    pub(crate) collapsed_diff_file_paths: HashSet<String>,
    pub(crate) reviewed_file_paths: HashSet<String>,
    pub(crate) excluded_file_type_filters: HashSet<String>,
    pub(crate) show_files_owned_by_current_user: bool,
    pub(crate) owned_file_paths: HashSet<String>,
}

impl ChangedFilesUiState {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn has_active_filters(&self) -> bool {
        !self.excluded_file_type_filters.is_empty() || self.show_files_owned_by_current_user
    }

    pub(crate) fn reset_filters(&mut self) {
        self.excluded_file_type_filters.clear();
        self.show_files_owned_by_current_user = false;
    }

    /// Returns whether the file type is included after toggling.
    pub(crate) fn toggle_file_type_filter(&mut self, file_type: &str) -> bool {
        if self.excluded_file_type_filters.remove(file_type) {
            true
        } else {
            self.excluded_file_type_filters
                .insert(file_type.to_string());
            false
        }
    }

    /// Returns whether only owned files are shown after toggling.
    pub(crate) fn toggle_owned_file_filter(&mut self) -> bool {
        self.show_files_owned_by_current_user = !self.show_files_owned_by_current_user;
        self.show_files_owned_by_current_user
    }

    /// Returns whether the folder is expanded after toggling.
    pub(crate) fn toggle_folder(&mut self, folder_path: &str) -> bool {
        if self.collapsed_file_tree_folders.remove(folder_path) {
            true
        } else {
            self.collapsed_file_tree_folders
                .insert(folder_path.to_string());
            false
        }
    }

    /// Reviewed files start collapsed and unreviewed files start expanded, so an override is
    /// stored only when it differs from that default. Returns whether the section is expanded
    /// after toggling.
    pub(crate) fn toggle_diff_section(&mut self, path: &str) -> bool {
        let reviewed = self.reviewed_file_paths.contains(path);
        let was_expanded = self.expanded_diff_file_paths.contains(path)
            || (!reviewed && !self.collapsed_diff_file_paths.contains(path));

        self.expanded_diff_file_paths.remove(path);
        self.collapsed_diff_file_paths.remove(path);
        if was_expanded {
            if !reviewed {
                self.collapsed_diff_file_paths.insert(path.to_string());
            }
        } else {
            self.expanded_diff_file_paths.insert(path.to_string());
        }
        !was_expanded
    }

    pub(crate) fn set_reviewed(&mut self, path: &str, reviewed: bool) {
        self.expanded_diff_file_paths.remove(path);
        self.collapsed_diff_file_paths.remove(path);
        if reviewed {
            self.reviewed_file_paths.insert(path.to_string());
        } else {
            self.reviewed_file_paths.remove(path);
        }
    }

    pub(crate) fn retain_paths(&mut self, file_paths: &HashSet<String>) {
        self.reviewed_file_paths
            .retain(|path| file_paths.contains(path));
        self.owned_file_paths
            .retain(|path| file_paths.contains(path));
        self.expanded_diff_file_paths
            .retain(|path| file_paths.contains(path));
        self.collapsed_diff_file_paths
            .retain(|path| file_paths.contains(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggling_a_diff_section_stores_only_overrides_of_the_default() {
        let mut state = ChangedFilesUiState::default();

        assert!(!state.toggle_diff_section("src/lib.rs"));
        assert!(state.collapsed_diff_file_paths.contains("src/lib.rs"));
        assert!(state.toggle_diff_section("src/lib.rs"));
        assert!(state.expanded_diff_file_paths.contains("src/lib.rs"));

        state.set_reviewed("src/lib.rs", true);
        assert!(state.expanded_diff_file_paths.is_empty());
        assert!(state.toggle_diff_section("src/lib.rs"));
        assert!(!state.toggle_diff_section("src/lib.rs"));
        assert!(state.collapsed_diff_file_paths.is_empty());
    }

    #[test]
    fn filters_toggle_and_reset() {
        let mut state = ChangedFilesUiState::default();

        assert!(!state.toggle_file_type_filter("rs"));
        assert!(state.has_active_filters());
        assert!(state.toggle_file_type_filter("rs"));
        assert!(state.toggle_owned_file_filter());
        assert!(state.has_active_filters());
        state.reset_filters();
        assert!(!state.has_active_filters());
    }

    #[test]
    fn retain_paths_drops_state_for_removed_files() {
        let mut state = ChangedFilesUiState::default();
        state.set_reviewed("kept.rs", true);
        state.set_reviewed("removed.rs", true);
        state.owned_file_paths.insert("removed.rs".into());

        state.retain_paths(&HashSet::from(["kept.rs".to_string()]));

        assert_eq!(
            state.reviewed_file_paths,
            HashSet::from(["kept.rs".to_string()])
        );
        assert!(state.owned_file_paths.is_empty());
    }
}
