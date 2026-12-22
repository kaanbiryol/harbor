mod local;
mod panel;

use gpui::{ClipboardItem, Context, Window};

use crate::actions::*;
use crate::workspace::{AppView, MainView};

impl AppView {
    pub(super) fn select_next(
        &mut self,
        _: &SelectNextPullRequest,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.main_view == MainView::ForYou {
            self.step_for_you(1, cx);
            return;
        }
        let visible_indices = self.visible_pull_request_indices();
        if !visible_indices.is_empty() {
            let selected = self.selected_pull_request_index();
            let current_position = visible_indices
                .iter()
                .position(|index| Some(*index) == selected)
                .unwrap_or(visible_indices.len().saturating_sub(1));
            let next = visible_indices[(current_position + 1) % visible_indices.len()];
            self.select_pull_request(next, cx);
        } else if self.has_active_pull_request_filters() {
            self.set_status("No pull requests match filters".to_string(), cx);
        } else {
            self.set_status("No pull requests to select".to_string(), cx);
        }
    }

    pub(super) fn select_previous(
        &mut self,
        _: &SelectPreviousPullRequest,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.main_view == MainView::ForYou {
            self.step_for_you(-1, cx);
            return;
        }
        let visible_indices = self.visible_pull_request_indices();
        if !visible_indices.is_empty() {
            let selected = self.selected_pull_request_index();
            let current_position = visible_indices
                .iter()
                .position(|index| Some(*index) == selected)
                .unwrap_or(0);
            let previous_position = if current_position == 0 {
                visible_indices.len() - 1
            } else {
                current_position - 1
            };
            self.select_pull_request(visible_indices[previous_position], cx);
        } else if self.has_active_pull_request_filters() {
            self.set_status("No pull requests match filters".to_string(), cx);
        } else {
            self.set_status("No pull requests to select".to_string(), cx);
        }
    }

    pub(super) fn refresh_view(&mut self, _: &RefreshView, _: &mut Window, cx: &mut Context<Self>) {
        self.retry_account_lookup(cx);
        if self.is_pull_request_open() {
            self.update_detail(cx, |detail, cx| detail.refresh_selected_pull_request(cx));
            return;
        }
        match self.main_view {
            MainView::ForYou => self.refresh_for_you(cx),
            MainView::Actions => self.refresh_repository_actions(cx),
            MainView::PullRequests => {
                if !self.pull_request_inbox.load.is_loading() {
                    self.reload_pull_request_inbox(cx);
                }
            }
        }
    }

    pub(super) fn open_in_browser(
        &mut self,
        _: &OpenPullRequestInBrowser,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pr) = self.selected_pull_request(cx) else {
            self.set_status("No pull request selected".to_string(), cx);
            return;
        };

        let url = pr.url.clone();
        cx.open_url(&url);
    }

    pub(in crate::workspace) fn copy_to_clipboard(
        &mut self,
        text: String,
        description: &str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_status(format!("Copied {description}"), cx);
    }

    pub(in crate::workspace) fn open_pull_request_at(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(pr) = self.pull_request_inbox.rows().get(index) else {
            return;
        };
        cx.open_url(&pr.url);
    }

    pub(in crate::workspace) fn copy_pull_request_link_at(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(pr) = self.pull_request_inbox.rows().get(index) {
            let description = format!("link to PR #{}", pr.number);
            self.copy_to_clipboard(pr.url.clone(), &description, cx);
        }
    }

    pub(in crate::workspace) fn copy_pull_request_branch_at(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(pr) = self.pull_request_inbox.rows().get(index) {
            let description = format!("branch {}", pr.head_ref);
            self.copy_to_clipboard(pr.head_ref.clone(), &description, cx);
        }
    }

    pub(in crate::workspace) fn checkout_pull_request_at(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.pull_request_inbox.rows().len() {
            return;
        }
        self.select_pull_request(index, cx);
        self.checkout_pr(&CheckoutPullRequest, window, cx);
    }

    /// Opens a pull request link as one of the inbox rows when it is loaded, and in the
    /// browser otherwise.
    pub(in crate::workspace) fn open_link(&mut self, url: &str, cx: &mut Context<Self>) {
        let loaded_index = pull_request_link_base(url).and_then(|link| {
            self.pull_request_inbox
                .rows()
                .iter()
                .position(|pull_request| {
                    pull_request_link_base(&pull_request.url)
                        .is_some_and(|url| url.eq_ignore_ascii_case(link))
                })
        });
        match loaded_index {
            Some(index) => self.select_pull_request(index, cx),
            // Descriptions and comments come from anyone who can comment, and other schemes
            // can launch local apps or files.
            None if is_web_or_mail_link(url) => cx.open_url(url),
            None => self.set_status(format!("Harbor only opens web and mail links: {url}"), cx),
        }
    }

    pub(in crate::workspace) fn open_selected_pull_request(
        &mut self,
        _: &OpenSelectedPullRequest,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_main_view_open(MainView::ForYou) {
            if let Some(index) = self.account.for_you.selected_index() {
                self.open_for_you_pull_request(index, cx);
            }
            return;
        }
        if self.pull_request_inbox.is_visible()
            && let Some(pull_request) = self.selected_pull_request(cx).cloned()
        {
            self.open_pull_request_value(pull_request, cx);
        }
    }
}

/// The `.../pull/<number>` prefix of a pull request URL, without the tab,
/// query or fragment that may follow it.
fn pull_request_link_base(url: &str) -> Option<&str> {
    let number_start = url.find("/pull/")? + "/pull/".len();
    let digits = url[number_start..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    let end = number_start + digits;
    let boundary = url[end..].chars().next();
    (digits > 0 && matches!(boundary, None | Some('/' | '#' | '?'))).then(|| &url[..end])
}

fn is_web_or_mail_link(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        ["http", "https", "mailto"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_request_link_base_drops_tabs_queries_and_fragments() {
        let base = Some("https://github.com/acme/app/pull/12");
        assert_eq!(
            pull_request_link_base("https://github.com/acme/app/pull/12"),
            base
        );
        assert_eq!(
            pull_request_link_base("https://github.com/acme/app/pull/12/files"),
            base
        );
        assert_eq!(
            pull_request_link_base("https://github.com/acme/app/pull/12#issuecomment-1"),
            base
        );
        assert_eq!(
            pull_request_link_base("https://github.com/acme/app/pull/123"),
            Some("https://github.com/acme/app/pull/123")
        );
        assert_eq!(
            pull_request_link_base("https://github.com/acme/app/pull/12x"),
            None
        );
        assert_eq!(
            pull_request_link_base("https://github.com/acme/app/issues/12"),
            None
        );
    }
}
