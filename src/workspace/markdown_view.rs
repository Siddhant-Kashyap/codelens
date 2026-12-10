//! Rendered Markdown preview. Blocks the change touched get a bar in the
//! margin (green added, blue modified, red where lines were removed), so the
//! preview still works as a review view.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, Context, Font, FontStyle, FontWeight, Hsla, InteractiveElement, InteractiveText,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, StrikethroughStyle,
    Styled, StyledText, TextRun, UnderlineStyle, Window, div, img, prelude::FluentBuilder, px,
    relative,
};

use super::{TogglePreview, Workspace};
use crate::doc::{Doc, RowKind};
use crate::markdown::{self, Align, Block, Span, Top};
use crate::theme::{self, Theme};

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Added,
    Modified,
    Removed,
}

/// A parsed Markdown file and which of its lines changed.
pub struct Preview {
    blocks: Vec<Top>,
    /// Per line of the current file.
    marks: Vec<Option<Mark>>,
}

impl Preview {
    pub fn new(doc: &Doc) -> Preview {
        let mut text = String::new();
        let mut marks = Vec::new();
        for row in doc.rows.iter().filter(|r| r.new_no.is_some()) {
            text.push_str(&row.text);
            text.push('\n');
            marks.push(match row.kind {
                RowKind::Added if row.modified => Some(Mark::Modified),
                RowKind::Added => Some(Mark::Added),
                _ if row.deleted_above => Some(Mark::Removed),
                _ => None,
            });
        }
        Preview {
            blocks: markdown::parse(&text),
            marks,
        }
    }

    fn mark(&self, lines: &std::ops::Range<usize>) -> Option<Mark> {
        let marks = self.marks.get(lines.clone()).unwrap_or_default();
        [Mark::Modified, Mark::Added, Mark::Removed]
            .into_iter()
            .find(|m| marks.contains(&Some(*m)))
    }
}

/// Inline text sizes and colors for one kind of block.
#[derive(Clone, Copy)]
struct Look {
    size: f32,
    weight: FontWeight,
    color: Hsla,
}

impl Workspace {
    pub(super) fn showing_preview(&self) -> bool {
        self.preview
            && self
                .open
                .as_ref()
                .is_some_and(|o| o.markdown.is_some() && !o.items.is_empty())
    }

    pub(super) fn toggle_preview(
        &mut self,
        _: &TogglePreview,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open.as_ref().is_some_and(|o| o.markdown.is_some()) {
            self.preview = !self.preview;
            cx.notify();
        }
    }

    pub(super) fn render_markdown(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.open.as_ref().unwrap();
        let preview = open.markdown.clone().unwrap();
        let base = open.rel.parent().map(Path::to_path_buf).unwrap_or_default();
        let r = Renderer {
            root: self.root.clone(),
            base,
            workspace: cx.entity().downgrade(),
        };
        let mut col = div()
            .w_full()
            .max_w(px(900.))
            .px(px(48.))
            .py(px(28.))
            .flex()
            .flex_col()
            .gap(px(14.));
        if preview.blocks.is_empty() {
            col = col.child(
                div()
                    .text_color(Theme::text_muted())
                    .child("This Markdown file is empty."),
            );
        }
        for (i, top) in preview.blocks.iter().enumerate() {
            let mark = preview.mark(&top.lines).map(|m| match m {
                Mark::Added => Theme::added(),
                Mark::Modified => Theme::modified(),
                Mark::Removed => Theme::removed(),
            });
            col = col.child(
                div()
                    .relative()
                    .child(r.block(&top.block, &format!("b{i}")))
                    .when_some(mark, |d, color| {
                        d.child(
                            div()
                                .absolute()
                                .left(px(-22.))
                                .top_0()
                                .bottom_0()
                                .w(px(3.))
                                .rounded_full()
                                .bg(color),
                        )
                    }),
            );
        }
        div()
            .id("markdown-preview")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.md_scroll)
            .flex()
            .flex_col()
            .items_center()
            .font_family(theme::ui_font())
            .child(col)
            .into_any_element()
    }
}

struct Renderer {
    root: PathBuf,
    /// Folder of the Markdown file, relative to the root.
    base: PathBuf,
    workspace: gpui::WeakEntity<Workspace>,
}

impl Renderer {
    fn prose(&self) -> Look {
        Look {
            size: f32::from(theme::ui_size()) + 1.5,
            weight: FontWeight::NORMAL,
            color: Theme::text(),
        }
    }

    fn block(&self, block: &Block, id: &str) -> AnyElement {
        match block {
            Block::Heading { level, spans } => {
                let size = match level {
                    1 => 28.,
                    2 => 22.,
                    3 => 18.,
                    4 => 16.,
                    _ => 14.5,
                };
                let look = Look {
                    size,
                    weight: if *level <= 2 {
                        FontWeight::BOLD
                    } else {
                        FontWeight::SEMIBOLD
                    },
                    color: if *level >= 5 {
                        Theme::text_muted()
                    } else {
                        Theme::text()
                    },
                };
                div()
                    .when(*level <= 2, |d| {
                        d.pb(px(8.)).border_b_1().border_color(Theme::border())
                    })
                    .when(*level <= 2, |d| d.mt(px(6.)))
                    .child(self.inline(spans, look, id))
                    .into_any_element()
            }
            Block::Paragraph(spans) => {
                // A paragraph of only images shows the images.
                let images: Vec<&Span> = spans
                    .iter()
                    .filter(|s| !(s.image.is_none() && s.text.trim().is_empty()))
                    .collect();
                if !images.is_empty() && images.iter().all(|s| s.image.is_some()) {
                    return div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .children(images.into_iter().map(|s| self.image(s)))
                        .into_any_element();
                }
                self.inline(spans, self.prose(), id)
            }
            Block::Code { lang, text } => self.code(lang.as_deref(), text),
            Block::Quote(blocks) => div()
                .pl(px(16.))
                .border_l(px(3.))
                .border_color(Theme::border_strong())
                .text_color(Theme::text_muted())
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(
                    blocks
                        .iter()
                        .enumerate()
                        .map(|(i, b)| self.block(b, &format!("{id}q{i}"))),
                )
                .into_any_element(),
            Block::List { start, items } => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(items.iter().enumerate().map(|(i, item)| {
                    let marker: AnyElement = match (item.checked, start) {
                        (Some(done), _) => checkbox(done),
                        (None, Some(n)) => div()
                            .min_w(px(22.))
                            .text_color(Theme::text_muted())
                            .child(format!("{}.", n + i as u64))
                            .into_any_element(),
                        (None, None) => div()
                            .w(px(22.))
                            .h(px(self.prose().size * 1.6))
                            .flex()
                            .items_center()
                            .child(div().size(px(5.)).rounded_full().bg(Theme::text_muted()))
                            .into_any_element(),
                    };
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.))
                        .child(div().flex_none().child(marker))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .when(item.checked == Some(true), |d| {
                                    d.text_color(Theme::text_muted())
                                })
                                .children(
                                    item.blocks
                                        .iter()
                                        .enumerate()
                                        .map(|(j, b)| self.block(b, &format!("{id}l{i}_{j}"))),
                                ),
                        )
                }))
                .into_any_element(),
            Block::Table { aligns, head, rows } => {
                let cell = |spans: &Vec<Span>, col: usize, header: bool, cid: String| {
                    let align = aligns.get(col).copied().unwrap_or(Align::Left);
                    let mut look = self.prose();
                    look.size -= 1.;
                    if header {
                        look.weight = FontWeight::SEMIBOLD;
                    }
                    div()
                        .flex_1()
                        .min_w(px(60.))
                        .px_3()
                        .py(px(6.))
                        .flex()
                        .when(align == Align::Center, |d| d.justify_center())
                        .when(align == Align::Right, |d| d.justify_end())
                        .when(col > 0, |d| d.border_l_1().border_color(Theme::border()))
                        .child(self.inline(spans, look, &cid))
                };
                let row = |cells: &Vec<Vec<Span>>, header: bool, r: usize| {
                    div()
                        .flex()
                        .flex_row()
                        .when(header, |d| d.bg(Theme::raised()))
                        .when(r > 0 || !header, |d| {
                            d.border_t_1().border_color(Theme::border())
                        })
                        .children(cells.iter().enumerate().map(|(c, spans)| {
                            cell(spans, c, header, format!("{id}t{r}_{c}_{header}"))
                        }))
                };
                div()
                    .rounded_md()
                    .border_1()
                    .border_color(Theme::border())
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(row(head, true, 0))
                    .children(
                        rows.iter()
                            .enumerate()
                            .map(|(r, cells)| row(cells, false, r + 1)),
                    )
                    .into_any_element()
            }
            Block::Rule => div()
                .my(px(4.))
                .h(px(1.))
                .bg(Theme::border_strong())
                .into_any_element(),
        }
    }

    /// Styled, wrapping text; links are clickable.
    fn inline(&self, spans: &[Span], look: Look, id: &str) -> AnyElement {
        let mut text = String::new();
        let mut runs = Vec::new();
        let mut links: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        for span in spans {
            let shown = if span.image.is_some() {
                format!("[image: {}]", span.text)
            } else {
                span.text.clone()
            };
            if shown.is_empty() {
                continue;
            }
            let start = text.len();
            text.push_str(&shown);
            let family: SharedString = if span.code {
                theme::code_font()
            } else {
                theme::ui_font()
            };
            let color = if span.link.is_some() {
                Theme::cyan()
            } else if span.code {
                Theme::text_soft()
            } else {
                look.color
            };
            runs.push(TextRun {
                len: shown.len(),
                font: Font {
                    family,
                    weight: if span.bold {
                        FontWeight::BOLD
                    } else {
                        look.weight
                    },
                    style: if span.italic {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    },
                    ..gpui::font(theme::ui_font())
                },
                color,
                background_color: span.code.then(Theme::raised),
                underline: span.link.as_ref().map(|_| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(theme::alpha(Theme::cyan(), 0.45)),
                    wavy: false,
                }),
                strikethrough: span.strike.then(|| StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(look.color),
                }),
            });
            if let Some(link) = &span.link {
                links.push((start..text.len(), link.clone()));
            }
        }
        let styled = StyledText::new(text).with_runs(runs);
        let container = div()
            .text_size(px(look.size))
            .line_height(relative(1.6))
            .text_color(look.color);
        if links.is_empty() {
            return container.child(styled).into_any_element();
        }
        let ranges: Vec<_> = links.iter().map(|(r, _)| r.clone()).collect();
        let targets: Vec<String> = links.into_iter().map(|(_, t)| t).collect();
        let (root, base, workspace) =
            (self.root.clone(), self.base.clone(), self.workspace.clone());
        container
            .child(
                InteractiveText::new(SharedString::from(format!("md-{id}")), styled).on_click(
                    ranges,
                    move |ix, _, cx| {
                        let target = &targets[ix];
                        if target.contains("://") || target.starts_with("mailto:") {
                            cx.open_url(target);
                            return;
                        }
                        // A link to another file in the project opens it here.
                        let path = target.split('#').next().unwrap_or("");
                        if path.is_empty() {
                            return;
                        }
                        let rel = normalize(&base.join(path));
                        if root.join(&rel).is_file() {
                            workspace
                                .update(cx, |this, cx| this.open_file(rel, cx))
                                .ok();
                        }
                    },
                ),
            )
            .into_any_element()
    }

    fn image(&self, span: &Span) -> AnyElement {
        let src = span.image.clone().unwrap_or_default();
        let alt = if span.text.is_empty() {
            "image"
        } else {
            span.text.as_str()
        };
        if src.contains("://") {
            // No network access (badges and hosted images): a small chip.
            return placeholder(alt);
        }
        let path = self.root.join(normalize(&self.base.join(&src)));
        if !path.is_file() {
            return placeholder(&format!("{alt} (not found: {src})"));
        }
        img(path)
            .max_w(px(800.))
            .max_h(px(520.))
            .rounded_md()
            .into_any_element()
    }

    fn code(&self, lang: Option<&str>, text: &str) -> AnyElement {
        let highlighted = crate::syntax::highlight(lang.and_then(markdown::code_lang), text);
        let lines = text.lines().enumerate().map(|(i, line)| {
            let spans = highlighted.get(i).cloned().unwrap_or_default();
            let highlights: Vec<_> = spans
                .iter()
                .filter(|(r, _)| r.end <= line.len())
                .map(|(r, class)| (r.clone(), theme::syntax_style(*class)))
                .collect();
            div()
                .min_h(theme::line_height())
                .whitespace_nowrap()
                .child(StyledText::new(line.to_string()).with_highlights(highlights))
        });
        div()
            .rounded_lg()
            .bg(Theme::gutter_bg())
            .border_1()
            .border_color(Theme::border())
            .px_4()
            .py_3()
            .overflow_hidden()
            .font_family(theme::code_font())
            .text_size(theme::code_size())
            .line_height(theme::line_height())
            .text_color(Theme::text())
            .when_some(lang.filter(|l| !l.is_empty()), |d, lang| {
                d.child(
                    div()
                        .mb_1()
                        .font_family(theme::ui_font())
                        .text_size(px(10.5))
                        .text_color(Theme::text_faint())
                        .child(lang.split_whitespace().next().unwrap_or("").to_uppercase()),
                )
            })
            .children(lines)
            .into_any_element()
    }
}

fn checkbox(done: bool) -> AnyElement {
    div()
        .w(px(22.))
        .pt(px(4.))
        .child(
            div()
                .size(px(15.))
                .rounded(px(4.))
                .border_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .when(done, |d| {
                    d.bg(Theme::cyan())
                        .border_color(Theme::cyan())
                        .text_color(Theme::on_accent())
                        .child("\u{2713}")
                })
                .when(!done, |d| d.border_color(Theme::border_strong())),
        )
        .into_any_element()
}

fn placeholder(text: &str) -> AnyElement {
    div()
        .px_2()
        .py(px(2.))
        .rounded_md()
        .border_1()
        .border_dashed()
        .border_color(Theme::border_strong())
        .text_size(px(11.5))
        .text_color(Theme::text_muted())
        .child(text.to_string())
        .into_any_element()
}

/// Resolves `.` and `..` without touching the disk; never climbs above the
/// project root.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::Normal(p) => out.push(p),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_paths_stay_inside() {
        assert_eq!(
            normalize(Path::new("docs/../README.md")),
            PathBuf::from("README.md")
        );
        assert_eq!(
            normalize(Path::new("../../etc/passwd")),
            PathBuf::from("etc/passwd")
        );
        assert_eq!(normalize(Path::new("a/./b.md")), PathBuf::from("a/b.md"));
    }
}
