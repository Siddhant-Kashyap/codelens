//! Markdown → a small block tree for the preview, with each top-level block's
//! source lines so changed blocks can be marked.

use std::ops::Range;
use std::path::Path;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use crate::syntax::Lang;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
    /// An image: `text` is its alt text, this its source.
    pub image: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Paragraph(Vec<Span>),
    Code {
        lang: Option<String>,
        text: String,
    },
    List {
        start: Option<u64>,
        items: Vec<Item>,
    },
    Quote(Vec<Block>),
    Table {
        aligns: Vec<Align>,
        head: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Rule,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// `Some` for task list items: `- [x] done`.
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

/// A top-level block and the 0-based source lines it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Top {
    pub block: Block,
    pub lines: Range<usize>,
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "mdx" | "markdown"))
}

/// The highlighter for a fenced code block's info string (```rust).
pub fn code_lang(info: &str) -> Option<Lang> {
    let word = info.split([' ', ',', '{']).next()?.to_ascii_lowercase();
    let ext = match word.as_str() {
        "rust" => "rs",
        "typescript" => "ts",
        "javascript" | "node" => "js",
        "python" | "python3" => "py",
        "golang" => "go",
        "jsonc" | "json5" => "json",
        "scss" | "less" => "css",
        other => other,
    };
    Lang::detect(Path::new(&format!("x.{ext}")))
}

enum Frame {
    Quote(Vec<Block>),
    List {
        start: Option<u64>,
        items: Vec<Item>,
    },
    Item {
        checked: Option<bool>,
        blocks: Vec<Block>,
    },
    Para {
        spans: Vec<Span>,
        /// Text directly inside a tight list item, with no paragraph tag.
        implicit: bool,
    },
    Heading(u8, Vec<Span>),
    Code(Option<String>, String),
    Html(String),
    Table {
        aligns: Vec<Align>,
        head: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Row(Vec<Vec<Span>>),
    Cell(Vec<Span>),
}

#[derive(Default)]
struct Style {
    bold: usize,
    italic: usize,
    strike: usize,
    links: Vec<String>,
    image: Option<String>,
}

struct Builder<'a> {
    src: &'a str,
    stack: Vec<Frame>,
    out: Vec<Top>,
    style: Style,
    /// Byte offset where the current top-level block started.
    top_start: usize,
    line_starts: Vec<usize>,
}

impl Builder<'_> {
    fn line_of(&self, offset: usize) -> usize {
        self.line_starts
            .partition_point(|&s| s <= offset)
            .saturating_sub(1)
    }

    fn emit(&mut self, block: Block, end: usize) {
        self.close_implicit();
        match self.stack.last_mut() {
            Some(Frame::Quote(blocks)) | Some(Frame::Item { blocks, .. }) => blocks.push(block),
            _ => {
                let first = self.line_of(self.top_start);
                // Ignore trailing blank lines the parser includes in the range.
                let end = self.top_start
                    + self.src[self.top_start..end.min(self.src.len())]
                        .trim_end()
                        .len();
                let last = self.line_of(end.saturating_sub(1).max(self.top_start));
                self.out.push(Top {
                    block,
                    lines: first..last + 1,
                });
            }
        }
    }

    /// Ends an implicit paragraph before a nested block starts or ends.
    fn close_implicit(&mut self) {
        if let Some(Frame::Para { implicit: true, .. }) = self.stack.last() {
            let Some(Frame::Para { spans, .. }) = self.stack.pop() else {
                unreachable!()
            };
            if let Some(Frame::Item { blocks, .. }) = self.stack.last_mut() {
                blocks.push(Block::Paragraph(spans));
            }
        }
    }

    fn push_span(&mut self, text: &str, code: bool) {
        let span = Span {
            text: text.to_string(),
            bold: self.style.bold > 0,
            italic: self.style.italic > 0,
            strike: self.style.strike > 0,
            code,
            link: self.style.links.last().cloned(),
            image: self.style.image.clone(),
        };
        match self.stack.last_mut() {
            Some(Frame::Para { spans, .. })
            | Some(Frame::Heading(_, spans))
            | Some(Frame::Cell(spans)) => {
                // Alt text of an image collects into one span.
                if span.image.is_some()
                    && let Some(prev) = spans.last_mut()
                    && prev.image == span.image
                {
                    prev.text.push_str(&span.text);
                    return;
                }
                spans.push(span);
            }
            Some(Frame::Code(_, buf)) | Some(Frame::Html(buf)) => buf.push_str(text),
            _ => self.stack.push(Frame::Para {
                spans: vec![span],
                implicit: true,
            }),
        }
    }
}

pub fn parse(text: &str) -> Vec<Top> {
    let mut line_starts = vec![0];
    line_starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let mut b = Builder {
        src: text,
        stack: Vec::new(),
        out: Vec::new(),
        style: Style::default(),
        top_start: 0,
        line_starts,
    };
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;

    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        if b.stack.is_empty() && matches!(event, Event::Start(_) | Event::Rule | Event::Html(_)) {
            b.top_start = range.start;
        }
        match event {
            Event::Start(tag) => {
                let frame = match tag {
                    Tag::Paragraph => Frame::Para {
                        spans: Vec::new(),
                        implicit: false,
                    },
                    Tag::Heading { level, .. } => Frame::Heading(level as u8, Vec::new()),
                    Tag::BlockQuote(_) => Frame::Quote(Vec::new()),
                    Tag::CodeBlock(kind) => Frame::Code(
                        match kind {
                            CodeBlockKind::Fenced(info) if !info.is_empty() => {
                                Some(info.to_string())
                            }
                            _ => None,
                        },
                        String::new(),
                    ),
                    Tag::MetadataBlock(_) => Frame::Code(Some("yaml".into()), String::new()),
                    Tag::HtmlBlock => Frame::Html(String::new()),
                    Tag::List(start) => Frame::List {
                        start,
                        items: Vec::new(),
                    },
                    Tag::Item => Frame::Item {
                        checked: None,
                        blocks: Vec::new(),
                    },
                    Tag::Table(aligns) => Frame::Table {
                        aligns: aligns
                            .iter()
                            .map(|a| match a {
                                Alignment::Center => Align::Center,
                                Alignment::Right => Align::Right,
                                _ => Align::Left,
                            })
                            .collect(),
                        head: Vec::new(),
                        rows: Vec::new(),
                    },
                    Tag::TableHead | Tag::TableRow => Frame::Row(Vec::new()),
                    Tag::TableCell => Frame::Cell(Vec::new()),
                    Tag::Emphasis => {
                        b.style.italic += 1;
                        continue;
                    }
                    Tag::Strong => {
                        b.style.bold += 1;
                        continue;
                    }
                    Tag::Strikethrough => {
                        b.style.strike += 1;
                        continue;
                    }
                    Tag::Link { dest_url, .. } => {
                        b.style.links.push(dest_url.to_string());
                        continue;
                    }
                    Tag::Image { dest_url, .. } => {
                        b.style.image = Some(dest_url.to_string());
                        continue;
                    }
                    _ => continue,
                };
                if !matches!(frame, Frame::Cell(_) | Frame::Row(_)) {
                    b.close_implicit();
                }
                b.stack.push(frame);
            }
            Event::End(tag) => match tag {
                TagEnd::Emphasis => b.style.italic = b.style.italic.saturating_sub(1),
                TagEnd::Strong => b.style.bold = b.style.bold.saturating_sub(1),
                TagEnd::Strikethrough => b.style.strike = b.style.strike.saturating_sub(1),
                TagEnd::Link => {
                    b.style.links.pop();
                }
                TagEnd::Image => {
                    // An image with no alt text still needs a span.
                    let src = b.style.image.take();
                    let has_span = match b.stack.last() {
                        Some(Frame::Para { spans, .. })
                        | Some(Frame::Heading(_, spans))
                        | Some(Frame::Cell(spans)) => spans.last().is_some_and(|s| s.image == src),
                        _ => false,
                    };
                    if !has_span {
                        b.style.image = src;
                        b.push_span("", false);
                        b.style.image = None;
                    }
                }
                TagEnd::TableCell => {
                    if let Some(Frame::Cell(spans)) = b.stack.pop()
                        && let Some(Frame::Row(cells)) = b.stack.last_mut()
                    {
                        cells.push(spans);
                    }
                }
                TagEnd::TableHead | TagEnd::TableRow => {
                    if let Some(Frame::Row(cells)) = b.stack.pop()
                        && let Some(Frame::Table { head, rows, .. }) = b.stack.last_mut()
                    {
                        if tag == TagEnd::TableHead {
                            *head = cells;
                        } else {
                            rows.push(cells);
                        }
                    }
                }
                TagEnd::Item => {
                    b.close_implicit();
                    if let Some(Frame::Item { checked, blocks }) = b.stack.pop()
                        && let Some(Frame::List { items, .. }) = b.stack.last_mut()
                    {
                        items.push(Item { checked, blocks });
                    }
                }
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::BlockQuote(_)
                | TagEnd::CodeBlock
                | TagEnd::MetadataBlock(_)
                | TagEnd::HtmlBlock
                | TagEnd::List(_)
                | TagEnd::Table => {
                    b.close_implicit();
                    let block = match b.stack.pop() {
                        Some(Frame::Para { spans, .. }) => Block::Paragraph(spans),
                        Some(Frame::Heading(level, spans)) => Block::Heading { level, spans },
                        Some(Frame::Quote(blocks)) => Block::Quote(blocks),
                        Some(Frame::Code(lang, mut text)) => {
                            if text.ends_with('\n') {
                                text.pop();
                            }
                            Block::Code { lang, text }
                        }
                        Some(Frame::Html(text)) => match html_block(&text) {
                            Some(block) => block,
                            None => continue,
                        },
                        Some(Frame::List { start, items }) => Block::List { start, items },
                        Some(Frame::Table { aligns, head, rows }) => {
                            Block::Table { aligns, head, rows }
                        }
                        _ => continue,
                    };
                    b.emit(block, range.end);
                }
                _ => {}
            },
            Event::Text(t) => b.push_span(&t, false),
            Event::Code(t) => b.push_span(&t, true),
            Event::InlineMath(t) | Event::DisplayMath(t) => b.push_span(&t, true),
            Event::InlineHtml(t) => b.push_span(&t, true),
            Event::Html(t) => match b.stack.last_mut() {
                Some(Frame::Html(buf)) => buf.push_str(&t),
                _ => {
                    if let Some(block) = html_block(&t) {
                        b.emit(block, range.end)
                    }
                }
            },
            Event::SoftBreak => b.push_span(" ", false),
            Event::HardBreak => b.push_span("\n", false),
            Event::Rule => b.emit(Block::Rule, range.end),
            Event::TaskListMarker(done) => {
                if let Some(Frame::Item { checked, .. }) = b.stack.last_mut() {
                    *checked = Some(done);
                }
            }
            Event::FootnoteReference(t) => b.push_span(&format!("[{t}]"), false),
        }
    }
    b.out
}

/// Raw HTML as GitHub shows it, roughly: `<img>` tags become images, other
/// tags are dropped and their text kept. None if nothing visible is left
/// (e.g. a lone `<div align="center">`).
fn html_block(html: &str) -> Option<Block> {
    let mut spans = Vec::new();
    let mut text = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let after = &rest[open..];
        if let Some(body) = after.strip_prefix("<!--") {
            rest = body.find("-->").map_or("", |end| &body[end + 3..]);
            continue;
        }
        let Some(close) = after.find('>') else {
            text.push_str(after);
            rest = "";
            break;
        };
        let tag = &after[1..close];
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match name.as_str() {
            "img" => {
                flush(&mut text, &mut spans);
                if let Some(src) = attr(tag, "src") {
                    spans.push(Span {
                        text: attr(tag, "alt").unwrap_or_default(),
                        image: Some(src),
                        ..Default::default()
                    });
                }
            }
            "br" | "p" | "div" | "li" | "tr" => text.push(' '),
            _ => {}
        }
        rest = &after[close + 1..];
    }
    text.push_str(rest);
    flush(&mut text, &mut spans);
    (!spans.is_empty()).then_some(Block::Paragraph(spans))
}

fn flush(text: &mut String, spans: &mut Vec<Span>) {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let decoded = collapsed
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    if !decoded.is_empty() {
        spans.push(Span {
            text: decoded,
            ..Default::default()
        });
    }
    text.clear();
}

/// The value of `name="…"` (or '…') in an HTML tag.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = tag[at + name.len()..].trim_start();
        if before_ok && let Some(value) = rest.strip_prefix('=') {
            let value = value.trim_start();
            let quote = value.chars().next()?;
            if quote == '"' || quote == '\'' {
                let inner = &value[1..];
                return inner.find(quote).map(|end| inner[..end].to_string());
            }
            let end = value
                .find(|c: char| c.is_whitespace() || c == '>')
                .unwrap_or(value.len());
            return Some(value[..end].to_string());
        }
        from = at + name.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn blocks_and_lines() {
        let doc = parse(
            "# Title\n\nSome **bold** and `code` with a [link](https://x.y).\n\n- one\n- [x] done\n  - nested\n\n```rust\nfn main() {}\n```\n\n> quote\n\n---\n",
        );
        let kinds: Vec<_> = doc
            .iter()
            .map(|t| match &t.block {
                Block::Heading { .. } => "h",
                Block::Paragraph(_) => "p",
                Block::List { .. } => "list",
                Block::Code { .. } => "code",
                Block::Quote(_) => "quote",
                Block::Rule => "rule",
                _ => "?",
            })
            .collect();
        assert_eq!(kinds, ["h", "p", "list", "code", "quote", "rule"]);
        assert_eq!(doc[0].lines, 0..1);
        assert_eq!(doc[2].lines, 4..7);
        assert_eq!(doc[3].lines, 8..11);

        let Block::Paragraph(spans) = &doc[1].block else {
            panic!()
        };
        assert_eq!(plain(spans), "Some bold and code with a link.");
        assert!(spans.iter().any(|s| s.bold && s.text == "bold"));
        assert!(spans.iter().any(|s| s.code && s.text == "code"));
        assert!(
            spans
                .iter()
                .any(|s| s.link.as_deref() == Some("https://x.y"))
        );

        let Block::List { items, .. } = &doc[2].block else {
            panic!()
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].checked, None);
        assert_eq!(items[1].checked, Some(true));
        assert!(matches!(items[1].blocks.last(), Some(Block::List { .. })));

        let Block::Code { lang, text } = &doc[3].block else {
            panic!()
        };
        assert_eq!(lang.as_deref(), Some("rust"));
        assert_eq!(text, "fn main() {}");
    }

    #[test]
    fn tables_and_images() {
        let doc = parse("| a | b |\n|:-|-:|\n| 1 | **2** |\n\n![logo](img/logo.png)\n");
        let Block::Table { aligns, head, rows } = &doc[0].block else {
            panic!()
        };
        assert_eq!(aligns, &[Align::Left, Align::Right]);
        assert_eq!(plain(&head[1]), "b");
        assert!(rows[0][1][0].bold);
        let Block::Paragraph(spans) = &doc[1].block else {
            panic!()
        };
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].image.as_deref(), Some("img/logo.png"));
        assert_eq!(spans[0].text, "logo");
    }

    #[test]
    fn html_like_github() {
        let doc = parse(
            "<div align=\"center\">\n\n# Hi\n\n<img src=\"docs/shot.png\" alt=\"A shot\" width=\"900\">\n\n</div>\n\n<p>Some <b>text</b> &amp; more</p>\n",
        );
        let kinds: Vec<_> = doc.iter().map(|t| &t.block).collect();
        assert_eq!(kinds.len(), 3, "{kinds:?}");
        assert!(matches!(kinds[0], Block::Heading { .. }));
        let Block::Paragraph(img) = kinds[1] else {
            panic!()
        };
        assert_eq!(img[0].image.as_deref(), Some("docs/shot.png"));
        assert_eq!(img[0].text, "A shot");
        let Block::Paragraph(p) = kinds[2] else {
            panic!()
        };
        assert_eq!(plain(p), "Some text & more");
    }

    #[test]
    fn fence_languages() {
        assert_eq!(code_lang("rust"), Some(Lang::Rust));
        assert_eq!(code_lang("typescript title=x"), Some(Lang::TypeScript));
        assert_eq!(code_lang("tsx"), Some(Lang::Tsx));
        assert_eq!(code_lang("bash"), None);
    }
}
