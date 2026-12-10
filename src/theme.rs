//! Colors and metrics. One dark theme for now.

use gpui::{FontStyle, FontWeight, HighlightStyle, Hsla, Pixels, px, rgb, rgba};

use crate::syntax::{CAPTURE_NAMES, Class};

pub const CODE_FONT: &str = "JetBrains Mono";
pub const UI_FONT: &str = "Inter";
pub const CODE_SIZE: Pixels = px(13.);
pub const LINE_HEIGHT: Pixels = px(20.);
pub const UI_SIZE: Pixels = px(13.);

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}
pub fn ca(hex_rgba: u32) -> Hsla {
    rgba(hex_rgba).into()
}

pub struct Theme;

impl Theme {
    // Surfaces
    pub fn editor_bg() -> Hsla { c(0x14161b) }
    pub fn sidebar_bg() -> Hsla { c(0x191c22) }
    pub fn header_bg() -> Hsla { c(0x191c22) }
    pub fn border() -> Hsla { c(0x262a33) }
    pub fn hover() -> Hsla { ca(0xffffff0d) }
    pub fn selected() -> Hsla { ca(0x6ea8fe26) }
    pub fn fold_bg() -> Hsla { ca(0x6ea8fe12) }
    pub fn fold_hover() -> Hsla { ca(0x6ea8fe24) }

    // Text
    pub fn text() -> Hsla { c(0xd6d9df) }
    pub fn text_muted() -> Hsla { c(0x8a909c) }
    pub fn text_faint() -> Hsla { c(0x4e5563) }
    pub fn accent() -> Hsla { c(0x6ea8fe) }

    // Diff
    pub fn added() -> Hsla { c(0x46c26a) }
    pub fn removed() -> Hsla { c(0xf26d6d) }
    pub fn modified() -> Hsla { c(0x5aa2ff) }
    pub fn added_bg() -> Hsla { ca(0x46c26a1c) }
    pub fn removed_bg() -> Hsla { ca(0xf26d6d1f) }
    pub fn added_gutter_bg() -> Hsla { ca(0x46c26a14) }
    pub fn removed_gutter_bg() -> Hsla { ca(0xf26d6d17) }
}

/// Syntax color for a highlight class.
pub fn syntax_style(class: Class) -> HighlightStyle {
    let name = CAPTURE_NAMES.get(class as usize).copied().unwrap_or("");
    let color = match name {
        "comment" => 0x636b7a,
        "keyword" => 0xc792ea,
        "function" | "function.method" => 0x7cb7ff,
        "function.builtin" => 0x5fc8e0,
        "type" | "constructor" => 0x5fd3bc,
        "type.builtin" => 0x4fc1b0,
        "module" | "label" => 0x8fb8e0,
        "string" => 0xa8d68a,
        "string.special" | "escape" => 0xe5a46b,
        "number" | "constant" | "constant.builtin" => 0xf0a26b,
        "property" => 0xdbc58e,
        "attribute" => 0xe6c07b,
        "tag" => 0xf07c86,
        "variable.builtin" => 0xf07c86,
        "variable.parameter" => 0xe8d3a6,
        "operator" => 0xa3adbb,
        "punctuation" | "punctuation.special" => 0x8b93a1,
        _ => 0xd6d9df,
    };
    HighlightStyle {
        color: Some(c(color)),
        font_style: (name == "comment").then_some(FontStyle::Italic),
        font_weight: (name == "keyword").then_some(FontWeight::MEDIUM),
        ..Default::default()
    }
}
