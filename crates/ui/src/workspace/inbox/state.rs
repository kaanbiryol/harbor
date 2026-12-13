use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant},
};

use harbor_domain::{
    PullRequest, RepoId,
    preferences::{InboxSection, InboxSections},
};
use harbor_github::{OpenPullRequestSections, PullRequestPage, PullRequestPageCursor};
use harbor_sync::{
    PULL_REQUEST_INBOX_PAGE_SIZE, PullRequestInboxPageInfo, append_pull_request_page,
};

use crate::{
    load_status::LoadStatus,
    workspace::{PullRequestInboxCacheKey, PullRequestInboxMode},
};

#[derive(Default)]
pub(crate) struct PullRequestInboxState {
    // `pagination` holds indices into these rows, so the two only change together.
    pull_requests: Vec<PullRequest>,
    visible: bool,
    mode: PullRequestInboxMode,
    pagination: PullRequestInboxPagination,
    pub(crate) load: LoadStatus,
    pub(crate) page_load: LoadStatus,
    pub(crate) pending_open_refresh: Option<InboxSections>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PullRequestInboxPagination {
    info: PullRequestInboxPageInfo,
    // Pages index into the shared inbox rows. REST pages can be loaded out of order.
    pages: BTreeMap<usize, Vec<usize>>,
    page_index: usize,
    open: Option<OpenInboxPages>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct OpenInboxPages {
    sections: [Option<SectionPages>; 3],
    groups: HashMap<usize, InboxSection>,
    total_pages: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SectionPages {
    pages: Vec<Vec<usize>>,
    info: PullRequestInboxPageInfo,
    refreshed_at: Instant,
}

impl SectionPages {
    fn total_pages(&self) -> usize {
        if !self.info.has_next_page() {
            return self.pages.len();
        }
        let loaded = self.pages.iter().map(Vec::len).sum::<usize>();
        let remaining = self
            .info
            .total_count
            .unwrap_or_default()
            .min(1_000)
            .saturating_sub(loaded);
        self.pages.len() + remaining.div_ceil(PULL_REQUEST_INBOX_PAGE_SIZE).max(1)
    }
}

impl PullRequestInboxPagination {
    pub(crate) fn has_open_sections(&self) -> bool {
        self.open.is_some()
    }

    pub(crate) fn open_group(&self, index: usize) -> Option<InboxSection> {
        self.open.as_ref()?.groups.get(&index).copied()
    }

    pub(crate) fn open_section_indices(&self, visibility: InboxSections) -> Option<HashSet<usize>> {
        let open = self.open.as_ref()?;
        Some(
            InboxSection::ALL
                .into_iter()
                .filter(|section| visibility.shows(*section))
                .filter_map(|section| open.sections[section as usize].as_ref())
                .flat_map(|section| section.pages.iter().flatten().copied())
                .collect(),
        )
    }

    pub(crate) fn open_page_requests(
        &self,
        page: usize,
        visibility: InboxSections,
    ) -> Vec<(InboxSection, PullRequestPageCursor)> {
        let Some(open) = &self.open else {
            return Vec::new();
        };
        InboxSection::ALL
            .into_iter()
            .filter(|section| visibility.shows(*section))
            .filter_map(|section| {
                let rows = open.sections[section as usize].as_ref()?;
                if rows.pages.len() >= page {
                    return None;
                }
                rows.info
                    .next_cursor
                    .clone()
                    .map(|cursor| (section, cursor))
            })
            .collect()
    }

    pub(crate) fn rows_before_current_page(&self) -> usize {
        if self.open.is_some() {
            self.pages
                .range(..self.current_page())
                .map(|(_, rows)| rows.len())
                .sum()
        } else if self.current_page() > 1 {
            self.page_index * PULL_REQUEST_INBOX_PAGE_SIZE
        } else {
            0
        }
    }

    pub(crate) fn page_info(&self) -> &PullRequestInboxPageInfo {
        &self.info
    }

    pub(crate) fn current_page(&self) -> usize {
        self.page_index + 1
    }

    pub(crate) fn last_loaded_page(&self) -> usize {
        self.pages.last_key_value().map_or(1, |(page, _)| *page)
    }

    /// The total a REST page without a next page proves, every page before it being full.
    /// An empty page only proves one when it directly follows the last loaded page.
    pub(crate) fn rest_total_count(&self, page: usize, row_count: usize) -> Option<usize> {
        (row_count > 0 || page == self.last_loaded_page() + 1)
            .then(|| page.saturating_sub(1) * PULL_REQUEST_INBOX_PAGE_SIZE + row_count)
    }

    pub(crate) fn select_page(&mut self, page: usize) -> bool {
        if self.pages.get(&page).is_none_or(Vec::is_empty) {
            return false;
        }
        self.page_index = page - 1;
        true
    }

    pub(crate) fn page_containing(&self, index: usize) -> Option<usize> {
        let current = self.current_page();
        if self
            .pages
            .get(&current)
            .is_some_and(|rows| rows.contains(&index))
        {
            return Some(current);
        }
        self.pages
            .iter()
            .find_map(|(page, rows)| rows.contains(&index).then_some(*page))
    }

    pub(crate) fn total_pages(&self, known_count: Option<usize>) -> usize {
        if let Some(open) = &self.open {
            return open.total_pages.max(1);
        }
        let last_loaded = self.last_loaded_page();
        if !self.info.has_next_page() {
            return last_loaded;
        }
        let total_pages = known_count
            .unwrap_or_default()
            .div_ceil(PULL_REQUEST_INBOX_PAGE_SIZE)
            .max(last_loaded + 1);
        if self
            .info
            .next_cursor
            .as_ref()
            .is_some_and(PullRequestPageCursor::is_search)
        {
            // GitHub search exposes at most 1,000 matches through its cursors.
            return total_pages.min(1_000_usize.div_ceil(PULL_REQUEST_INBOX_PAGE_SIZE));
        }
        total_pages
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct PullRequestRowEnrichmentKey {
    inbox: PullRequestInboxCacheKey,
    node_id: String,
    head_sha: String,
}

impl PullRequestRowEnrichmentKey {
    pub(crate) fn new(inbox: PullRequestInboxCacheKey, pull_request: &PullRequest) -> Option<Self> {
        if pull_request.node_id.is_empty() {
            return None;
        }

        Some(Self {
            inbox,
            node_id: pull_request.node_id.clone(),
            head_sha: pull_request.head_sha.clone(),
        })
    }

    pub(crate) fn node_id(&self) -> &str {
        &self.node_id
    }
}

impl PullRequestInboxState {
    pub(crate) fn rows(&self) -> &[PullRequest] {
        &self.pull_requests
    }

    /// The rows for editing in place; a slice, so the rows the pages point at stay put.
    pub(crate) fn rows_mut(&mut self) -> &mut [PullRequest] {
        &mut self.pull_requests
    }

    pub(crate) fn pagination(&self) -> &PullRequestInboxPagination {
        &self.pagination
    }

    pub(crate) fn select_page(&mut self, page: usize) -> bool {
        self.pagination.select_page(page)
    }

    /// Puts back rows and the pages over them, as a snapshot saved them.
    pub(crate) fn restore_snapshot(
        &mut self,
        pull_requests: Vec<PullRequest>,
        pagination: PullRequestInboxPagination,
    ) {
        self.pull_requests = pull_requests;
        self.pagination = pagination;
    }

    pub(crate) fn row_index(&self, repo: &RepoId, number: u64) -> Option<usize> {
        self.pull_requests
            .iter()
            .position(|pull_request| &pull_request.repo == repo && pull_request.number == number)
    }

    pub(crate) fn row(&self, repo: &RepoId, number: u64) -> Option<&PullRequest> {
        self.pull_requests.get(self.row_index(repo, number)?)
    }

    pub(crate) fn row_mut(&mut self, repo: &RepoId, number: u64) -> Option<&mut PullRequest> {
        let index = self.row_index(repo, number)?;
        self.pull_requests.get_mut(index)
    }

    pub(crate) fn open_sections_to_refresh(
        &self,
        enabled: InboxSections,
        freshness: Duration,
    ) -> InboxSections {
        let mut refresh = InboxSections::NONE;
        for section in InboxSection::ALL {
            let cached = self
                .pagination
                .open
                .as_ref()
                .and_then(|open| open.sections[section as usize].as_ref());
            if enabled.shows(section)
                && cached.is_none_or(|rows| rows.refreshed_at.elapsed() >= freshness)
            {
                refresh.set(section, true);
            }
        }
        refresh
    }

    pub(crate) fn install_open_sections(
        &mut self,
        pages: OpenPullRequestSections,
        refreshed: InboxSections,
    ) {
        let open = self
            .pagination
            .open
            .get_or_insert_with(OpenInboxPages::default);
        for (section, page) in [
            (InboxSection::ReviewRequests, pages.review_requested),
            (InboxSection::Authored, pages.authored),
            (InboxSection::Others, pages.others),
        ] {
            if refreshed.shows(section) {
                let info = PullRequestInboxPageInfo::from_page(&page);
                open.sections[section as usize] = Some(SectionPages {
                    pages: vec![append_pull_request_page(
                        &mut self.pull_requests,
                        page.pull_requests,
                    )],
                    info,
                    refreshed_at: Instant::now(),
                });
            }
        }

        // Keep rows from hidden sections available without retaining replaced pages indefinitely.
        let mut index_map = vec![None; self.pull_requests.len()];
        let mut retained = vec![false; self.pull_requests.len()];
        for index in open
            .sections
            .iter()
            .flatten()
            .flat_map(|section| section.pages.iter().flatten())
            .copied()
        {
            retained[index] = true;
        }
        let mut old = 0;
        let mut new = 0;
        self.pull_requests.retain(|_| {
            let keep = retained[old];
            if keep {
                index_map[old] = Some(new);
                new += 1;
            }
            old += 1;
            keep
        });
        for rows in open
            .sections
            .iter_mut()
            .flatten()
            .flat_map(|section| &mut section.pages)
        {
            rows.retain_mut(|index| {
                if let Some(new) = index_map[*index] {
                    *index = new;
                    true
                } else {
                    false
                }
            });
        }
    }

    pub(crate) fn append_open_section_page(
        &mut self,
        section: InboxSection,
        page: PullRequestPage,
    ) {
        let Some(rows) = self
            .pagination
            .open
            .as_mut()
            .and_then(|open| open.sections[section as usize].as_mut())
        else {
            return;
        };
        rows.info = PullRequestInboxPageInfo::from_page(&page);
        rows.pages.push(append_pull_request_page(
            &mut self.pull_requests,
            page.pull_requests,
        ));
    }

    pub(crate) fn show_open_sections(&mut self, visibility: InboxSections) {
        let Some(open) = &mut self.pagination.open else {
            return;
        };
        let mut pages: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut groups = HashMap::new();
        let mut total_count = 0;
        let mut total_pages = 1;
        let mut next_cursor = None;
        for section in InboxSection::ALL
            .into_iter()
            .filter(|section| visibility.shows(*section))
        {
            let Some(rows) = &open.sections[section as usize] else {
                continue;
            };
            total_count += rows
                .info
                .total_count
                .unwrap_or_else(|| rows.pages.iter().map(Vec::len).sum());
            total_pages = total_pages.max(rows.total_pages());
            next_cursor = next_cursor.or_else(|| rows.info.next_cursor.clone());
            let mut section_duplicates = HashSet::new();
            for (page, indices) in rows.pages.iter().enumerate() {
                for &index in indices {
                    if let std::collections::hash_map::Entry::Vacant(entry) = groups.entry(index) {
                        entry.insert(section);
                        pages.entry(page + 1).or_default().push(index);
                    } else if groups.get(&index) != Some(&section)
                        && section_duplicates.insert(index)
                    {
                        total_count = total_count.saturating_sub(1);
                    }
                }
            }
        }
        open.groups = groups;
        open.total_pages = total_pages;
        self.pagination.info = PullRequestInboxPageInfo {
            total_count: Some(total_count),
            next_cursor,
        };
        self.pagination.pages = pages;
        if self.pagination.current_page() > 1
            && !self
                .pagination
                .pages
                .contains_key(&self.pagination.current_page())
        {
            self.pagination.page_index = 0;
        }
    }

    pub(crate) fn visible_by_default() -> Self {
        Self {
            visible: true,
            ..Self::default()
        }
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.visible
    }

    pub(crate) fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub(crate) fn toggle_visible(&mut self) {
        self.visible = !self.visible;
    }

    pub(crate) fn mode(&self) -> PullRequestInboxMode {
        self.mode
    }

    pub(crate) fn set_mode(&mut self, mode: PullRequestInboxMode) {
        self.mode = mode;
    }

    pub(crate) fn start_loading(&mut self) {
        self.load.start();
        self.page_load.reset();
    }

    pub(crate) fn reset_load(&mut self) {
        self.load.reset();
        self.page_load.reset();
    }

    pub(crate) fn can_cache_snapshot(&self) -> bool {
        !self.load.is_loading()
            && self.load.error().is_none()
            && !self.page_load.is_loading()
            && self.page_load.error().is_none()
    }

    pub(crate) fn page_info(&self) -> &PullRequestInboxPageInfo {
        self.pagination.page_info()
    }

    /// Replaces the rows with an inbox's first page. The page index is built from the
    /// rows, so the two change together.
    pub(crate) fn install_first_page(
        &mut self,
        pull_requests: Vec<PullRequest>,
        page_info: PullRequestInboxPageInfo,
    ) {
        self.pull_requests = pull_requests;
        self.set_page_info(page_info);
    }

    pub(crate) fn set_page_info(&mut self, page_info: PullRequestInboxPageInfo) {
        self.pagination = PullRequestInboxPagination {
            info: page_info,
            pages: BTreeMap::from([(1, (0..self.pull_requests.len()).collect())]),
            page_index: 0,
            open: None,
        };
    }

    pub(crate) fn record_page(
        &mut self,
        page: usize,
        pull_requests: Vec<PullRequest>,
        page_info: PullRequestInboxPageInfo,
    ) {
        let last_loaded = self.pagination.last_loaded_page();
        let row_indices = append_pull_request_page(&mut self.pull_requests, pull_requests);
        if !row_indices.is_empty() || page_info.has_next_page() {
            self.pagination.pages.insert(page, row_indices);
        }
        if page > last_loaded
            && (page == last_loaded + 1 || self.pagination.pages.contains_key(&page))
        {
            self.pagination.info = page_info;
        }
    }

    pub(crate) fn page_row_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.pagination
            .pages
            .get(&self.pagination.current_page())
            .into_iter()
            .flatten()
            .copied()
            .chain(self.unpaged_row_indices())
    }

    pub(crate) fn loaded_row_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.pagination
            .pages
            .values()
            .flatten()
            .copied()
            .chain(self.unpaged_row_indices())
    }

    fn unpaged_row_indices(&self) -> std::ops::Range<usize> {
        if self.pagination.pages.is_empty() && !self.pagination.has_open_sections() {
            0..self.pull_requests.len()
        } else {
            0..0
        }
    }

    pub(crate) fn clear_rows(&mut self) {
        self.pagination = PullRequestInboxPagination::default();
        self.pull_requests.clear();
        self.pending_open_refresh = None;
    }

    pub(crate) fn total_count(&self) -> Option<usize> {
        self.page_info().total_count
    }

    pub(crate) fn has_next_page(&self) -> bool {
        self.page_info().has_next_page()
    }

    pub(crate) fn next_page_cursor(&self) -> Option<PullRequestPageCursor> {
        self.page_info().next_cursor.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_total_count_needs_rows_or_the_page_after_the_last_loaded_one() {
        let pagination = PullRequestInboxPagination::default();

        assert_eq!(
            pagination.rest_total_count(3, 4),
            Some(2 * PULL_REQUEST_INBOX_PAGE_SIZE + 4)
        );
        assert_eq!(
            pagination.rest_total_count(2, 0),
            Some(PULL_REQUEST_INBOX_PAGE_SIZE)
        );
        assert_eq!(pagination.rest_total_count(3, 0), None);
    }

    fn page_info(
        total_count: Option<usize>,
        next: Option<PullRequestPageCursor>,
    ) -> PullRequestInboxPageInfo {
        PullRequestInboxPageInfo {
            total_count,
            next_cursor: next,
        }
    }

    fn pagination(
        pages: impl IntoIterator<Item = (usize, Vec<usize>)>,
        info: PullRequestInboxPageInfo,
    ) -> PullRequestInboxPagination {
        PullRequestInboxPagination {
            info,
            pages: pages.into_iter().collect(),
            ..Default::default()
        }
    }

    #[test]
    fn total_pages_stop_at_the_last_loaded_page_without_a_next_page() {
        let pagination = pagination([(1, vec![0]), (2, vec![1])], page_info(Some(500), None));

        assert_eq!(pagination.total_pages(Some(500)), 2);
    }

    #[test]
    fn total_pages_follow_the_known_count_but_reach_past_the_last_loaded_page() {
        let pagination = pagination(
            [(1, vec![0])],
            page_info(None, Some(PullRequestPageCursor::RestPage(2))),
        );

        assert_eq!(pagination.total_pages(None), 2);
        assert_eq!(
            pagination.total_pages(Some(5 * PULL_REQUEST_INBOX_PAGE_SIZE)),
            5
        );
    }

    #[test]
    fn search_total_pages_stop_at_github_s_thousand_result_limit() {
        let pagination = pagination(
            [(1, vec![0])],
            page_info(None, Some(PullRequestPageCursor::GraphQl("cursor".into()))),
        );

        assert_eq!(
            pagination.total_pages(Some(5_000)),
            1_000_usize.div_ceil(PULL_REQUEST_INBOX_PAGE_SIZE)
        );
    }

    #[test]
    fn section_total_pages_count_the_rows_still_to_load_up_to_the_search_limit() {
        let full_page = (0..PULL_REQUEST_INBOX_PAGE_SIZE).collect::<Vec<_>>();
        let section = |total_count, next: bool| SectionPages {
            pages: vec![full_page.clone()],
            info: page_info(
                total_count,
                next.then(|| PullRequestPageCursor::GraphQl("cursor".into())),
            ),
            refreshed_at: Instant::now(),
        };

        assert_eq!(section(Some(5_000), false).total_pages(), 1);
        assert_eq!(
            section(Some(3 * PULL_REQUEST_INBOX_PAGE_SIZE + 1), true).total_pages(),
            4
        );
        assert_eq!(
            section(Some(5_000), true).total_pages(),
            1_000_usize.div_ceil(PULL_REQUEST_INBOX_PAGE_SIZE)
        );
        assert_eq!(section(None, true).total_pages(), 2);
    }

    #[test]
    fn page_containing_prefers_the_current_page() {
        let mut pagination = pagination([(1, vec![0, 1]), (2, vec![1, 2])], page_info(None, None));
        assert_eq!(pagination.page_containing(1), Some(1));

        assert!(pagination.select_page(2));
        assert_eq!(pagination.page_containing(1), Some(2));
        assert_eq!(pagination.page_containing(0), Some(1));
        assert_eq!(pagination.page_containing(9), None);
        assert!(!pagination.select_page(3));
    }
}
