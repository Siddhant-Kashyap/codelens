//! Colors and metrics: "Midnight" theme. Near-black surfaces, a cyan→violet
//! accent, vivid diff and syntax colors.

use std::path::Path;

use gpui::{
    Background, FontStyle, FontWeight, HighlightStyle, Hsla, Pixels, linear_color_stop,
    linear_gradient, px, rgb, rgba,
};

use crate::syntax::{CAPTURE_NAMES, Class};

pub const CODE_FONT: &str = "JetBrains Mono";
pub const UI_FONT: &str = "Inter";
pub const CODE_SIZE: Pixels = px(13.5);
pub const LINE_HEIGHT: Pixels = px(22.);
pub const UI_SIZE: Pixels = px(13.);

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}
pub fn ca(hex_rgba: u32) -> Hsla {
    rgba(hex_rgba).into()
}

pub struct Theme;

impl Theme {
    // Surfaces, darkest to lightest.
    pub fn chrome() -> Hsla {
        c(0x06080c)
    }
    pub fn sidebar_bg() -> Hsla {
        c(0x0a0d13)
    }
    pub fn editor_bg() -> Hsla {
        c(0x0d1117)
    }
    pub fn gutter_bg() -> Hsla {
        c(0x0b0f14)
    }
    pub fn raised() -> Hsla {
        c(0x151b24)
    }
    pub fn border() -> Hsla {
        c(0x1a212d)
    }
    pub fn border_strong() -> Hsla {
        c(0x263042)
    }
    pub fn hover() -> Hsla {
        ca(0xffffff0a)
    }
    pub fn row_hover() -> Hsla {
        ca(0xffffff06)
    }
    pub fn selected() -> Hsla {
        ca(0x22d3ee1a)
    }

    // Text
    pub fn text() -> Hsla {
        c(0xe6edf3)
    }
    pub fn text_muted() -> Hsla {
        c(0x8b96a8)
    }
    pub fn text_faint() -> Hsla {
        c(0x3f4a5c)
    }
    pub fn line_no() -> Hsla {
        c(0x364152)
    }

    // Accent
    pub fn cyan() -> Hsla {
        c(0x22d3ee)
    }
    pub fn accent_soft() -> Hsla {
        ca(0x22d3ee14)
    }
    pub fn accent_border() -> Hsla {
        ca(0x22d3ee40)
    }

    /// Signature cyan→violet gradient.
    pub fn accent_gradient() -> Background {
        linear_gradient(
            90.,
            linear_color_stop(c(0x22d3ee), 0.),
            linear_color_stop(c(0xa78bfa), 1.),
        )
    }
    pub fn status_gradient() -> Background {
        linear_gradient(
            90.,
            linear_color_stop(c(0x4c1d95), 0.),
            linear_color_stop(c(0x0e7490), 1.),
        )
    }
    pub fn logo_gradient() -> Background {
        linear_gradient(
            135.,
            linear_color_stop(c(0x22d3ee), 0.),
            linear_color_stop(c(0x8b5cf6), 1.),
        )
    }

    // Diff
    pub fn added() -> Hsla {
        c(0x3ee08f)
    }
    pub fn removed() -> Hsla {
        c(0xff5c7a)
    }
    pub fn modified() -> Hsla {
        c(0x4aa8ff)
    }
    pub fn added_bg() -> Hsla {
        ca(0x3ee08f14)
    }
    pub fn removed_bg() -> Hsla {
        ca(0xff5c7a14)
    }
    pub fn added_gutter() -> Hsla {
        ca(0x3ee08f26)
    }
    pub fn removed_gutter() -> Hsla {
        ca(0xff5c7a26)
    }
}

/// Short colored badge for a file, by extension.
pub fn file_badge(path: &Path) -> (&'static str, Hsla) {
    if crate::git::is_generated(path) {
        return ("LK", c(0x64748b));
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "ts" | "mts" | "cts" => ("TS", c(0x3b9bff)),
        "tsx" => ("TSX", c(0x38d0f5)),
        "js" | "mjs" | "cjs" => ("JS", c(0xf7d24a)),
        "jsx" => ("JSX", c(0xf7d24a)),
        "py" | "pyi" => ("PY", c(0x5fb3ff)),
        "rs" => ("RS", c(0xff7a45)),
        "go" => ("GO", c(0x2fd4e6)),
        "java" => ("JV", c(0xff9a3c)),
        "css" | "scss" | "less" => ("CSS", c(0xb38cff)),
        "html" | "htm" => ("<>", c(0xff6b8b)),
        "json" => ("{}", c(0xf5c451)),
        "md" | "mdx" => ("MD", c(0x9aa8bd)),
        "toml" | "yaml" | "yml" => ("CFG", c(0x9aa8bd)),
        _ => ("··", c(0x64748b)),
    }
}

/// Syntax color for a highlight class.
pub fn syntax_style(class: Class) -> HighlightStyle {
    let name = CAPTURE_NAMES.get(class as usize).copied().unwrap_or("");
    let color = match name {
        "comment" => 0x56627a,
        "keyword" => 0xc77dff,
        "function" | "function.method" => 0x5cc8ff,
        "function.builtin" => 0x38e1e8,
        "type" | "constructor" => 0x2ee6c5,
        "type.builtin" => 0x24c9ad,
        "module" | "label" => 0x8fc1ff,
        "string" => 0xb5f07e,
        "string.special" | "escape" => 0xffb86b,
        "number" | "constant" | "constant.builtin" => 0xffa25c,
        "property" | "string.special.key" => 0x9ed2ff,
        "attribute" => 0xffd479,
        "tag" => 0xff6ba8,
        "variable.builtin" => 0xff6ba8,
        "variable.parameter" => 0xffcf9e,
        "operator" => 0x89ddff,
        "punctuation" | "punctuation.special" => 0x6c7891,
        _ => 0xe6edf3,
    };
    HighlightStyle {
        color: Some(c(color)),
        font_style: (name == "comment").then_some(FontStyle::Italic),
        font_weight: (name == "keyword").then_some(FontWeight::SEMIBOLD),
        ..Default::default()
    }
}
