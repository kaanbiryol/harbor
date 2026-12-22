use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{RepoId, pull_request_signals::PullRequestInboxGroup};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppPreferences {
    pub notifications: NotificationPreferences,
    pub focused_refresh: RefreshInterval,
    pub background_refresh: RefreshInterval,
    pub code_font_size: f32,
    pub wrap_diff_lines: bool,
    pub worktree_directory: Option<PathBuf>,
    pub inbox_layouts: BTreeMap<String, InboxLayout>,
    pub for_you: ForYouLayout,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            notifications: NotificationPreferences::default(),
            focused_refresh: RefreshInterval::FiveMinutes,
            background_refresh: RefreshInterval::FiveMinutes,
            code_font_size: 14.0,
            wrap_diff_lines: true,
            worktree_directory: None,
            inbox_layouts: BTreeMap::new(),
            for_you: ForYouLayout::default(),
        }
    }
}

impl AppPreferences {
    /// Takes over `self` what was changed from `base` to `edited`, field by field, so settings
    /// changed before the stored ones loaded keep both.
    pub fn with_changes(mut self, base: &Self, edited: &Self) -> Self {
        // Destructured so that a new field cannot be left out.
        let Self {
            notifications,
            focused_refresh,
            background_refresh,
            code_font_size,
            wrap_diff_lines,
            worktree_directory,
            inbox_layouts,
            for_you,
        } = edited;
        if *notifications != base.notifications {
            self.notifications = notifications.clone();
        }
        if *focused_refresh != base.focused_refresh {
            self.focused_refresh = *focused_refresh;
        }
        if *background_refresh != base.background_refresh {
            self.background_refresh = *background_refresh;
        }
        if *code_font_size != base.code_font_size {
            self.code_font_size = *code_font_size;
        }
        if *wrap_diff_lines != base.wrap_diff_lines {
            self.wrap_diff_lines = *wrap_diff_lines;
        }
        if *worktree_directory != base.worktree_directory {
            self.worktree_directory = worktree_directory.clone();
        }
        for (repository, layout) in inbox_layouts {
            if base.inbox_layouts.get(repository) != Some(layout) {
                self.inbox_layouts.insert(repository.clone(), *layout);
            }
        }
        if *for_you != base.for_you {
            self.for_you = for_you.clone();
        }
        self
    }

    pub fn inbox_layout(&self, repository: &RepoId) -> InboxLayout {
        if self.inbox_layouts.is_empty() {
            return InboxLayout::default();
        }
        self.inbox_layouts
            .get(&repository.full_name().to_ascii_lowercase())
            .copied()
            .unwrap_or_default()
    }

    pub fn set_inbox_layout(&mut self, repository: &RepoId, layout: InboxLayout) {
        let key = repository.full_name().to_ascii_lowercase();
        if layout == InboxLayout::default() {
            self.inbox_layouts.remove(&key);
        } else {
            self.inbox_layouts.insert(key, layout);
        }
    }

    pub fn normalize(&mut self) {
        self.code_font_size = if self.code_font_size.is_finite() {
            self.code_font_size.clamp(10.0, 24.0)
        } else {
            Self::default().code_font_size
        };
        if self
            .worktree_directory
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            self.worktree_directory = None;
        }
        for layout in self.inbox_layouts.values_mut() {
            if !InboxSection::ALL
                .iter()
                .all(|section| layout.order.contains(section))
            {
                layout.order = InboxSection::ALL;
            }
            if !InboxSection::ALL
                .into_iter()
                .any(|section| layout.sections.shows(section))
            {
                layout.sections = InboxSections::default();
            }
        }
        self.for_you.normalize();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitHubAuthSource {
    OAuth,
    GhCli,
}

impl GitHubAuthSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::OAuth => "GitHub OAuth",
            Self::GhCli => "GitHub CLI",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxSection {
    ReviewRequests,
    Authored,
    Others,
}

impl InboxSection {
    pub const ALL: [Self; 3] = [Self::ReviewRequests, Self::Authored, Self::Others];

    pub fn group(self) -> PullRequestInboxGroup {
        match self {
            Self::ReviewRequests => PullRequestInboxGroup::NeedsYourReview,
            Self::Authored => PullRequestInboxGroup::YourPullRequests,
            Self::Others => PullRequestInboxGroup::EverythingElse,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct InboxSections {
    pub review_requests: bool,
    pub authored: bool,
    pub others: bool,
}

impl Default for InboxSections {
    fn default() -> Self {
        Self {
            review_requests: true,
            authored: true,
            others: true,
        }
    }
}

impl InboxSections {
    pub const NONE: Self = Self {
        review_requests: false,
        authored: false,
        others: false,
    };

    pub fn without(self, other: Self) -> Self {
        Self {
            review_requests: self.review_requests && !other.review_requests,
            authored: self.authored && !other.authored,
            others: self.others && !other.others,
        }
    }

    pub fn intersect(self, other: Self) -> Self {
        Self {
            review_requests: self.review_requests && other.review_requests,
            authored: self.authored && other.authored,
            others: self.others && other.others,
        }
    }

    pub fn shows(self, section: InboxSection) -> bool {
        match section {
            InboxSection::ReviewRequests => self.review_requests,
            InboxSection::Authored => self.authored,
            InboxSection::Others => self.others,
        }
    }

    pub fn set(&mut self, section: InboxSection, enabled: bool) {
        if !enabled && self.single() == Some(section) {
            return;
        }
        match section {
            InboxSection::ReviewRequests => self.review_requests = enabled,
            InboxSection::Authored => self.authored = enabled,
            InboxSection::Others => self.others = enabled,
        }
    }

    pub fn single(self) -> Option<InboxSection> {
        match (self.review_requests, self.authored, self.others) {
            (true, false, false) => Some(InboxSection::ReviewRequests),
            (false, true, false) => Some(InboxSection::Authored),
            (false, false, true) => Some(InboxSection::Others),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InboxLayout {
    pub order: [InboxSection; 3],
    pub sections: InboxSections,
}

impl Default for InboxLayout {
    fn default() -> Self {
        Self {
            order: InboxSection::ALL,
            sections: InboxSections::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForYouSection {
    ReviewRequests,
    NeedsAttention,
    FailingChecks,
    CommentsToAddress,
    ReadyToMerge,
    Mentions,
    Assigned,
    TeamMentions,
}

impl ForYouSection {
    pub const ALL: [Self; 8] = [
        Self::ReviewRequests,
        Self::NeedsAttention,
        Self::FailingChecks,
        Self::CommentsToAddress,
        Self::ReadyToMerge,
        Self::Mentions,
        Self::Assigned,
        Self::TeamMentions,
    ];

    pub fn group(self) -> PullRequestInboxGroup {
        match self {
            Self::ReviewRequests => PullRequestInboxGroup::NeedsYourReview,
            Self::NeedsAttention => PullRequestInboxGroup::NeedsAttention,
            Self::FailingChecks => PullRequestInboxGroup::FailingChecks,
            Self::CommentsToAddress => PullRequestInboxGroup::CommentsToAddress,
            Self::ReadyToMerge => PullRequestInboxGroup::ReadyToMerge,
            Self::Mentions => PullRequestInboxGroup::Mentions,
            Self::Assigned => PullRequestInboxGroup::Assigned,
            Self::TeamMentions => PullRequestInboxGroup::TeamMentions,
        }
    }

    /// Whether the section lists GitHub notifications, which some sign-ins cannot read.
    pub fn lists_notifications(self) -> bool {
        matches!(self, Self::Mentions | Self::Assigned | Self::TeamMentions)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ForYouSectionPreference {
    pub section: ForYouSection,
    pub visible: bool,
}

/// The sections of For You in display order.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ForYouLayout {
    pub sections: Vec<ForYouSectionPreference>,
}

impl Default for ForYouLayout {
    fn default() -> Self {
        Self {
            sections: ForYouSection::ALL
                .map(|section| ForYouSectionPreference {
                    section,
                    // Teams are mentioned often without needing each member.
                    visible: section != ForYouSection::TeamMentions,
                })
                .to_vec(),
        }
    }
}

impl ForYouLayout {
    /// Where a group is listed, or `None` while it is hidden.
    pub fn visible_position(&self, group: PullRequestInboxGroup) -> Option<usize> {
        self.sections
            .iter()
            .position(|preference| preference.visible && preference.section.group() == group)
    }

    fn normalize(&mut self) {
        let stored = std::mem::take(&mut self.sections);
        // Stored layouts miss the sections added since.
        for preference in stored.into_iter().chain(Self::default().sections) {
            if !self
                .sections
                .iter()
                .any(|listed| listed.section == preference.section)
            {
                self.sections.push(preference);
            }
        }
        if !self.sections.iter().any(|preference| preference.visible) {
            *self = Self::default();
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationPreferences {
    pub enabled: bool,
    /// Runs on its own timer so notifications stay quick while the inbox refreshes rarely.
    pub check_interval: RefreshInterval,
    pub checks_failed: bool,
    pub checks_passed: bool,
    pub approvals: bool,
    pub changes_requested: bool,
    pub review_activity: bool,
    pub pull_request_updates: bool,
    pub mentions: bool,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            check_interval: RefreshInterval::OneMinute,
            checks_failed: true,
            checks_passed: true,
            approvals: true,
            changes_requested: true,
            review_activity: true,
            pull_request_updates: true,
            mentions: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshInterval {
    Manual,
    OneMinute,
    FiveMinutes,
    FifteenMinutes,
    ThirtyMinutes,
    OneHour,
}

impl RefreshInterval {
    pub const ALL: [Self; 6] = [
        Self::Manual,
        Self::OneMinute,
        Self::FiveMinutes,
        Self::FifteenMinutes,
        Self::ThirtyMinutes,
        Self::OneHour,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual only",
            Self::OneMinute => "Every minute",
            Self::FiveMinutes => "Every 5 minutes",
            Self::FifteenMinutes => "Every 15 minutes",
            Self::ThirtyMinutes => "Every 30 minutes",
            Self::OneHour => "Every hour",
        }
    }

    pub fn duration(self) -> Option<Duration> {
        let minutes = match self {
            Self::Manual => return None,
            Self::OneMinute => 1,
            Self::FiveMinutes => 5,
            Self::FifteenMinutes => 15,
            Self::ThirtyMinutes => 30,
            Self::OneHour => 60,
        };
        Some(Duration::from_secs(minutes * 60))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_made_before_loading_keep_the_stored_preferences() {
        let base = AppPreferences::default();
        let edited = AppPreferences {
            wrap_diff_lines: false,
            ..base.clone()
        };
        let stored = AppPreferences {
            code_font_size: 18.0,
            ..AppPreferences::default()
        };

        let merged = stored.with_changes(&base, &edited);

        assert!(!merged.wrap_diff_lines);
        assert_eq!(merged.code_font_size, 18.0);
    }

    #[test]
    fn normalizing_a_for_you_layout_adds_missing_sections_and_keeps_one_visible() {
        let hidden = |section| ForYouSectionPreference {
            section,
            visible: false,
        };
        let mut preferences = AppPreferences::default();
        preferences.for_you.sections = vec![
            hidden(ForYouSection::Mentions),
            hidden(ForYouSection::Mentions),
        ];
        preferences.normalize();
        assert_eq!(
            preferences.for_you.sections.first(),
            Some(&hidden(ForYouSection::Mentions))
        );
        assert_eq!(preferences.for_you.sections.len(), ForYouSection::ALL.len());

        for preference in &mut preferences.for_you.sections {
            preference.visible = false;
        }
        preferences.normalize();
        assert_eq!(preferences.for_you, ForYouLayout::default());
    }

    #[test]
    fn normalizes_invalid_display_and_directory_preferences() {
        let mut preferences = AppPreferences {
            code_font_size: f32::NAN,
            worktree_directory: Some(PathBuf::from("relative/path")),
            ..AppPreferences::default()
        };
        preferences.normalize();
        assert_eq!(preferences.code_font_size, 14.0);
        assert_eq!(preferences.worktree_directory, None);
        preferences.code_font_size = 200.0;
        preferences.normalize();
        assert_eq!(preferences.code_font_size, 24.0);
    }
}
