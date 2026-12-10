//! User settings: `settings.json` in codelens's config folder, using VS Code's
//! format and setting names. Changes apply as soon as the file is saved.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock, RwLock};

use serde_json::Value;

use crate::{jsonc, paths};

pub const MIDNIGHT: &str = "codelens Midnight";
pub const DAYLIGHT: &str = "codelens Daylight";

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// `workbench.colorTheme`
    pub color_theme: String,
    /// `window.autoDetectColorScheme`: follow the system light/dark mode.
    pub auto_detect: bool,
    /// `workbench.preferredDarkColorTheme`
    pub preferred_dark: String,
    /// `workbench.preferredLightColorTheme`
    pub preferred_light: String,
    /// `editor.fontFamily`, as a list of candidates (first installed wins).
    pub code_fonts: Vec<String>,
    /// `editor.fontSize`
    pub code_size: f32,
    /// `editor.lineHeight`, resolved to pixels.
    pub line_height: f32,
    /// `codelens.ui.fontFamily`
    pub ui_fonts: Vec<String>,
    /// `codelens.ui.fontSize`
    pub ui_size: f32,
    /// `editor.tabSize`
    pub tab_size: usize,
    /// `editor.lineNumbers`: "on" or "off".
    pub line_numbers: bool,
    /// `codelens.defaultView`: open files in Full view instead of Diff.
    pub default_full: bool,
    /// `files.exclude`: glob patterns hidden from the file tree.
    pub files_exclude: Vec<String>,
    /// `diffEditor.renderSideBySide`: split (side-by-side) diff.
    pub split: bool,
    /// `codelens.turns.auto`: detect agent turns from bursts of edits.
    pub auto_turns: bool,
    /// `codelens.ai.command`: the AI CLI used by Explain. Empty = auto.
    pub ai_command: String,
    /// Why the file could not be read, if it couldn't.
    pub error: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            color_theme: MIDNIGHT.into(),
            auto_detect: false,
            preferred_dark: MIDNIGHT.into(),
            preferred_light: DAYLIGHT.into(),
            code_fonts: vec!["JetBrains Mono".into()],
            code_size: 13.5,
            line_height: 22.,
            ui_fonts: vec!["Inter".into()],
            ui_size: 13.,
            tab_size: 4,
            line_numbers: true,
            default_full: false,
            files_exclude: Vec::new(),
            split: false,
            auto_turns: true,
            ai_command: String::new(),
            error: None,
        }
    }
}

static CURRENT: LazyLock<RwLock<Arc<Settings>>> = LazyLock::new(Default::default);

/// The settings in effect.
pub fn get() -> Arc<Settings> {
    CURRENT.read().unwrap().clone()
}

/// codelens's config folder (`~/.config/codelens`, `~/Library/Application
/// Support/codelens`, `%APPDATA%\\codelens`).
pub fn config_root() -> PathBuf {
    paths::config_dir().unwrap_or_else(|| PathBuf::from(".codelens"))
}

pub fn path() -> PathBuf {
    config_root().join("settings.json")
}

/// Rereads `settings.json`. Returns true if anything changed.
pub fn reload() -> bool {
    let next = Arc::new(load());
    let mut current = CURRENT.write().unwrap();
    if **current == *next {
        return false;
    }
    *current = next;
    true
}

fn load() -> Settings {
    match std::fs::read_to_string(path()) {
        Ok(text) => match jsonc::parse(&text) {
            Ok(value) => from_value(&value),
            Err(err) => Settings {
                error: Some(format!("settings.json: {err}")),
                ..Default::default()
            },
        },
        Err(_) => Settings::default(),
    }
}

/// Reads known keys from a parsed settings object; unknown keys are ignored
/// (so a VS Code settings.json can be pasted in as-is).
pub fn from_value(v: &Value) -> Settings {
    let d = Settings::default();
    let str_of = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    let num_of = |key: &str| v.get(key).and_then(Value::as_f64).map(|n| n as f32);
    let code_size = num_of("editor.fontSize")
        .filter(|s| (6.0..=72.0).contains(s))
        .unwrap_or(d.code_size);
    // VS Code: 0 = automatic, below 8 = a multiple of the font size.
    let line_height = match num_of("editor.lineHeight").unwrap_or(0.) {
        h if h <= 0. => (code_size * 1.63).round(),
        h if h < 8. => (code_size * h).round(),
        h => h.min(200.),
    };
    let files_exclude = v
        .get("files.exclude")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter(|(_, on)| on.as_bool() == Some(true))
                .map(|(glob, _)| glob.clone())
                .collect()
        })
        .unwrap_or_default();
    Settings {
        color_theme: str_of("workbench.colorTheme").unwrap_or(d.color_theme),
        auto_detect: v
            .get("window.autoDetectColorScheme")
            .and_then(Value::as_bool)
            .unwrap_or(d.auto_detect),
        preferred_dark: str_of("workbench.preferredDarkColorTheme").unwrap_or(d.preferred_dark),
        preferred_light: str_of("workbench.preferredLightColorTheme").unwrap_or(d.preferred_light),
        code_fonts: str_of("editor.fontFamily")
            .map(|f| font_list(&f))
            .filter(|l| !l.is_empty())
            .unwrap_or(d.code_fonts),
        code_size,
        line_height,
        ui_fonts: str_of("codelens.ui.fontFamily")
            .map(|f| font_list(&f))
            .filter(|l| !l.is_empty())
            .unwrap_or(d.ui_fonts),
        ui_size: num_of("codelens.ui.fontSize")
            .filter(|s| (6.0..=40.0).contains(s))
            .unwrap_or(d.ui_size),
        tab_size: v
            .get("editor.tabSize")
            .and_then(Value::as_u64)
            .filter(|n| (1..=16).contains(n))
            .map_or(d.tab_size, |n| n as usize),
        line_numbers: str_of("editor.lineNumbers").as_deref() != Some("off"),
        default_full: str_of("codelens.defaultView").as_deref() == Some("full"),
        files_exclude,
        split: v
            .get("diffEditor.renderSideBySide")
            .and_then(Value::as_bool)
            .unwrap_or(d.split),
        auto_turns: v
            .get("codelens.turns.auto")
            .and_then(Value::as_bool)
            .unwrap_or(d.auto_turns),
        ai_command: str_of("codelens.ai.command").unwrap_or_default(),
        error: None,
    }
}

/// `"'Fira Code', Menlo, monospace"` → `["Fira Code", "Menlo", "monospace"]`.
fn font_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(|f| f.trim().trim_matches(|c| c == '\'' || c == '"').to_string())
        .filter(|f| !f.is_empty())
        .collect()
}

const TEMPLATE: &str = r#"// codelens settings: same format and names as VS Code's settings.json.
// Changes apply as soon as you save this file.
{
  // A built-in theme ("codelens Midnight", "codelens Daylight") or any VS Code
  // color theme installed in VS Code, Cursor, Windsurf or VSCodium, or added
  // with `codelens install-theme FILE.vsix`. Ctrl+K Ctrl+T browses them.
  "workbench.colorTheme": "codelens Midnight",

  // Follow the system light/dark mode, using these two themes.
  "window.autoDetectColorScheme": false,
  "workbench.preferredDarkColorTheme": "codelens Midnight",
  "workbench.preferredLightColorTheme": "codelens Daylight",

  "editor.fontFamily": "JetBrains Mono",
  "editor.fontSize": 13.5,
  // 0 = automatic; below 8 = a multiple of the font size; otherwise pixels.
  "editor.lineHeight": 0,
  "codelens.ui.fontFamily": "Inter",
  "codelens.ui.fontSize": 13,

  "editor.tabSize": 4,
  // "on" or "off"
  "editor.lineNumbers": "on",
  // How changed files open: "diff" or "full"
  "codelens.defaultView": "diff",
  // Diff layout: false = unified (one column), true = split (side by side)
  "diffEditor.renderSideBySide": false,

  // The AI command-line tool Explain uses. Empty: the first one installed of
  // claude, codex, gemini, cursor-agent, opencode, qwen. Or a name from that
  // list, or any command that reads a prompt on stdin and prints the answer,
  // e.g. "ollama run llama3.1" or "llm -m gpt-4o". Put {prompt} among the
  // arguments to pass the prompt as an argument instead.
  "codelens.ai.command": "",
  // Without hooks, treat a burst of edits after a quiet spell as a turn
  "codelens.turns.auto": true,

  // Hide files and folders from the file tree (glob patterns).
  "files.exclude": {
    "**/.DS_Store": true
  }
}
"#;

/// Creates `settings.json` with commented defaults if it doesn't exist yet.
pub fn ensure_file() -> std::io::Result<PathBuf> {
    let path = path();
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, TEMPLATE)?;
    }
    Ok(path)
}

/// Opens `settings.json` in a code editor: VS Code, Cursor, VSCodium,
/// Windsurf or Zed if installed, else the system's default app.
pub fn open_in_editor() {
    let path = match ensure_file() {
        Ok(path) => path,
        Err(err) => {
            crate::theme::set_notice(format!("Could not create settings.json: {err}"));
            return;
        }
    };
    for program in ["code", "cursor", "codium", "windsurf", "zed"] {
        if let Some(exe) = paths::find_program(program)
            && std::process::Command::new(exe).arg(&path).spawn().is_ok()
        {
            return;
        }
    }
    let opener = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
            .arg("-t")
            .arg(&path)
            .spawn()
    } else if cfg!(windows) {
        std::process::Command::new("notepad").arg(&path).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(&path).spawn()
    };
    if let Err(err) = opener {
        crate::theme::set_notice(format!("Could not open {}: {err}", path.display()));
    }
}

/// Sets a string setting in `settings.json`, keeping the user's comments and
/// layout: replaces the existing value, or adds the key at the top.
pub fn write_string(key: &str, value: &str) -> std::io::Result<()> {
    write_value(key, &Value::from(value))
}

/// Sets a string, number or boolean setting; see [`write_string`].
pub fn write_value(key: &str, value: &Value) -> std::io::Result<()> {
    let path = ensure_file()?;
    let text = std::fs::read_to_string(&path)?;
    std::fs::write(&path, set_value(&text, key, value))?;
    reload();
    Ok(())
}

#[cfg(test)]
fn set_string(text: &str, key: &str, value: &str) -> String {
    set_value(text, key, &Value::from(value))
}

fn set_value(text: &str, key: &str, value: &Value) -> String {
    let quoted = serde_json::to_string(value).unwrap_or_default();
    let needle = format!("\"{key}\"");
    // The first occurrence outside a line comment that is followed by `:` and
    // a string, number or boolean.
    let mut from = 0;
    while let Some(i) = text[from..].find(&needle) {
        let start = from + i;
        let line_start = text[..start].rfind('\n').map_or(0, |n| n + 1);
        let in_comment = text[line_start..start].contains("//");
        let after = &text[start + needle.len()..];
        let trimmed = after.trim_start();
        if !in_comment && let Some(rest) = trimmed.strip_prefix(':') {
            let rest_trim = rest.trim_start();
            if let Some(len) = scalar_len(rest_trim) {
                let value_start = text.len() - rest_trim.len();
                let mut out = String::with_capacity(text.len() + quoted.len());
                out.push_str(&text[..value_start]);
                out.push_str(&quoted);
                out.push_str(&text[value_start + len..]);
                return out;
            }
        }
        from = start + needle.len();
    }
    // Not present: add it right after the opening brace.
    match text.find('{') {
        Some(brace) => {
            let rest = &text[brace + 1..];
            let comma = if jsonc::strip(rest).trim_start().starts_with('}') {
                ""
            } else {
                ","
            };
            format!("{}\n  {needle}: {quoted}{comma}{}", &text[..=brace], rest)
        }
        None => format!("{{\n  {needle}: {quoted}\n}}\n"),
    }
}

/// Byte length of the JSON string, number, boolean or null at the start of `s`.
fn scalar_len(s: &str) -> Option<usize> {
    if s.starts_with('"') {
        return string_literal_len(s);
    }
    let len = s
        .find(|c: char| c == ',' || c == '}' || c == '\n' || c == '/' || c.is_whitespace())
        .unwrap_or(s.len());
    (len > 0 && !s.starts_with(['{', '['])).then_some(len)
}

/// Byte length of the JSON string literal at the start of `s`.
fn string_literal_len(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_vscode_keys() {
        let v = jsonc::parse(
            r#"{
              "workbench.colorTheme": "Dracula",
              "editor.fontFamily": "'Fira Code', Menlo, monospace",
              "editor.fontSize": 14,
              "editor.lineHeight": 1.5,
              "editor.tabSize": 2,
              "editor.lineNumbers": "off",
              "files.exclude": { "**/dist": true, "**/keep": false },
              "some.unknown": 1,
            }"#,
        )
        .unwrap();
        let s = from_value(&v);
        assert_eq!(s.color_theme, "Dracula");
        assert_eq!(s.code_fonts, ["Fira Code", "Menlo", "monospace"]);
        assert_eq!(s.code_size, 14.);
        assert_eq!(s.line_height, 21.);
        assert_eq!(s.tab_size, 2);
        assert!(!s.line_numbers);
        assert_eq!(s.files_exclude, ["**/dist"]);
    }

    #[test]
    fn defaults_and_template() {
        assert_eq!(from_value(&serde_json::json!({})), Settings::default());
        let template = from_value(&jsonc::parse(TEMPLATE).unwrap());
        assert_eq!(template.color_theme, MIDNIGHT);
        assert_eq!(template.files_exclude, ["**/.DS_Store"]);
    }

    #[test]
    fn writes_keep_comments() {
        let text = "{\n  // \"workbench.colorTheme\": \"old\"\n  \"workbench.colorTheme\": \"A\", // pick\n  \"x\": 1\n}";
        let out = set_string(text, "workbench.colorTheme", "Night \"Owl\"");
        assert!(out.contains("// \"workbench.colorTheme\": \"old\""));
        assert!(out.contains("\"workbench.colorTheme\": \"Night \\\"Owl\\\"\", // pick"));
        let v = jsonc::parse(&out).unwrap();
        assert_eq!(v["workbench.colorTheme"], "Night \"Owl\"");

        let added = set_string("{\n  \"x\": 1\n}", "workbench.colorTheme", "B");
        assert_eq!(jsonc::parse(&added).unwrap()["workbench.colorTheme"], "B");
        let n = set_value(
            "{ \"editor.fontSize\": 13.5, // size\n}",
            "editor.fontSize",
            &16.into(),
        );
        assert_eq!(n, "{ \"editor.fontSize\": 16, // size\n}");
        let b = set_value("{\"a\": true}", "a", &false.into());
        assert_eq!(jsonc::parse(&b).unwrap()["a"], false);
        let empty = set_string("{}", "workbench.colorTheme", "C");
        assert_eq!(jsonc::parse(&empty).unwrap()["workbench.colorTheme"], "C");
    }
}
