use std::collections::VecDeque;

use chrono::{DateTime, Utc};
use gpui::SharedString;

const ERROR_LOG_CAPACITY: usize = 50;

#[derive(Clone, Debug)]
pub(crate) struct ErrorLogEntry {
    pub(crate) id: u64,
    pub(crate) message: SharedString,
    pub(crate) at: DateTime<Utc>,
}

impl ErrorLogEntry {
    /// Splits "Failed to approve pull request: github said no" into the action and its reason.
    pub(crate) fn title_and_detail(&self) -> (&str, Option<&str>) {
        match self.message.split_once(": ") {
            Some((title, detail)) if !detail.trim().is_empty() => (title, Some(detail)),
            _ => (&self.message, None),
        }
    }
}

/// Recent failures, newest first, so the status bar can list them in one place.
#[derive(Default)]
pub(crate) struct ErrorLog {
    entries: VecDeque<ErrorLogEntry>,
    next_id: u64,
    unseen: usize,
}

impl ErrorLog {
    pub(crate) fn push(&mut self, message: impl Into<SharedString>, at: DateTime<Utc>) {
        self.entries.push_front(ErrorLogEntry {
            id: self.next_id,
            message: message.into(),
            at,
        });
        self.next_id += 1;
        self.entries.truncate(ERROR_LOG_CAPACITY);
        self.unseen = (self.unseen + 1).min(self.entries.len());
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = &ErrorLogEntry> {
        self.entries.iter()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn unseen(&self) -> usize {
        self.unseen
    }

    pub(crate) fn mark_seen(&mut self) {
        self.unseen = 0;
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.unseen = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_newest_first_and_caps_the_log() {
        let mut log = ErrorLog::default();
        for index in 0..ERROR_LOG_CAPACITY + 5 {
            log.push(format!("error {index}"), Utc::now());
        }

        assert_eq!(log.len(), ERROR_LOG_CAPACITY);
        assert_eq!(log.unseen(), ERROR_LOG_CAPACITY);
        let newest = log.entries().next().map(|entry| entry.message.to_string());
        assert_eq!(newest.as_deref(), Some("error 54"));

        log.mark_seen();
        assert_eq!(log.unseen(), 0);
        log.clear();
        assert!(log.is_empty());
    }

    #[test]
    fn splits_the_action_from_its_reason() {
        let mut log = ErrorLog::default();
        log.push(
            "Failed to approve pull request: Can not approve your own pull request",
            Utc::now(),
        );
        log.push("Stack is blocked", Utc::now());
        let entries = log.entries().collect::<Vec<_>>();

        assert_eq!(entries[0].title_and_detail(), ("Stack is blocked", None));
        assert_eq!(
            entries[1].title_and_detail(),
            (
                "Failed to approve pull request",
                Some("Can not approve your own pull request")
            )
        );
    }
}
