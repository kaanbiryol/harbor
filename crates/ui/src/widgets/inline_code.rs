use gpui::{HighlightStyle, SharedString, StyledText, hsla};

use crate::{markdown::split_inline_code, visual::font};

/// Renders `text` with its backtick spans shown as inline code.
pub(crate) fn inline_code_text(text: &str) -> StyledText {
    let (plain, code_ranges) = split_inline_code(text);
    let code_style = HighlightStyle {
        background_color: Some(hsla(0., 0., 1., 0.08)),
        ..HighlightStyle::default()
    };
    let mono_font = SharedString::new_static(font::MONO);
    StyledText::new(plain)
        .with_font_family_overrides(
            code_ranges
                .iter()
                .map(|range| (range.clone(), mono_font.clone())),
        )
        .with_highlights(code_ranges.into_iter().map(|range| (range, code_style)))
}
