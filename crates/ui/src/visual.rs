use std::borrow::Cow;

use gpui::{App, Rgba, px, rgb};

use crate::gpui_component::{Theme, ThemeMode};

const BUNDLED_FONTS: [&[u8]; 8] = [
    include_bytes!("../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    include_bytes!("../assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
    include_bytes!("../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBoldItalic.ttf"),
    include_bytes!("../assets/fonts/lilex/Lilex-Regular.ttf"),
    include_bytes!("../assets/fonts/lilex/Lilex-Italic.ttf"),
    include_bytes!("../assets/fonts/lilex/Lilex-SemiBold.ttf"),
    include_bytes!("../assets/fonts/lilex/Lilex-SemiBoldItalic.ttf"),
];

/// Installs the bundled fonts and sets the gpui-component theme to Harbor's look.
pub fn install_theme(cx: &mut App) -> gpui::Result<()> {
    cx.text_system()
        .add_fonts(BUNDLED_FONTS.into_iter().map(Cow::Borrowed).collect())?;
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.font_family = font::UI.into();
    theme.mono_font_family = font::MONO.into();
    // One step above the 16px default; `layout::scaled` sizes follow it.
    theme.font_size = px(17.);
    theme.radius = px(6.);
    theme.radius_lg = px(8.);
    // The default dark overlay is too faint to separate dialogs from the app behind them.
    theme.overlay = gpui::hsla(0., 0., 0., 0.55);
    // A 1px accent border on focus instead of the default double ring, which reads as heavy.
    theme.focus_ring = false;
    theme.ring = color::accent().into();
    // Match the stock window and divider colors to the app palette.
    theme.background = color::app_background().into();
    theme.border = color::border().into();
    // The stock selected-row color is a saturated blue; keep selection the neutral gray used
    // everywhere else.
    theme.list_active = color::row_selected().into();
    Ok(())
}

pub(crate) mod font {
    pub(crate) const UI: &str = "IBM Plex Sans";
    pub(crate) const MONO: &str = "Lilex";
}

pub(crate) mod opacity {
    pub(crate) const DEEMPHASIZED_ITEM: f32 = 0.72;
    pub(crate) const DEEMPHASIZED_ITEM_HOVER: f32 = 0.9;
}

pub(crate) mod layout {
    use gpui::{Rems, rems};

    /// Converts a size drawn at the 16px design base into rems, so it follows the interface text
    /// size set on the theme.
    pub(crate) fn scaled(pixels: f32) -> Rems {
        rems(pixels / 16.0)
    }

    pub(crate) const PULL_REQUEST_DETAILS_WIDTH: f32 = 380.0;
    pub(crate) const PULL_REQUEST_DETAILS_MIN_WIDTH: f32 = 240.0;
    pub(crate) const PULL_REQUEST_DIFF_MIN_WIDTH: f32 = 320.0;
    pub(crate) const PULL_REQUEST_ROW_HEIGHT: f32 = 40.0;
    pub(crate) const PULL_REQUEST_TITLE_FONT_SIZE: f32 = 20.0;
    pub(crate) const CHANGED_FILE_TREE_ROW_HEIGHT: f32 = 36.0;
    pub(crate) const CHANGED_FILE_TREE_BASE_INDENT: f32 = 12.0;
    pub(crate) const CHANGED_FILE_TREE_DEPTH_INDENT: f32 = 18.0;
    pub(crate) const CHANGED_FILE_TOOLBAR_HEIGHT: f32 = 40.0;
}

pub(crate) mod color {
    use gpui::{Rgba, rgb};

    pub(crate) fn app_background() -> Rgba {
        rgb(0x0e0f11)
    }

    pub(crate) fn panel_background() -> Rgba {
        rgb(0x0e0f11)
    }

    pub(crate) fn content_background() -> Rgba {
        rgb(0x0b0c0e)
    }

    pub(crate) fn elevated_background() -> Rgba {
        rgb(0x151619)
    }

    pub(crate) fn input_background() -> Rgba {
        rgb(0x131417)
    }

    pub(crate) fn border() -> Rgba {
        rgb(0x1f2125)
    }

    pub(crate) fn border_subtle() -> Rgba {
        rgb(0x1a1c20)
    }

    pub(crate) fn border_strong() -> Rgba {
        rgb(0x2a2c31)
    }

    pub(crate) fn row_hover() -> Rgba {
        rgb(0x17181c)
    }

    pub(crate) fn row_selected() -> Rgba {
        rgb(0x1c1d21)
    }

    pub(crate) fn row_selected_active() -> Rgba {
        rgb(0x202126)
    }

    pub(crate) fn row_selected_subtle() -> Rgba {
        rgb(0x17181c)
    }

    pub(crate) fn text_primary() -> Rgba {
        rgb(0xe4e5e7)
    }

    pub(crate) fn text_secondary() -> Rgba {
        rgb(0xb4b7bd)
    }

    pub(crate) fn text_muted() -> Rgba {
        rgb(0x8b8f97)
    }

    pub(crate) fn text_disabled() -> Rgba {
        rgb(0x5c6068)
    }

    pub(crate) fn accent() -> Rgba {
        rgb(0x8f95f9)
    }

    pub(crate) fn accent_hover() -> Rgba {
        rgb(0xb4b8fc)
    }

    pub(crate) fn success() -> Rgba {
        rgb(0x4cb782)
    }

    pub(crate) fn warning() -> Rgba {
        rgb(0xf2c94c)
    }

    pub(crate) fn danger() -> Rgba {
        rgb(0xeb5757)
    }

    pub(crate) fn success_background() -> Rgba {
        rgb(0x13251d)
    }

    pub(crate) fn warning_background() -> Rgba {
        rgb(0x2a2413)
    }

    pub(crate) fn danger_background() -> Rgba {
        rgb(0x2a1617)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Tone {
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ToneColors {
    pub(crate) text: Rgba,
    pub(crate) border: Rgba,
    pub(crate) background: Rgba,
}

pub(crate) fn tone_colors(tone: Tone) -> ToneColors {
    match tone {
        Tone::Neutral => ToneColors {
            text: color::text_muted(),
            border: color::border(),
            background: color::content_background(),
        },
        Tone::Info => ToneColors {
            text: color::accent(),
            border: rgb(0x34386e),
            background: rgb(0x16182e),
        },
        Tone::Success => ToneColors {
            text: color::success(),
            border: rgb(0x245a40),
            background: color::success_background(),
        },
        Tone::Warning => ToneColors {
            text: color::warning(),
            border: rgb(0x5e4c18),
            background: color::warning_background(),
        },
        Tone::Danger => ToneColors {
            text: color::danger(),
            border: rgb(0x5e2a2c),
            background: color::danger_background(),
        },
    }
}

pub(crate) fn tone_text(tone: Tone) -> Rgba {
    tone_colors(tone).text
}
