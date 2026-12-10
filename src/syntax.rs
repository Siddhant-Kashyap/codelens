//! Language detection and tree-sitter syntax highlighting.
//!
//! Highlighting is theme-independent: each span carries a [`Class`] index,
//! and the UI layer maps classes to colors.

use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Python,
    Go,
    Java,
    Css,
    Html,
    Json,
}

impl Lang {
    pub fn detect(path: &Path) -> Option<Lang> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "rs" => Lang::Rust,
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "py" | "pyi" => Lang::Python,
            "go" => Lang::Go,
            "java" => Lang::Java,
            "css" | "scss" | "less" => Lang::Css,
            "html" | "htm" => Lang::Html,
            "json" | "jsonc" | "json5" => Lang::Json,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::TypeScript => "TypeScript",
            Lang::Tsx => "TypeScript React",
            Lang::JavaScript => "JavaScript",
            Lang::Python => "Python",
            Lang::Go => "Go",
            Lang::Java => "Java",
            Lang::Css => "CSS",
            Lang::Html => "HTML",
            Lang::Json => "JSON",
        }
    }
}

/// Capture names we recognize. Order matters: the index is the [`Class`].
pub const CAPTURE_NAMES: &[&str] = &[
    "attribute",
    "comment",
    "constant",
    "constant.builtin",
    "constructor",
    "function",
    "function.builtin",
    "function.method",
    "keyword",
    "label",
    "module",
    "number",
    "operator",
    "property",
    "punctuation",
    "punctuation.special",
    "string",
    "string.special",
    "escape",
    "tag",
    "type",
    "type.builtin",
    "variable.builtin",
    "variable.parameter",
    "embedded",
    "string.special.key",
];

/// Index into [`CAPTURE_NAMES`].
pub type Class = u8;

/// Highlight spans for one line: byte ranges within that line.
pub type LineSpans = Vec<(Range<usize>, Class)>;

struct Configs {
    rust: HighlightConfiguration,
    typescript: HighlightConfiguration,
    tsx: HighlightConfiguration,
    javascript: HighlightConfiguration,
    python: HighlightConfiguration,
    go: HighlightConfiguration,
    java: HighlightConfiguration,
    css: HighlightConfiguration,
    html: HighlightConfiguration,
    json: HighlightConfiguration,
}

fn build(
    lang: tree_sitter::Language,
    name: &str,
    highlights: &str,
    injections: &str,
    locals: &str,
) -> HighlightConfiguration {
    let mut cfg = HighlightConfiguration::new(lang, name, highlights, injections, locals)
        .unwrap_or_else(|e| panic!("invalid {name} highlight query: {e}"));
    cfg.configure(CAPTURE_NAMES);
    cfg
}

fn configs() -> &'static Configs {
    static CONFIGS: OnceLock<Configs> = OnceLock::new();
    CONFIGS.get_or_init(|| {
        use tree_sitter_javascript as js;
        use tree_sitter_typescript as ts;
        let js_hl = format!("{}\n{}", js::HIGHLIGHT_QUERY, js::JSX_HIGHLIGHT_QUERY);
        let ts_hl = format!("{}\n{}", js::HIGHLIGHT_QUERY, ts::HIGHLIGHTS_QUERY);
        let tsx_hl = format!(
            "{}\n{}\n{}",
            js::HIGHLIGHT_QUERY,
            js::JSX_HIGHLIGHT_QUERY,
            ts::HIGHLIGHTS_QUERY
        );
        let ts_locals = format!("{}\n{}", js::LOCALS_QUERY, ts::LOCALS_QUERY);
        Configs {
            rust: build(
                tree_sitter_rust::LANGUAGE.into(),
                "rust",
                tree_sitter_rust::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            typescript: build(
                ts::LANGUAGE_TYPESCRIPT.into(),
                "typescript",
                &ts_hl,
                "",
                &ts_locals,
            ),
            tsx: build(ts::LANGUAGE_TSX.into(), "tsx", &tsx_hl, "", &ts_locals),
            javascript: build(
                js::LANGUAGE.into(),
                "javascript",
                &js_hl,
                "",
                js::LOCALS_QUERY,
            ),
            python: build(
                tree_sitter_python::LANGUAGE.into(),
                "python",
                tree_sitter_python::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            go: build(
                tree_sitter_go::LANGUAGE.into(),
                "go",
                tree_sitter_go::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            java: build(
                tree_sitter_java::LANGUAGE.into(),
                "java",
                tree_sitter_java::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            css: build(
                tree_sitter_css::LANGUAGE.into(),
                "css",
                tree_sitter_css::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
            html: build(
                tree_sitter_html::LANGUAGE.into(),
                "html",
                tree_sitter_html::HIGHLIGHTS_QUERY,
                tree_sitter_html::INJECTIONS_QUERY,
                "",
            ),
            json: build(
                tree_sitter_json::LANGUAGE.into(),
                "json",
                tree_sitter_json::HIGHLIGHTS_QUERY,
                "",
                "",
            ),
        }
    })
}

fn config_for(lang: Lang) -> &'static HighlightConfiguration {
    let c = configs();
    match lang {
        Lang::Rust => &c.rust,
        Lang::TypeScript => &c.typescript,
        Lang::Tsx => &c.tsx,
        Lang::JavaScript => &c.javascript,
        Lang::Python => &c.python,
        Lang::Go => &c.go,
        Lang::Java => &c.java,
        Lang::Css => &c.css,
        Lang::Html => &c.html,
        Lang::Json => &c.json,
    }
}

/// Embedded languages, e.g. `<script>` and `<style>` inside HTML.
fn injection(name: &str) -> Option<&'static HighlightConfiguration> {
    let c = configs();
    match name {
        "javascript" | "js" | "jsx" => Some(&c.javascript),
        "typescript" | "ts" => Some(&c.typescript),
        "tsx" => Some(&c.tsx),
        "css" => Some(&c.css),
        "html" => Some(&c.html),
        "rust" => Some(&c.rust),
        "python" => Some(&c.python),
        "go" => Some(&c.go),
        "java" => Some(&c.java),
        "json" => Some(&c.json),
        _ => None,
    }
}

/// Highlights `source` and returns spans per line (`source.lines()` order).
/// Falls back to no highlighting if the parser fails.
pub fn highlight(lang: Option<Lang>, source: &str) -> Vec<LineSpans> {
    let line_count = source.lines().count();
    let mut out: Vec<LineSpans> = vec![Vec::new(); line_count];
    let Some(lang) = lang else { return out };

    // Byte offset at which each line starts.
    let mut line_starts = Vec::with_capacity(line_count + 1);
    line_starts.push(0);
    for (i, b) in source.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(i + 1);
        }
    }

    let mut highlighter = Highlighter::new();
    let Ok(events) =
        highlighter.highlight(config_for(lang), source.as_bytes(), None, None, |name| {
            injection(name)
        })
    else {
        return out;
    };

    let mut stack: Vec<Class> = Vec::new();
    for event in events {
        let Ok(event) = event else { break };
        match event {
            HighlightEvent::HighlightStart(h) => stack.push(h.0 as Class),
            HighlightEvent::HighlightEnd => {
                stack.pop();
            }
            HighlightEvent::Source { start, end } => {
                let Some(&class) = stack.last() else { continue };
                // Split the span at line boundaries.
                let mut line = line_starts.partition_point(|&s| s <= start) - 1;
                let mut pos = start;
                while pos < end && line < line_count {
                    let line_start = line_starts[line];
                    let line_end = line_starts
                        .get(line + 1)
                        .map(|&s| s - 1)
                        .unwrap_or(source.len());
                    let seg_end = end.min(line_end);
                    if seg_end > pos {
                        out[line].push((pos - line_start..seg_end - line_start, class));
                    }
                    pos = line_end + 1;
                    line += 1;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_query_compiles_and_highlights() {
        let samples = [
            (Lang::Rust, "fn main() { let x = 1; }"),
            (Lang::TypeScript, "const x: number = 1;\nfunction f() {}"),
            (
                Lang::Tsx,
                "export const A = () => <div className=\"a\">hi</div>;",
            ),
            (Lang::JavaScript, "const a = () => <b>{1}</b>;"),
            (Lang::Python, "def f(x):\n    return x + 1"),
            (Lang::Go, "package main\nfunc main() {}"),
            (Lang::Java, "class A { void f() { int x = 1; } }"),
            (Lang::Css, ".a { color: red; }"),
            (
                Lang::Html,
                "<div><script>let a = 1;</script><style>.a{}</style></div>",
            ),
            (Lang::Json, "{\"a\": [1, true, null]}"),
        ];
        for (lang, src) in samples {
            let spans = highlight(Some(lang), src);
            assert_eq!(spans.len(), src.lines().count(), "{lang:?}");
            assert!(
                spans.iter().any(|l| !l.is_empty()),
                "{lang:?} produced no spans"
            );
        }
    }

    #[test]
    fn spans_split_across_lines() {
        let src = "/* a\nb */\nfn x() {}";
        let spans = highlight(Some(Lang::Rust), src);
        assert_eq!(spans[0][0].0, 0..4);
        assert_eq!(spans[1][0].0, 0..4);
    }
}
