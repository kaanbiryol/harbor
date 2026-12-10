use std::collections::HashMap;

use crate::{DiffFile, ReviewCommentPosition, ReviewSide, ReviewThread};

use crate::diff::DiffLine;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ReviewThreadAnchor {
    side: ReviewSide,
    line: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ReviewThreadIndex {
    threads_by_path: HashMap<String, HashMap<ReviewThreadAnchor, Vec<usize>>>,
}

impl ReviewThreadIndex {
    pub fn new(review_threads: &[ReviewThread]) -> Self {
        let mut index = Self::default();
        for (thread_index, thread) in review_threads.iter().enumerate() {
            if thread.is_outdated {
                continue;
            }
            if let Some(range) = thread.range.as_ref() {
                index.insert(
                    &range.path,
                    ReviewThreadAnchor {
                        side: range.side,
                        line: range.line,
                    },
                    thread_index,
                );
                continue;
            }

            let Some(position) = thread
                .comments
                .iter()
                .find_map(|comment| comment.position.as_ref())
            else {
                continue;
            };
            let Some(anchor) = review_comment_anchor(position) else {
                continue;
            };
            index.insert(&position.path, anchor, thread_index);
            if normalize_path(&position.path) != normalize_path(&thread.path) {
                index.insert(&thread.path, anchor, thread_index);
            }
        }
        index
    }

    pub fn for_each_thread_for_line<T>(
        &self,
        file: &DiffFile,
        line: &DiffLine<T>,
        mut visit: impl FnMut(usize),
    ) {
        let anchors = [
            line.old_line.map(|line| ReviewThreadAnchor {
                side: ReviewSide::Left,
                line,
            }),
            line.new_line.map(|line| ReviewThreadAnchor {
                side: ReviewSide::Right,
                line,
            }),
        ];
        let paths = [Some(file.path.as_str()), file.previous_path.as_deref()];
        let mut groups: [&[usize]; 4] = [&[]; 4];
        let mut group_count = 0;
        for path in paths.into_iter().flatten() {
            for anchor in anchors.into_iter().flatten() {
                groups[group_count] = self.thread_indices(path, anchor);
                group_count += 1;
            }
        }

        let mut positions = [0; 4];
        loop {
            let next = groups[..group_count]
                .iter()
                .enumerate()
                .filter_map(|(group, indices)| indices.get(positions[group]).copied())
                .min();
            let Some(next) = next else {
                break;
            };
            visit(next);
            for (group, indices) in groups[..group_count].iter().enumerate() {
                while indices.get(positions[group]) == Some(&next) {
                    positions[group] += 1;
                }
            }
        }
    }

    fn insert(&mut self, path: &str, anchor: ReviewThreadAnchor, thread_index: usize) {
        self.threads_by_path
            .entry(normalize_path(path).to_string())
            .or_default()
            .entry(anchor)
            .or_default()
            .push(thread_index);
    }

    fn thread_indices(&self, path: &str, anchor: ReviewThreadAnchor) -> &[usize] {
        self.threads_by_path
            .get(normalize_path(path))
            .and_then(|threads_by_anchor| threads_by_anchor.get(&anchor))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}

fn review_comment_anchor(position: &ReviewCommentPosition) -> Option<ReviewThreadAnchor> {
    match position.side {
        ReviewSide::Left => {
            position
                .original_line
                .or(position.line)
                .map(|line| ReviewThreadAnchor {
                    side: ReviewSide::Left,
                    line,
                })
        }
        ReviewSide::Right => position
            .line
            .map(|line| ReviewThreadAnchor {
                side: ReviewSide::Right,
                line,
            })
            .or_else(|| {
                position.original_line.map(|line| ReviewThreadAnchor {
                    side: ReviewSide::Left,
                    line,
                })
            }),
    }
}

/// Matches a review path against a diff file, ignoring `a/` and `b/` prefixes and following renames.
pub fn file_path_matches(file: &DiffFile, path: &str) -> bool {
    path_matches(&file.path, path)
        || file
            .previous_path
            .as_deref()
            .is_some_and(|previous_path| path_matches(previous_path, path))
}

fn path_matches(expected: &str, candidate: &str) -> bool {
    normalize_path(expected) == normalize_path(candidate)
}

fn normalize_path(path: &str) -> &str {
    path.strip_prefix("a/")
        .or_else(|| path.strip_prefix("b/"))
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use crate::{
        DiffFile, FileStatus, FileViewedState, ReviewComment, ReviewCommentPosition,
        ReviewCommentRange, ReviewSide, ReviewThread, ReviewThreadState,
    };
    use chrono::{DateTime, Utc};

    use crate::diff::parse_unified_diff;

    use super::*;

    fn matching_lines(
        file: &DiffFile,
        patch: &str,
        threads: &[ReviewThread],
    ) -> Vec<(usize, usize)> {
        let diff = parse_unified_diff(patch);
        let index = ReviewThreadIndex::new(threads);
        let mut matches = Vec::new();
        for (line_index, line) in diff.hunks.iter().flat_map(|hunk| &hunk.lines).enumerate() {
            index.for_each_thread_for_line(file, line, |thread_index| {
                matches.push((line_index, thread_index));
            });
        }
        matches
    }

    #[test]
    fn anchors_right_side_thread_to_added_line() {
        let file = test_file("src/lib.rs");
        let thread = review_thread(
            "thread-1",
            "src/lib.rs",
            ReviewSide::Right,
            Some(2),
            Some(1),
        );

        assert_eq!(
            matching_lines(
                &file,
                "@@ -1,2 +1,3 @@\n context\n+added\n unchanged\n",
                &[thread]
            ),
            [(1, 0)]
        );
    }

    #[test]
    fn outdated_threads_stay_off_the_current_diff() {
        let file = test_file("src/lib.rs");
        let thread = ReviewThread {
            is_outdated: true,
            ..review_thread("thread-1", "src/lib.rs", ReviewSide::Right, None, Some(2))
        };

        assert!(
            matching_lines(
                &file,
                "@@ -1,2 +1,3 @@\n context\n+added\n unchanged\n",
                &[thread]
            )
            .is_empty()
        );
    }

    #[test]
    fn anchors_left_side_thread_to_removed_line() {
        let file = test_file("src/lib.rs");
        let thread = review_thread("thread-1", "src/lib.rs", ReviewSide::Left, None, Some(10));

        assert_eq!(
            matching_lines(&file, "@@ -10,2 +10,1 @@\n-removed\n context\n", &[thread]),
            [(0, 0)]
        );
    }

    #[test]
    fn anchors_left_side_thread_range_to_removed_line() {
        let file = test_file("src/lib.rs");
        let mut thread = review_thread("thread-1", "src/lib.rs", ReviewSide::Left, None, Some(11));
        thread.range = Some(ReviewCommentRange {
            path: "src/lib.rs".to_string(),
            line: 11,
            side: ReviewSide::Left,
            start_line: None,
            start_side: None,
        });

        assert_eq!(
            matching_lines(&file, "@@ -11 +11,0 @@\n-removed\n", &[thread]),
            [(0, 0)]
        );
    }

    #[test]
    fn review_thread_index_matches_renamed_files_without_duplicates() {
        let mut file = test_file("src/new.rs");
        file.previous_path = Some("src/old.rs".to_string());
        let thread = review_thread(
            "thread-1",
            "src/old.rs",
            ReviewSide::Right,
            Some(1),
            Some(1),
        );

        assert_eq!(
            matching_lines(&file, "@@ -1 +1 @@\n context\n", &[thread]),
            [(0, 0)]
        );
    }

    #[test]
    fn skips_threads_for_other_files() {
        let file = test_file("src/lib.rs");
        let thread = review_thread(
            "thread-1",
            "src/other.rs",
            ReviewSide::Right,
            Some(2),
            Some(1),
        );

        assert_eq!(
            matching_lines(&file, "@@ -1 +1,2 @@\n context\n+added\n", &[thread]),
            []
        );
    }

    fn test_file(path: &str) -> DiffFile {
        DiffFile {
            path: path.to_string(),
            previous_path: None,
            status: FileStatus::Modified,
            additions: 1,
            deletions: 1,
            changes: 2,
            patch: None,
            viewed_state: FileViewedState::Unviewed,
        }
    }

    fn review_thread(
        id: &str,
        path: &str,
        side: ReviewSide,
        line: Option<u32>,
        original_line: Option<u32>,
    ) -> ReviewThread {
        ReviewThread {
            comments_complete: true,
            is_outdated: false,
            id: id.to_string(),
            path: path.to_string(),
            range: None,
            state: ReviewThreadState::Unresolved,
            comments: vec![ReviewComment {
                id: format!("{id}-comment"),
                url: None,
                pull_request_review_id: None,
                pull_request_review_node_id: None,
                author: "maria".to_string(),
                author_avatar_url: None,
                body: "Please check this line.".to_string(),
                created_at: test_time(),
                updated_at: None,
                position: Some(ReviewCommentPosition {
                    path: path.to_string(),
                    line,
                    original_line,
                    side,
                }),
                viewer_did_author: false,
                viewer_can_update: false,
                viewer_can_delete: false,
                viewer_can_react: true,
                reactions: Vec::new(),
            }],
        }
    }

    fn test_time() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-05-01T10:00:00Z")
            .expect("valid test timestamp")
            .with_timezone(&Utc)
    }
}
