#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) enum LoadStatus {
    #[default]
    Idle,
    Loading,
    Loaded,
    Failed(String),
}

impl LoadStatus {
    pub(crate) fn start(&mut self) {
        *self = Self::Loading;
    }

    pub(crate) fn succeed(&mut self) {
        *self = Self::Loaded;
    }

    pub(crate) fn fail(&mut self, error: impl Into<String>) {
        *self = Self::Failed(error.into());
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::Idle;
    }

    pub(crate) fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    pub(crate) fn is_loaded(&self) -> bool {
        matches!(self, Self::Loaded)
    }

    pub(crate) fn should_load(&self) -> bool {
        !self.is_loading() && !self.is_finished()
    }

    pub(crate) fn is_finished(&self) -> bool {
        matches!(self, Self::Loaded | Self::Failed(_))
    }

    pub(crate) fn error(&self) -> Option<&str> {
        match self {
            Self::Failed(error) => Some(error),
            Self::Idle | Self::Loading | Self::Loaded => None,
        }
    }

    pub(crate) fn clear_error(&mut self) {
        if matches!(self, Self::Failed(_)) {
            self.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_status_transitions_and_error_access() {
        let mut status = LoadStatus::default();
        assert!(!status.is_loading());
        assert!(!status.is_loaded());
        assert_eq!(status.error(), None);

        status.start();
        assert!(status.is_loading());
        assert!(!status.is_finished());

        status.fail("network");
        assert!(!status.is_loading());
        assert!(status.is_finished());
        assert_eq!(status.error(), Some("network"));

        status.succeed();
        assert!(status.is_loaded());
        assert_eq!(status.error(), None);

        status.reset();
        assert_eq!(status, LoadStatus::Idle);
    }
}
