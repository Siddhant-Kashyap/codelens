//! Colors and metrics. The palette can be swapped at runtime: the built-in
//! "codelens Midnight" (dark) and "codelens Daylight" (light), or any VS Code
//! color theme (see `vscode_theme`).

use std::path::Path;
use std::sync::{Arc, LazyLock, RwLock};

use gpui::{
    App, Background, FontStyle, FontWeight, HighlightStyle, Hsla, Pixels, Rgba, SharedString,
    WindowAppearance, linear_color_stop, linear_gradient, px, rgb, rgba,
};

use crate::settings::{self, DAYLIGHT, MIDNIGHT};
use crate::syntax::{CAPTURE_NAMES, Class};

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}
pub fn ca(hex_rgba: u32) -> Hsla {
    rgba(hex_rgba).into()
}

/// Color and style for one syntax class.
#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub color: Hsla,
    pub italic: bool,
    pub bold: bool,
}

/// Every color the UI uses.
#[derive(Clone, Debug)]
pub struct Palette {
    pub name: String,
    pub light: bool,
    // Surfaces, darkest to lightest (in a dark theme).
    pub chrome: Hsla,
    pub sidebar_bg: Hsla,
    pub editor_bg: Hsla,
    pub gutter_bg: Hsla,
    pub raised: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub hover: Hsla,
    pub row_hover: Hsla,
    pub selected: Hsla,
    // Text
    pub text: Hsla,
    pub text_soft: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    pub line_no: Hsla,
    // Accent
    pub accent: Hsla,
    pub accent2: Hsla,
    /// Text drawn on the accent gradient.
    pub on_accent: Hsla,
    pub status_bg: (Hsla, Hsla),
    pub status_fg: Hsla,
    // Diff
    pub added: Hsla,
    pub removed: Hsla,
    pub modified: Hsla,
    pub added_bg: Hsla,
    pub removed_bg: Hsla,
    pub added_gutter: Hsla,
    pub removed_gutter: Hsla,
    pub added_word: Hsla,
    pub removed_word: Hsla,
    // Highlights
    pub search: Hsla,
    pub search_current: Hsla,
    pub selection: Hsla,
    pub ai_card: Hsla,
    pub agent_card: Hsla,
    pub danger: Hsla,
    /// Indexed by syntax [`Class`].
    pub syntax: Vec<Token>,
}

impl Palette {
    pub fn midnight() -> Palette {
        Palette {
            name: MIDNIGHT.into(),
            light: false,
            chrome: c(0x06080c),
            sidebar_bg: c(0x0a0d13),
            editor_bg: c(0x0d1117),
            gutter_bg: c(0x0b0f14),
            raised: c(0x151b24),
            border: c(0x1a212d),
            border_strong: c(0x263042),
            hover: ca(0xffffff0a),
            row_hover: ca(0xffffff06),
            selected: ca(0x22d3ee1a),
            text: c(0xe6edf3),
            text_soft: c(0xc5cfdc),
            text_muted: c(0x8b96a8),
            text_faint: c(0x3f4a5c),
            line_no: c(0x364152),
            accent: c(0x22d3ee),
            accent2: c(0xa78bfa),
            on_accent: c(0x06080c),
            status_bg: (c(0x4c1d95), c(0x0e7490)),
            status_fg: c(0xffffff),
            added: c(0x3ee08f),
            removed: c(0xff5c7a),
            modified: c(0x4aa8ff),
            added_bg: ca(0x3ee08f14),
            removed_bg: ca(0xff5c7a14),
            added_gutter: ca(0x3ee08f26),
            removed_gutter: ca(0xff5c7a26),
            added_word: ca(0x3ee08f45),
            removed_word: ca(0xff5c7a4d),
            search: ca(0xffd47940),
            search_current: ca(0xffb020b3),
            selection: ca(0x3a8dde66),
            ai_card: c(0xa78bfa),
            agent_card: c(0xffb86b),
            danger: c(0xe5484d),
            syntax: syntax_table(
                0xe6edf3,
                &[
                    ("comment", 0x56627a),
                    ("keyword", 0xc77dff),
                    ("function", 0x5cc8ff),
                    ("function.method", 0x5cc8ff),
                    ("function.builtin", 0x38e1e8),
                    ("type", 0x2ee6c5),
                    ("constructor", 0x2ee6c5),
                    ("type.builtin", 0x24c9ad),
                    ("module", 0x8fc1ff),
                    ("label", 0x8fc1ff),
                    ("string", 0xb5f07e),
                    ("string.special", 0xffb86b),
                    ("escape", 0xffb86b),
                    ("number", 0xffa25c),
                    ("constant", 0xffa25c),
                    ("constant.builtin", 0xffa25c),
                    ("property", 0x9ed2ff),
                    ("string.special.key", 0x9ed2ff),
                    ("attribute", 0xffd479),
                    ("tag", 0xff6ba8),
                    ("variable.builtin", 0xff6ba8),
                    ("variable.parameter", 0xffcf9e),
                    ("operator", 0x89ddff),
                    ("punctuation", 0x6c7891),
                    ("punctuation.special", 0x6c7891),
                ],
            ),
        }
    }

    pub fn daylight() -> Palette {
        Palette {
            name: DAYLIGHT.into(),
            light: true,
            chrome: c(0xeef1f5),
            sidebar_bg: c(0xf6f8fa),
            editor_bg: c(0xffffff),
            gutter_bg: c(0xfafbfc),
            raised: c(0xf0f3f7),
            border: c(0xe1e6ed),
            border_strong: c(0xccd4df),
            hover: ca(0x0f172a0d),
            row_hover: ca(0x0f172a07),
            selected: ca(0x0891b21f),
            text: c(0x1f2733),
            text_soft: c(0x3b4555),
            text_muted: c(0x5b6678),
            text_faint: c(0xa3adbd),
            line_no: c(0xa8b1bf),
            accent: c(0x0891b2),
            accent2: c(0x7c3aed),
            on_accent: c(0xffffff),
            status_bg: (c(0x6d28d9), c(0x0e7490)),
            status_fg: c(0xffffff),
            added: c(0x1a7f37),
            removed: c(0xcf222e),
            modified: c(0x0969da),
            added_bg: ca(0x2da44e1c),
            removed_bg: ca(0xcf222e17),
            added_gutter: ca(0x2da44e33),
            removed_gutter: ca(0xcf222e2b),
            added_word: ca(0x2da44e4d),
            removed_word: ca(0xcf222e3d),
            search: ca(0xf5b40059),
            search_current: ca(0xff9500a6),
            selection: ca(0x0969da40),
            ai_card: c(0x7c3aed),
            agent_card: c(0xbc4c00),
            danger: c(0xd1242f),
            syntax: syntax_table(
                0x1f2328,
                &[
                    ("comment", 0x6e7781),
                    ("keyword", 0x8250df),
                    ("function", 0x0550ae),
                    ("function.method", 0x0550ae),
                    ("function.builtin", 0x0a7ea4),
                    ("type", 0x0e7c66),
                    ("constructor", 0x0e7c66),
                    ("type.builtin", 0x0e7c66),
                    ("module", 0x3b5bdb),
                    ("label", 0x3b5bdb),
                    ("string", 0x116329),
                    ("string.special", 0xbc4c00),
                    ("escape", 0xbc4c00),
                    ("number", 0xb35900),
                    ("constant", 0xb35900),
                    ("constant.builtin", 0xb35900),
                    ("property", 0x0a3069),
                    ("string.special.key", 0x0a3069),
                    ("attribute", 0x9a6700),
                    ("tag", 0xcf222e),
                    ("variable.builtin", 0xcf222e),
                    ("variable.parameter", 0x953800),
                    ("operator", 0x0a7ea4),
                    ("punctuation", 0x6e7781),
                    ("punctuation.special", 0x6e7781),
                ],
            ),
        }
    }

    /// The built-in palette matching a theme's brightness, as a base for
    /// colors a VS Code theme doesn't define.
    pub fn base(light: bool) -> Palette {
        if light {
            Palette::daylight()
        } else {
            Palette::midnight()
        }
    }
}

/// Syntax styles: `default` for unlisted classes; comments italic, keywords
/// semibold.
pub fn syntax_table(default: u32, colors: &[(&str, u32)]) -> Vec<Token> {
    CAPTURE_NAMES
        .iter()
        .map(|name| Token {
            color: c(colors
                .iter()
                .find(|(n, _)| n == name)
                .map_or(default, |(_, col)| *col)),
            italic: *name == "comment",
            bold: *name == "keyword",
        })
        .collect()
}

/// Blends `a` toward `b` by `t` (0 = a, 1 = b), in RGB.
pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}

pub fn alpha(color: Hsla, a: f32) -> Hsla {
    Hsla { a, ..color }
}

// ---- The active palette -----------------------------------------------------

static CURRENT: LazyLock<RwLock<Arc<Palette>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Palette::midnight())));

/// Why the chosen theme could not be loaded, shown in the status bar.
static THEME_ERROR: RwLock<Option<String>> = RwLock::new(None);

pub fn palette() -> Arc<Palette> {
    CURRENT.read().unwrap().clone()
}

fn set_palette(p: Palette) {
    *CURRENT.write().unwrap() = Arc::new(p);
}

pub fn theme_error() -> Option<String> {
    THEME_ERROR.read().unwrap().clone()
}

/// Loads a theme by name: a built-in or an installed VS Code theme.
pub fn load(name: &str) -> anyhow::Result<Palette> {
    if name.eq_ignore_ascii_case(MIDNIGHT) {
        return Ok(Palette::midnight());
    }
    if name.eq_ignore_ascii_case(DAYLIGHT) {
        return Ok(Palette::daylight());
    }
    let entry = crate::vscode_theme::find(name)
        .ok_or_else(|| anyhow::anyhow!("theme \u{201c}{name}\u{201d} is not installed"))?;
    crate::vscode_theme::load(&entry)
}

/// The theme name the settings ask for, given the system appearance.
pub fn wanted(appearance: WindowAppearance) -> String {
    let s = settings::get();
    if s.auto_detect {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => s.preferred_light.clone(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark => s.preferred_dark.clone(),
        }
    } else {
        s.color_theme.clone()
    }
}

/// Applies the theme the settings ask for, if it isn't active already.
/// Returns true if anything visible changed.
pub fn apply(cx: &App) -> bool {
    let name = wanted(cx.window_appearance());
    let error = theme_error();
    if palette().name == name && error.is_none() {
        return false;
    }
    match load(&name) {
        Ok(p) => {
            *THEME_ERROR.write().unwrap() = None;
            set_palette(p);
            true
        }
        Err(err) => {
            let message = format!("{err:#}");
            if error.as_deref() == Some(message.as_str()) {
                return false;
            }
            log::warn!("{message}");
            *THEME_ERROR.write().unwrap() = Some(message);
            set_palette(Palette::midnight());
            true
        }
    }
}

/// Shows a theme without saving it (theme picker preview).
pub fn preview(name: &str) -> bool {
    match load(name) {
        Ok(p) => {
            set_palette(p);
            true
        }
        Err(err) => {
            log::warn!("{err:#}");
            false
        }
    }
}

/// Forces the next [`apply`] to reload, e.g. after a preview was cancelled.
pub fn invalidate() {
    let mut current = CURRENT.write().unwrap();
    let mut p = (**current).clone();
    p.name.clear();
    *current = Arc::new(p);
}

/// Bumped whenever settings or the theme change; windows observe it.
#[derive(Default)]
pub struct SettingsVersion(pub u64);
impl gpui::Global for SettingsVersion {}

/// Re-applies settings and theme, and tells every window.
pub fn settings_changed(cx: &mut App) {
    resolve_fonts(cx);
    apply(cx);
    let next = cx.try_global::<SettingsVersion>().map_or(0, |v| v.0) + 1;
    cx.set_global(SettingsVersion(next));
    cx.refresh_windows();
}

/// A short message for the status bar, e.g. the result of installing a theme.
static NOTICE: RwLock<Option<(String, std::time::Instant)>> = RwLock::new(None);

pub fn set_notice(message: impl Into<String>) {
    *NOTICE.write().unwrap() = Some((message.into(), std::time::Instant::now()));
}

/// The current notice, for about eight seconds after it was set.
pub fn notice() -> Option<String> {
    let notice = NOTICE.read().unwrap();
    let (text, at) = notice.as_ref()?;
    (at.elapsed().as_secs() < 8).then(|| text.clone())
}

// ---- Fonts and metrics ------------------------------------------------------

/// The installed fonts picked from the `fontFamily` lists: (code, UI).
static FONTS: RwLock<(Option<String>, Option<String>)> = RwLock::new((None, None));

/// Resolves the configured font lists against installed fonts.
pub fn resolve_fonts(cx: &App) {
    let s = settings::get();
    let installed = cx.text_system().all_font_names();
    let pick = |list: &[String]| {
        list.iter()
            .find_map(|f| installed.iter().find(|i| i.eq_ignore_ascii_case(f)))
            .cloned()
    };
    *FONTS.write().unwrap() = (pick(&s.code_fonts), pick(&s.ui_fonts));
}

pub fn code_font() -> SharedString {
    FONTS
        .read()
        .unwrap()
        .0
        .clone()
        .map_or(GLYPH_FONT.into(), Into::into)
}
pub fn ui_font() -> SharedString {
    FONTS
        .read()
        .unwrap()
        .1
        .clone()
        .map_or("Inter".into(), Into::into)
}
/// Font for UI glyphs (≡ ↕ ⎇ …) and badges: always the bundled monospace.
pub const GLYPH_FONT: &str = "JetBrains Mono";
pub fn code_size() -> Pixels {
    px(settings::get().code_size)
}
pub fn line_height() -> Pixels {
    px(settings::get().line_height)
}
pub fn ui_size() -> Pixels {
    px(settings::get().ui_size)
}

// ---- Accessors used throughout the UI ---------------------------------------

pub struct Theme;

impl Theme {
    pub fn chrome() -> Hsla {
        palette().chrome
    }
    pub fn sidebar_bg() -> Hsla {
        palette().sidebar_bg
    }
    pub fn editor_bg() -> Hsla {
        palette().editor_bg
    }
    pub fn gutter_bg() -> Hsla {
        palette().gutter_bg
    }
    pub fn raised() -> Hsla {
        palette().raised
    }
    pub fn border() -> Hsla {
        palette().border
    }
    pub fn border_strong() -> Hsla {
        palette().border_strong
    }
    pub fn hover() -> Hsla {
        palette().hover
    }
    pub fn row_hover() -> Hsla {
        palette().row_hover
    }
    pub fn selected() -> Hsla {
        palette().selected
    }
    pub fn text() -> Hsla {
        palette().text
    }
    pub fn text_soft() -> Hsla {
        palette().text_soft
    }
    pub fn text_muted() -> Hsla {
        palette().text_muted
    }
    pub fn text_faint() -> Hsla {
        palette().text_faint
    }
    pub fn line_no() -> Hsla {
        palette().line_no
    }
    pub fn cyan() -> Hsla {
        palette().accent
    }
    pub fn on_accent() -> Hsla {
        palette().on_accent
    }
    pub fn accent_soft() -> Hsla {
        let p = palette();
        alpha(p.accent, if p.light { 0.10 } else { 0.08 })
    }
    pub fn accent_border() -> Hsla {
        alpha(palette().accent, 0.25)
    }
    pub fn accent_gradient() -> Background {
        let p = palette();
        linear_gradient(
            90.,
            linear_color_stop(p.accent, 0.),
            linear_color_stop(p.accent2, 1.),
        )
    }
    pub fn status_gradient() -> Background {
        let (a, b) = palette().status_bg;
        linear_gradient(90., linear_color_stop(a, 0.), linear_color_stop(b, 1.))
    }
    pub fn status_fg() -> Hsla {
        palette().status_fg
    }
    pub fn logo_gradient() -> Background {
        let p = palette();
        linear_gradient(
            135.,
            linear_color_stop(p.accent, 0.),
            linear_color_stop(p.accent2, 1.),
        )
    }
    pub fn added() -> Hsla {
        palette().added
    }
    pub fn removed() -> Hsla {
        palette().removed
    }
    pub fn modified() -> Hsla {
        palette().modified
    }
    pub fn added_bg() -> Hsla {
        palette().added_bg
    }
    pub fn removed_bg() -> Hsla {
        palette().removed_bg
    }
    pub fn added_gutter() -> Hsla {
        palette().added_gutter
    }
    pub fn removed_gutter() -> Hsla {
        palette().removed_gutter
    }
    pub fn added_word() -> Hsla {
        palette().added_word
    }
    pub fn removed_word() -> Hsla {
        palette().removed_word
    }
    pub fn search() -> Hsla {
        palette().search
    }
    pub fn search_current() -> Hsla {
        palette().search_current
    }
    pub fn selection() -> Hsla {
        palette().selection
    }
    pub fn ai_card() -> Hsla {
        palette().ai_card
    }
    pub fn agent_card() -> Hsla {
        palette().agent_card
    }
    pub fn danger() -> Hsla {
        palette().danger
    }
}

/// Short colored badge for a file, by extension.
pub fn file_badge(path: &Path) -> (&'static str, Hsla) {
    let (label, color) = badge_for(path);
    // Brand colors are tuned for dark backgrounds; deepen them on light ones.
    if palette().light {
        (label, mix(color, c(0x000000), 0.35))
    } else {
        (label, color)
    }
}

fn badge_for(path: &Path) -> (&'static str, Hsla) {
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
    let p = palette();
    let token = p.syntax.get(class as usize).copied().unwrap_or(Token {
        color: p.text,
        italic: false,
        bold: false,
    });
    HighlightStyle {
        color: Some(token.color),
        font_style: token.italic.then_some(FontStyle::Italic),
        font_weight: token.bold.then_some(FontWeight::SEMIBOLD),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_cover_every_class() {
        for p in [Palette::midnight(), Palette::daylight()] {
            assert_eq!(p.syntax.len(), CAPTURE_NAMES.len());
        }
        assert!(Palette::daylight().light && !Palette::midnight().light);
    }

    #[test]
    fn mixes_in_rgb() {
        let grey = Rgba::from(mix(c(0x000000), c(0xffffff), 0.5));
        assert!((grey.r - 0.5).abs() < 0.01 && (grey.b - 0.5).abs() < 0.01);
    }
}
