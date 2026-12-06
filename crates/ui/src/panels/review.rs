mod diff_preview;

#[cfg(test)]
use diff_preview::ReviewDiffPreviewLine;
pub(crate) use diff_preview::{
    ReviewDiffPreview, render_review_diff_preview, review_thread_diff_preview,
    review_thread_line_label, review_thread_suggestion_context,
};

#[cfg(test)]
mod tests;
