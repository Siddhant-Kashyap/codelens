//! VS Code color themes: finds themes installed in VS Code, Cursor, Windsurf
//! or VSCodium (and codelens's own extensions folder, filled from `.vsix`
//! files), and turns their colors and TextMate token rules into a [`Palette`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use gpui::Hsla;
use serde_json::Value;

use crate::jsonc;
use crate::syntax::CAPTURE_NAMES;
use crate::theme::{Palette, Token, alpha, mix};

#[derive(Clone, Debug)]
pub struct ThemeEntry {
    /// The name shown and stored in `workbench.colorTheme`.
    pub label: String,
    /// VS Code's theme id, also accepted in settings.
    pub id: Option<String>,
    pub light: bool,
    pub path: PathBuf,
    /// Where it came from: "VS Code", "Cursor", "codelens", …
    pub source: &'static str,
}

/// Folders holding extensions, most specific first.
fn extension_roots() -> Vec<(PathBuf, &'static str)> {
    let mut roots = vec![(
        crate::settings::config_root().join("extensions"),
        "codelens",
    )];
    if let Some(home) = dirs::home_dir() {
        for (dir, source) in [
            (".vscode/extensions", "VS Code"),
            (".vscode-insiders/extensions", "VS Code Insiders"),
            (".cursor/extensions", "Cursor"),
            (".windsurf/extensions", "Windsurf"),
            (".vscode-oss/extensions", "VSCodium"),
        ] {
            roots.push((home.join(dir), source));
        }
    }
    // Themes that ship inside the editors themselves (Dark Modern, Light+, …).
    let builtin: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/Applications/Visual Studio Code.app/Contents/Resources/app/extensions",
            "/Applications/Cursor.app/Contents/Resources/app/extensions",
            "/Applications/VSCodium.app/Contents/Resources/app/extensions",
        ]
    } else if cfg!(windows) {
        &[]
    } else {
        &[
            "/usr/share/code/resources/app/extensions",
            "/opt/visual-studio-code/resources/app/extensions",
            "/snap/code/current/usr/share/code/resources/app/extensions",
            "/usr/share/codium/resources/app/extensions",
            "/opt/cursor/resources/app/extensions",
            "/usr/share/cursor/resources/app/extensions",
        ]
    };
    for dir in builtin {
        roots.push((PathBuf::from(dir), "VS Code"));
    }
    #[cfg(windows)]
    if let Some(local) = dirs::data_local_dir() {
        for (dir, source) in [
            (
                "Programs/Microsoft VS Code/resources/app/extensions",
                "VS Code",
            ),
            ("Programs/cursor/resources/app/extensions", "Cursor"),
        ] {
            roots.push((local.join(dir), source));
        }
    }
    roots
}

/// The last scan of installed themes. Scanning reads every extension's
/// `package.json` (hundreds on a Mac, where VS Code and Cursor ship their own),
/// so theme lookups on the UI thread use this instead of rescanning.
static FOUND: std::sync::RwLock<Option<Vec<ThemeEntry>>> = std::sync::RwLock::new(None);

/// Every installed color theme, deduplicated by name: scanned once, then kept.
pub fn discover() -> Vec<ThemeEntry> {
    if let Some(found) = FOUND.read().unwrap().as_ref() {
        return found.clone();
    }
    rescan()
}

/// Scans the disk again (after an install, or in the background when the
/// theme picker opens) and keeps the result.
pub fn rescan() -> Vec<ThemeEntry> {
    let found = discover_in(&extension_roots());
    *FOUND.write().unwrap() = Some(found.clone());
    found
}

pub fn discover_in(roots: &[(PathBuf, &'static str)]) -> Vec<ThemeEntry> {
    let mut out: Vec<ThemeEntry> = Vec::new();
    for (root, source) in roots {
        let Ok(dirs) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = dirs.filter_map(|e| Some(e.ok()?.path())).collect();
        // Newest version first when several are installed side by side.
        dirs.sort_by(|a, b| b.cmp(a));
        for dir in dirs {
            for entry in themes_in_extension(&dir, source) {
                if !out
                    .iter()
                    .any(|e| e.label.eq_ignore_ascii_case(&entry.label))
                {
                    out.push(entry);
                }
            }
        }
    }
    out.sort_by_key(|e| e.label.to_lowercase());
    out
}

fn themes_in_extension(dir: &Path, source: &'static str) -> Vec<ThemeEntry> {
    let Ok(text) = std::fs::read_to_string(dir.join("package.json")) else {
        return Vec::new();
    };
    let Ok(pkg) = jsonc::parse(&text) else {
        return Vec::new();
    };
    let Some(themes) = pkg["contributes"]["themes"].as_array() else {
        return Vec::new();
    };
    // Labels like "%darkPlusColorThemeLabel%" are looked up in package.nls.json.
    let nls: HashMap<String, String> = std::fs::read_to_string(dir.join("package.nls.json"))
        .ok()
        .and_then(|t| jsonc::parse(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| {
                    let s = v
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| v.get("message").and_then(Value::as_str).map(str::to_string))?;
                    Some((k, s))
                })
                .collect()
        })
        .unwrap_or_default();
    let localize = |s: &str| -> String {
        s.strip_prefix('%')
            .and_then(|k| k.strip_suffix('%'))
            .and_then(|k| nls.get(k).cloned())
            .unwrap_or_else(|| s.to_string())
    };
    themes
        .iter()
        .filter_map(|t| {
            let rel = t["path"].as_str()?;
            let id = t["id"].as_str().map(str::to_string);
            let label = t["label"].as_str().map(localize).or_else(|| id.clone())?;
            let light = matches!(t["uiTheme"].as_str(), Some("vs" | "hc-light"));
            Some(ThemeEntry {
                label,
                id,
                light,
                path: dir.join(rel),
                source,
            })
        })
        .collect()
}

/// Finds an installed theme by its name or id, ignoring case.
pub fn find(name: &str) -> Option<ThemeEntry> {
    let matches = |e: &ThemeEntry| {
        e.label.eq_ignore_ascii_case(name)
            || e.id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case(name))
    };
    // A theme installed since the last scan is found by scanning again.
    discover()
        .into_iter()
        .find(matches)
        .or_else(|| rescan().into_iter().find(matches))
}

// ---- Loading ----------------------------------------------------------------

struct Rule {
    scopes: Vec<String>,
    foreground: Option<Hsla>,
    font_style: Option<String>,
}

#[derive(Default)]
struct Raw {
    colors: HashMap<String, Hsla>,
    rules: Vec<Rule>,
    kind: Option<bool>,
}

/// Reads a theme file and its `include` chain.
fn read_raw(path: &Path, depth: usize) -> Result<Raw> {
    if depth > 8 {
        bail!("theme includes nest too deeply");
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let v = jsonc::parse(&text).with_context(|| format!("parsing {}", path.display()))?;
    let mut raw = match v["include"].as_str() {
        Some(inc) => read_raw(
            &path.parent().unwrap_or(Path::new(".")).join(inc),
            depth + 1,
        )?,
        None => Raw::default(),
    };
    if let Some(kind) = v["type"].as_str() {
        raw.kind = Some(matches!(kind, "light" | "hcLight"));
    }
    if let Some(colors) = v["colors"].as_object() {
        for (key, value) in colors {
            if let Some(color) = value.as_str().and_then(parse_color) {
                raw.colors.insert(key.clone(), color);
            }
        }
    }
    match &v["tokenColors"] {
        Value::Array(rules) => raw.rules.extend(rules.iter().filter_map(parse_rule)),
        // Old themes point at a .tmTheme (XML plist) file; not supported.
        Value::String(file) => {
            log::warn!("{}: tokenColors in {file} not supported", path.display())
        }
        _ => {}
    }
    Ok(raw)
}

fn parse_rule(v: &Value) -> Option<Rule> {
    let settings = v.get("settings")?;
    let scopes = match v.get("scope") {
        None => vec![String::new()],
        Some(Value::String(s)) => s.split(',').map(|s| s.trim().to_string()).collect(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .collect(),
        _ => return None,
    };
    Some(Rule {
        scopes,
        foreground: settings["foreground"].as_str().and_then(parse_color),
        font_style: settings["fontStyle"].as_str().map(str::to_string),
    })
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
pub fn parse_color(s: &str) -> Option<Hsla> {
    let hex = s.trim().strip_prefix('#')?;
    let expand = |h: &str| -> String { h.chars().flat_map(|c| [c, c]).collect() };
    let full = match hex.len() {
        3 | 4 => expand(hex),
        6 | 8 => hex.to_string(),
        _ => return None,
    };
    let n = u32::from_str_radix(&full, 16).ok()?;
    let rgba = if full.len() == 6 { (n << 8) | 0xff } else { n };
    Some(gpui::rgba(rgba).into())
}

/// TextMate scopes to try for each of our syntax classes, best first.
fn scopes_for(class: &str) -> &'static [&'static str] {
    match class {
        "comment" => &["comment.line", "comment"],
        "keyword" => &[
            "keyword.control",
            "keyword",
            "storage.type",
            "storage.modifier",
        ],
        "function" => &[
            "entity.name.function",
            "support.function",
            "meta.function-call",
        ],
        "function.method" => &["entity.name.function.member", "entity.name.function"],
        "function.builtin" => &["support.function", "entity.name.function"],
        "type" => &[
            "entity.name.type",
            "support.type",
            "entity.name.class",
            "storage.type",
        ],
        "type.builtin" => &["support.type.primitive", "support.type", "storage.type"],
        "constructor" => &[
            "entity.name.type.class",
            "entity.name.class",
            "entity.name.type",
        ],
        "module" => &[
            "entity.name.namespace",
            "entity.name.type.module",
            "entity.name.type",
        ],
        "label" => &["entity.name.label", "entity.name"],
        "string" => &["string.quoted.double", "string"],
        "string.special" => &["string.regexp", "string"],
        "escape" => &["constant.character.escape", "constant.character", "string"],
        "number" => &["constant.numeric", "constant"],
        "constant" => &["variable.other.constant", "constant.other", "constant"],
        "constant.builtin" => &["constant.language", "constant"],
        "property" => &[
            "variable.other.property",
            "variable.other.object.property",
            "support.variable.property",
            "variable.other",
            "variable",
        ],
        "string.special.key" => &[
            "support.type.property-name.json",
            "support.type.property-name",
            "meta.object-literal.key",
        ],
        "attribute" => &["entity.other.attribute-name"],
        "tag" => &["entity.name.tag"],
        "variable.builtin" => &["variable.language", "variable"],
        "variable.parameter" => &["variable.parameter", "variable"],
        "operator" => &["keyword.operator"],
        "punctuation" => &["punctuation.separator", "punctuation"],
        "punctuation.special" => &[
            "punctuation.definition.template-expression",
            "punctuation.section.embedded",
            "punctuation",
        ],
        _ => &[],
    }
}

/// How specifically a theme rule's selector matches `target` (more dotted
/// segments = more specific), or None. Descendant selectors are matched on
/// their last part; exclusions (`a - b`) are skipped.
fn specificity(selector: &str, target: &str) -> Option<usize> {
    if selector.is_empty() || selector.contains(" - ") {
        return None;
    }
    let last = selector.split_whitespace().last()?;
    let matches = target == last
        || (target.starts_with(last) && target.as_bytes().get(last.len()) == Some(&b'.'));
    matches.then(|| last.split('.').count() * 10 + selector.split_whitespace().count())
}

/// The style the theme gives `target`: the most specific rule, later rules
/// winning ties (as in VS Code). Foreground and font style resolve separately.
fn style_for(rules: &[Rule], target: &str) -> (Option<Hsla>, Option<String>) {
    let mut fg: Option<(usize, Hsla)> = None;
    let mut style: Option<(usize, String)> = None;
    for rule in rules {
        let Some(score) = rule
            .scopes
            .iter()
            .filter_map(|s| specificity(s, target))
            .max()
        else {
            continue;
        };
        if let Some(color) = rule.foreground
            && fg.is_none_or(|(best, _)| score >= best)
        {
            fg = Some((score, color));
        }
        if let Some(fs) = &rule.font_style
            && style.as_ref().is_none_or(|(best, _)| score >= *best)
        {
            style = Some((score, fs.clone()));
        }
    }
    (fg.map(|(_, c)| c), style.map(|(_, s)| s))
}

/// Loads an installed theme into a palette.
pub fn load(entry: &ThemeEntry) -> Result<Palette> {
    let raw = read_raw(&entry.path, 0)?;
    let light = raw.kind.unwrap_or(entry.light);
    Ok(to_palette(&entry.label, light, &raw))
}

fn to_palette(name: &str, light: bool, raw: &Raw) -> Palette {
    let base = Palette::base(light);
    let col = |keys: &[&str]| keys.iter().find_map(|k| raw.colors.get(*k).copied());
    let opaque = |c: Hsla| if c.a < 0.05 { None } else { Some(c) };

    let editor_bg = col(&["editor.background"]).unwrap_or(base.editor_bg);
    let default_fg = raw
        .rules
        .iter()
        .find(|r| r.scopes.iter().all(String::is_empty))
        .and_then(|r| r.foreground);
    let text = col(&["editor.foreground", "foreground"])
        .or(default_fg)
        .unwrap_or(base.text);
    let toward_text = |t: f32| mix(editor_bg, text, t);
    let shade = |t: f32| {
        // Slightly darker than the editor in dark themes, lighter in light ones.
        let target = if light {
            gpui::rgb(0xe8ebef).into()
        } else {
            gpui::rgb(0x000000).into()
        };
        mix(editor_bg, target, t)
    };

    let accent = col(&["textLink.foreground", "focusBorder", "button.background"])
        .and_then(opaque)
        .map(|c| alpha(c, 1.))
        .unwrap_or(base.accent);
    let accent2 = col(&[
        "button.background",
        "badge.background",
        "progressBar.background",
    ])
    .and_then(opaque)
    .map(|c| alpha(c, 1.))
    .unwrap_or(accent);
    let added = col(&[
        "gitDecoration.addedResourceForeground",
        "editorGutter.addedBackground",
        "terminal.ansiGreen",
    ])
    .map(|c| alpha(c, 1.))
    .unwrap_or(base.added);
    let removed = col(&[
        "gitDecoration.deletedResourceForeground",
        "editorGutter.deletedBackground",
        "terminal.ansiRed",
    ])
    .map(|c| alpha(c, 1.))
    .unwrap_or(base.removed);
    let modified = col(&[
        "gitDecoration.modifiedResourceForeground",
        "editorGutter.modifiedBackground",
        "terminal.ansiBlue",
    ])
    .map(|c| alpha(c, 1.))
    .unwrap_or(base.modified);
    let status = col(&["statusBar.background"]);
    let line_bg = |key: &str, color: Hsla| {
        col(&[key])
            .filter(|c| c.a < 0.6)
            .unwrap_or(alpha(color, if light { 0.10 } else { 0.08 }))
    };

    let mut syntax = Vec::with_capacity(CAPTURE_NAMES.len());
    for name in CAPTURE_NAMES {
        let resolved = scopes_for(name)
            .iter()
            .map(|target| style_for(&raw.rules, target))
            .find(|(fg, _)| fg.is_some());
        let (color, font_style) = resolved.unwrap_or((None, None));
        let font_style = font_style.unwrap_or_default();
        syntax.push(Token {
            color: color.unwrap_or(text),
            italic: font_style.contains("italic"),
            bold: font_style.contains("bold"),
        });
    }

    Palette {
        name: name.to_string(),
        light,
        chrome: col(&["titleBar.activeBackground", "activityBar.background"])
            .unwrap_or(shade(0.35)),
        sidebar_bg: col(&["sideBar.background"]).unwrap_or(shade(0.18)),
        editor_bg,
        gutter_bg: col(&["editorGutter.background"]).unwrap_or(editor_bg),
        raised: col(&[
            "editorWidget.background",
            "dropdown.background",
            "input.background",
        ])
        .and_then(opaque)
        .unwrap_or(toward_text(0.06)),
        border: col(&[
            "sideBar.border",
            "panel.border",
            "editorGroup.border",
            "titleBar.border",
        ])
        .and_then(opaque)
        .unwrap_or(toward_text(0.10)),
        border_strong: col(&["editorWidget.border", "input.border", "dropdown.border"])
            .and_then(opaque)
            .unwrap_or(toward_text(0.18)),
        hover: col(&["list.hoverBackground"]).unwrap_or(alpha(text, 0.06)),
        row_hover: alpha(text, 0.03),
        selected: col(&[
            "list.inactiveSelectionBackground",
            "list.activeSelectionBackground",
        ])
        .unwrap_or(alpha(accent, 0.12)),
        text,
        text_soft: toward_text(0.85),
        text_muted: col(&["descriptionForeground"]).unwrap_or(toward_text(0.62)),
        text_faint: col(&["disabledForeground"]).unwrap_or(toward_text(0.38)),
        line_no: col(&["editorLineNumber.foreground"]).unwrap_or(toward_text(0.32)),
        accent,
        accent2,
        on_accent: if light {
            gpui::rgb(0xffffff).into()
        } else {
            editor_bg
        },
        status_bg: status.map_or(base.status_bg, |c| (c, c)),
        status_fg: col(&["statusBar.foreground"]).unwrap_or(base.status_fg),
        added,
        removed,
        modified,
        added_bg: line_bg("diffEditor.insertedLineBackground", added),
        removed_bg: line_bg("diffEditor.removedLineBackground", removed),
        added_gutter: alpha(added, 0.16),
        removed_gutter: alpha(removed, 0.16),
        added_word: col(&["diffEditor.insertedTextBackground"])
            .filter(|c| c.a < 0.8)
            .unwrap_or(alpha(added, 0.28)),
        removed_word: col(&["diffEditor.removedTextBackground"])
            .filter(|c| c.a < 0.8)
            .unwrap_or(alpha(removed, 0.28)),
        search: col(&["editor.findMatchHighlightBackground"]).unwrap_or(base.search),
        search_current: col(&["editor.findMatchBackground"]).unwrap_or(base.search_current),
        selection: col(&["editor.selectionBackground"])
            .map(|c| if c.a > 0.7 { alpha(c, 0.55) } else { c })
            .unwrap_or(base.selection),
        ai_card: base.ai_card,
        agent_card: base.agent_card,
        danger: base.danger,
        syntax,
    }
}

// ---- Installing from .vsix --------------------------------------------------

/// Unpacks a `.vsix` into codelens's extensions folder. Returns the color
/// themes it contributes (an error if it has none).
pub fn install_vsix(vsix: &Path) -> Result<Vec<ThemeEntry>> {
    let file = std::fs::File::open(vsix).with_context(|| format!("opening {}", vsix.display()))?;
    let mut zip = zip::ZipArchive::new(file).context("not a .vsix (zip) file")?;

    // Read the manifest first to name the folder and check it has themes.
    let pkg: Value = {
        let mut entry = zip
            .by_name("extension/package.json")
            .context("no extension/package.json inside the .vsix")?;
        let mut text = String::new();
        std::io::Read::read_to_string(&mut entry, &mut text)?;
        jsonc::parse(&text).context("invalid package.json")?
    };
    if pkg["contributes"]["themes"]
        .as_array()
        .is_none_or(Vec::is_empty)
    {
        bail!("this extension has no color themes (codelens only installs themes)");
    }
    let safe = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect()
    };
    let folder = format!(
        "{}.{}-{}",
        safe(pkg["publisher"].as_str().unwrap_or("unknown")),
        safe(pkg["name"].as_str().unwrap_or("theme")),
        safe(pkg["version"].as_str().unwrap_or("0")),
    );
    let root = crate::settings::config_root().join("extensions");
    let dest = root.join(&folder);
    let staging = root.join(format!(".{folder}.partial"));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        // `enclosed_name` rejects absolute paths and `..` (zip-slip).
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let Ok(rel) = name.strip_prefix("extension") else {
            continue;
        };
        let out = staging.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut f = std::fs::File::create(&out)?;
            std::io::copy(&mut entry, &mut f)?;
        }
    }
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&staging, &dest)?;

    let themes = themes_in_extension(&dest, "codelens");
    if themes.is_empty() {
        bail!("installed, but no readable themes were found");
    }
    for t in &themes {
        read_raw(&t.path, 0).with_context(|| format!("theme {}", t.label))?;
    }
    rescan();
    Ok(themes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Loads every theme installed on this machine (`cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn loads_installed_themes() {
        let all = discover();
        for entry in &all {
            let p = load(entry).unwrap_or_else(|e| panic!("{}: {e:#}", entry.label));
            println!(
                "{:32} light={} bg={:?}",
                entry.label,
                p.light,
                gpui::Rgba::from(p.editor_bg)
            );
        }
        println!("{} themes loaded", all.len());
    }

    #[test]
    fn parses_colors() {
        let c = |s| gpui::Rgba::from(parse_color(s).unwrap());
        assert_eq!(c("#fff").r, 1.);
        assert!((c("#ff000080").a - 0.5).abs() < 0.01);
        assert_eq!(c("#00ff00").g, 1.);
        assert!(parse_color("red").is_none());
    }

    #[test]
    fn specific_rules_win() {
        assert!(specificity("keyword", "keyword.control").is_some());
        assert!(specificity("keyword.control", "keyword").is_none());
        assert!(specificity("keywords", "keyword").is_none());
        assert!(specificity("source.js keyword", "keyword.control").is_some());
        assert!(
            specificity("keyword.control", "keyword.control.flow")
                > specificity("keyword", "keyword.control.flow")
        );
    }

    #[test]
    fn discovers_and_maps_a_theme() {
        let dir = std::env::temp_dir().join(format!("codelens-theme-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ext = dir.join("acme.night-1.0.0");
        write(
            &ext.join("package.json"),
            r#"{ "contributes": { "themes": [
                { "label": "%night%", "uiTheme": "vs-dark", "path": "./themes/night.json" },
                { "id": "Acme Day", "label": "Acme Day", "uiTheme": "vs", "path": "./themes/day.json" }
            ] } }"#,
        );
        write(
            &ext.join("package.nls.json"),
            r#"{ "night": "Acme Night" }"#,
        );
        write(
            &ext.join("themes/base.json"),
            r##"{ "colors": { "editor.foreground": "#cccccc" },
                 "tokenColors": [ { "scope": "keyword", "settings": { "foreground": "#ff0000" } } ] }"##,
        );
        write(
            &ext.join("themes/night.json"),
            r##"{
              // comment
              "include": "./base.json",
              "colors": { "editor.background": "#101010", "statusBar.background": "#202020", },
              "tokenColors": [
                { "scope": ["keyword.control"], "settings": { "foreground": "#00ff00", "fontStyle": "italic" } },
                { "scope": "comment", "settings": { "foreground": "#808080" } }
              ]
            }"##,
        );
        write(&ext.join("themes/day.json"), r#"{ "type": "light" }"#);

        let found = discover_in(&[(dir.clone(), "test")]);
        let labels: Vec<_> = found.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["Acme Day", "Acme Night"]);
        assert!(found[0].light && !found[1].light);

        let p = load(&found[1]).unwrap();
        let rgb = |c: Hsla| {
            let c = gpui::Rgba::from(c);
            ((c.r * 255.).round() as u32) << 16
                | ((c.g * 255.).round() as u32) << 8
                | (c.b * 255.).round() as u32
        };
        let class = |n: &str| CAPTURE_NAMES.iter().position(|c| *c == n).unwrap();
        assert_eq!(rgb(p.editor_bg), 0x101010);
        assert_eq!(rgb(p.text), 0xcccccc);
        assert_eq!(rgb(p.status_bg.0), 0x202020);
        // keyword.control (own file) beats keyword (included file).
        assert_eq!(rgb(p.syntax[class("keyword")].color), 0x00ff00);
        assert!(p.syntax[class("keyword")].italic);
        assert_eq!(rgb(p.syntax[class("comment")].color), 0x808080);
        // No rule: falls back to the editor foreground.
        assert_eq!(rgb(p.syntax[class("tag")].color), 0xcccccc);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
