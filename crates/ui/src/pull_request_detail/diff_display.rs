use std::{collections::VecDeque, sync::Arc};

use crate::gpui_component::highlighter::HighlightTheme;
use futures::stream::{FuturesUnordered, StreamExt};
use gpui::{AppContext, AsyncApp, Context, ScrollHandle, Task, WeakEntity};
use harbor_domain::{DiffFile, preferences::AppPreferences};

use crate::{
    async_updates::SessionUpdateExt,
    diff::{ParsedDiff, parse_unified_diff_with_syntax},
    pull_request_detail::{
        PullRequestDetailCacheKey, PullRequestDetailView, panels::hint_diff_row_heights,
    },
};

#[derive(Default)]
pub(crate) struct DiffDisplayState {
    source: Option<Arc<Vec<Option<ParsedDiff>>>>,
    width_task: Option<Task<()>>,
    pub(crate) columns: usize,
    pub(crate) horizontal_scroll: ScrollHandle,
}

impl PullRequestDetailView {
    pub(crate) fn prepare_diff_display(&mut self, cx: &mut Context<Self>) {
        if self.context.preferences.wrap_diff_lines {
            self.diff_display.width_task = None;
            self.diff_display.source = None;
            self.diff_display.columns = 0;
            self.diff_display
                .horizontal_scroll
                .set_offset(Default::default());
            return;
        }

        let diffs = self.selected.detail.shared_diffs();
        if self
            .diff_display
            .source
            .as_ref()
            .is_some_and(|source| Arc::ptr_eq(source, &diffs))
        {
            return;
        }
        self.diff_display.source = Some(diffs.clone());
        self.diff_display.columns = 0;
        let task = cx.background_spawn(async move {
            diffs
                .iter()
                .flatten()
                .flat_map(|diff| &diff.hunks)
                .flat_map(|hunk| &hunk.lines)
                .map(|line| unwrapped_line_columns(&line.text))
                .max()
                .unwrap_or(0)
        });
        self.diff_display.width_task = Some(cx.spawn(async move |this, cx| {
            let columns = task.await;
            if let Err(error) = this.update(cx, |view, cx| {
                view.diff_display.columns = columns;
                view.diff_display.width_task = None;
                cx.notify();
            }) {
                tracing::warn!(%error, "failed to update horizontal diff extent");
            }
        }));
    }

    pub(super) async fn highlight_diff_files_progressively(
        this: &WeakEntity<Self>,
        cx: &mut AsyncApp,
        detail_key: PullRequestDetailCacheKey,
        commit_sha: Option<String>,
        files: Vec<DiffFile>,
        highlight_theme: Arc<HighlightTheme>,
    ) {
        let mut syntax_updated = false;
        let mut pending_files = files
            .into_iter()
            .enumerate()
            .filter_map(|(file_index, file)| {
                file.patch.clone().map(|patch| (file_index, file, patch))
            })
            .collect::<VecDeque<_>>();
        let mut tasks = FuturesUnordered::new();

        while tasks.len() < SYNTAX_HIGHLIGHT_CONCURRENCY {
            let Some((file_index, file, patch)) = pending_files.pop_front() else {
                break;
            };
            tasks.push(spawn_diff_syntax_task(
                cx,
                detail_key.clone(),
                commit_sha.clone(),
                file_index,
                file,
                patch,
                highlight_theme.clone(),
            ));
        }

        while let Some(update) = tasks.next().await {
            if let Some((file_index, file, patch)) = pending_files.pop_front() {
                tasks.push(spawn_diff_syntax_task(
                    cx,
                    detail_key.clone(),
                    commit_sha.clone(),
                    file_index,
                    file,
                    patch,
                    highlight_theme.clone(),
                ));
            }
            let Some(updated) = this
                .update_or_log(
                    cx,
                    "failed to update pull request syntax highlight state",
                    move |view, cx| view.apply_pull_request_file_syntax(update, cx),
                )
                .flatten()
            else {
                return;
            };
            syntax_updated |= updated;
        }

        if syntax_updated && commit_sha.is_none() {
            this.update_or_log(
                cx,
                "failed to cache pull request syntax highlight state",
                move |view, cx| {
                    if view.diff_syntax_target_matches(&detail_key, None) {
                        view.cache_current_pull_request_detail_snapshot(cx);
                    }
                },
            );
        }
    }

    fn apply_pull_request_file_syntax(
        &mut self,
        update: DiffSyntaxUpdate,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if !self.diff_syntax_target_matches(&update.detail_key, update.commit_sha.as_deref()) {
            return None;
        }
        let file = self.selected.detail.files().get(update.file_index)?;
        if file.path != update.file_path
            || file.patch.as_deref() != Some(update.expected_patch.as_str())
        {
            return None;
        }

        if self
            .selected
            .detail
            .replace_parsed_diff(update.file_index, update.highlighted_diff)
        {
            cx.notify();
            Some(true)
        } else {
            None
        }
    }

    fn diff_syntax_target_matches(
        &self,
        detail_key: &PullRequestDetailCacheKey,
        commit_sha: Option<&str>,
    ) -> bool {
        self.selected_pull_request_matches(detail_key)
            && self.selected.active_commit_sha.as_deref() == commit_sha
    }

    pub(crate) fn apply_display_preferences(
        &mut self,
        previous: &AppPreferences,
        cx: &mut Context<Self>,
    ) {
        let preferences = &self.context.preferences;
        let wrap_changed = previous.wrap_diff_lines != preferences.wrap_diff_lines;
        let font_changed = previous.code_font_size != preferences.code_font_size;
        if wrap_changed {
            self.prepare_diff_display(cx);
        }
        if wrap_changed || font_changed {
            let scroll = self.diff_list_state.logical_scroll_top();
            self.diff_list_state
                .splice(0..self.diff_list_items.len(), self.diff_list_items.len());
            hint_diff_row_heights(
                &self.diff_list_state,
                self.context.preferences.code_font_size,
            );
            self.diff_list_state.scroll_to(scroll);
        }
    }
}

fn unwrapped_line_columns(text: &str) -> usize {
    // UTF-8 byte counts conservatively cover wide fallback glyphs; tabs need extra space.
    text.bytes()
        .map(|byte| if byte == b'\t' { 8 } else { 1 })
        .sum()
}

const SYNTAX_HIGHLIGHT_CONCURRENCY: usize = 4;

struct DiffSyntaxUpdate {
    detail_key: PullRequestDetailCacheKey,
    commit_sha: Option<String>,
    file_index: usize,
    file_path: String,
    expected_patch: String,
    highlighted_diff: ParsedDiff,
}

fn spawn_diff_syntax_task(
    cx: &mut AsyncApp,
    detail_key: PullRequestDetailCacheKey,
    commit_sha: Option<String>,
    file_index: usize,
    file: DiffFile,
    patch: String,
    highlight_theme: Arc<HighlightTheme>,
) -> Task<DiffSyntaxUpdate> {
    cx.background_spawn(async move {
        let file_path = file.path.clone();
        let expected_patch = patch.clone();
        let highlighted_diff = parse_unified_diff_with_syntax(&file, &patch, &highlight_theme);

        DiffSyntaxUpdate {
            detail_key,
            commit_sha,
            file_index,
            file_path,
            expected_patch,
            highlighted_diff,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::AppView;

    #[gpui::test]
    async fn long_diffs_scroll_horizontally_and_return_to_wrapping(cx: &mut gpui::TestAppContext) {
        use crate::{
            actions::{CloseSettings, OpenSettings, PanelTab},
            pull_request_detail::panels::diff_line_height,
            test_fixtures::{diff_file, pull_request},
            workspace::test_support::{FakeGitHubApi, open_workspace_window},
        };
        use gpui::test::TestWindowExt;
        use harbor_domain::FileStatus;
        let (view, cx) = open_workspace_window(cx, |window, cx| {
            cx.new(|cx| {
                AppView::new_with_github_api(Arc::new(FakeGitHubApi::default()), window, cx)
            })
        });
        let patch = format!(
            "@@ -0,0 +1,10000 @@\n{}",
            format!("+{}\n", "long line ".repeat(40)).repeat(10_000)
        );
        let parsed = crate::diff::parse_unified_diff(&patch);
        let started = std::time::Instant::now();
        let width_task = view.update(cx, |view, cx| {
            view.set_inbox_rows(vec![pull_request()], cx);
            view.pull_request_inbox.set_visible(false);
            view.update_detail(cx, |detail, _| {
                detail.active_tab = PanelTab::Diff;
            });
            view.update_detail(cx, |detail, _| {
                detail.selected.detail.replace_diff_files(
                    vec![diff_file("src/lib.rs", FileStatus::Added)],
                    vec![Some(parsed)],
                );
            });
            assert!(view.preferences.value.wrap_diff_lines);
            view.preferences.value.wrap_diff_lines = false;
            view.sync_detail_context(cx);
            view.update_detail(cx, |detail, cx| {
                detail.sync_diff_list_items(cx);
            });
            cx.notify();
            view.update_detail(cx, |detail, _| {
                detail
                    .diff_display
                    .width_task
                    .take()
                    .expect("background width task")
            })
        });
        width_task.await;
        eprintln!(
            "10k-line horizontal diff preparation: {:?}",
            started.elapsed()
        );
        cx.refresh().expect("render horizontal diff");
        let viewport = cx
            .debug_bounds("diff-horizontal-viewport")
            .expect("diff viewport");
        view.read_with(cx, |view, cx| {
            assert!(
                view.detail
                    .read(cx)
                    .diff_display
                    .horizontal_scroll
                    .max_offset()
                    .x
                    > gpui::px(0.0)
            )
        });
        for horizontal_delta in [0.0, -8.0] {
            cx.simulate_event(gpui::ScrollEvent {
                position: viewport.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(
                    gpui::px(horizontal_delta),
                    gpui::px(-120.0),
                )),
                touch_phase: gpui::TouchPhase::Started,
                ..Default::default()
            });
            cx.refresh().expect("scroll vertically");
            view.read_with(cx, |view, cx| {
                assert!(
                    view.detail
                        .read(cx)
                        .diff_list_state
                        .logical_scroll_top()
                        .item_ix
                        > 0
                );
                assert_eq!(
                    view.detail
                        .read(cx)
                        .diff_display
                        .horizontal_scroll
                        .offset()
                        .x,
                    gpui::px(0.0)
                );
            });
        }

        cx.simulate_event(gpui::ScrollEvent {
            position: viewport.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(-200.0), gpui::px(0.0))),
            touch_phase: gpui::TouchPhase::Started,
            ..Default::default()
        });
        cx.refresh().expect("scroll horizontal diff");
        view.read_with(cx, |view, cx| {
            assert!(
                view.detail
                    .read(cx)
                    .diff_display
                    .horizontal_scroll
                    .offset()
                    .x
                    < gpui::px(0.0)
            )
        });
        view.update(cx, |view, cx| {
            view.update_detail(cx, |detail, _| {
                detail.diff_list_state.scroll_to(gpui::ListOffset {
                    item_ix: 500,
                    offset_in_item: gpui::px(0.0),
                });
            });
            cx.notify();
        });
        cx.refresh().expect("scroll to review position");
        view.update(cx, |view, cx| {
            view.update_preferences(|preferences| preferences.code_font_size = 18.0, cx)
        });
        cx.refresh().expect("resize code font");
        view.read_with(cx, |view, cx| {
            assert_eq!(
                view.detail
                    .read(cx)
                    .diff_list_state
                    .logical_scroll_top()
                    .item_ix,
                500
            )
        });

        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            view.update(cx, |view, cx| view.open_settings(&OpenSettings, window, cx));
        });
        cx.refresh().expect("render settings");
        let wrap_switch = cx.update(|window, _| window.find("settings-wrap-diff-lines"));
        assert_eq!(wrap_switch.checked(), Some(false));
        cx.simulate_click(wrap_switch.bounds().center(), gpui::Modifiers::none());
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.close_settings(&CloseSettings, window, cx)
            });
        });
        cx.refresh().expect("render wrapped diff");
        view.read_with(cx, |view, cx| {
            assert!(view.preferences.value.wrap_diff_lines);
            assert_eq!(
                view.detail
                    .read(cx)
                    .diff_list_state
                    .logical_scroll_top()
                    .item_ix,
                500
            );
            assert_eq!(
                view.detail
                    .read(cx)
                    .diff_display
                    .horizontal_scroll
                    .offset()
                    .x,
                gpui::px(0.0)
            );
            assert_eq!(
                view.detail
                    .read(cx)
                    .diff_display
                    .horizontal_scroll
                    .max_offset()
                    .x,
                gpui::px(0.0)
            );
            let line = view
                .detail
                .read(cx)
                .diff_list_state
                .bounds_for_item(500)
                .expect("wrapped line");
            assert!(line.size.height > diff_line_height(view.preferences.value.code_font_size));
        });
    }

    #[test]
    fn horizontal_extent_accounts_for_tabs_and_wide_characters() {
        assert_eq!(unwrapped_line_columns("plain"), 5);
        assert_eq!(unwrapped_line_columns("\tx"), 9);
        assert!(unwrapped_line_columns("界") >= 2);
    }
}
