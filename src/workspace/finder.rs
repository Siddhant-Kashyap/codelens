//! Search everywhere (Ctrl+P): one box for file names and code across the
//! project. Enter opens the result with the match selected.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, ScrollStrategy, SharedString, Styled, StyledText,
    Task, UniformListScrollHandle, Window, div, prelude::FluentBuilder, px, uniform_list,
};

use super::{Jump, Pos, SearchEverywhere, Selection, Workspace};
use crate::doc;
use crate::find::{self, Corpus, Hits, Target};
use crate::theme::{self, Theme, file_badge};
use crate::tree::FileTree;

/// Rows shown at once.
const VISIBLE: usize = 14;
const ROW_H: f32 = 28.;

pub(super) struct Finder {
    query: String,
    /// The query is left from before: typing replaces it.
    replace: bool,
    corpus: Option<Arc<Corpus>>,
    changed: Arc<HashSet<PathBuf>>,
    files: Vec<PathBuf>,
    /// Line asked for with `name:120`.
    line: Option<u32>,
    code: Hits,
    selected: usize,
    /// Results for the current query are still on their way: file names
    /// (`naming`), then code.
    naming: bool,
    searching: bool,
    /// Enter was pressed before they arrived.
    open_first: bool,
    /// The newest search; older ones stop when it moves on.
    latest: Arc<AtomicU64>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    task: Option<Task<()>>,
}

impl Finder {
    fn len(&self) -> usize {
        self.files.len() + self.code.hits.len()
    }

    /// The file to open for row `ix`, and where in it.
    fn choice(&self, ix: usize) -> Option<(PathBuf, Option<Target>)> {
        if let Some(file) = self.files.get(ix) {
            let target = self.line.map(|line| Target {
                line,
                text: None,
                cols: None,
            });
            return Some((file.clone(), target));
        }
        let hit = self.code.hits.get(ix - self.files.len())?;
        Some((hit.file.clone(), Some(hit.target.clone())))
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        // Stops a search still running on other threads.
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
}

impl Workspace {
    pub(super) fn search_everywhere(
        &mut self,
        _: &SearchEverywhere,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(finder) = &self.finder {
            window.focus(&finder.focus, cx);
            return;
        }
        // Start from the selected code, or else from the last search.
        let query = self
            .selected_text()
            .filter(|t| !t.trim().is_empty() && t.len() <= find::MAX_QUERY)
            .unwrap_or_else(|| self.last_find.clone());
        let changed: Arc<HashSet<PathBuf>> =
            Arc::new(self.changes.iter().map(|c| c.path.clone()).collect());
        let finder = Finder {
            replace: !query.is_empty(),
            query,
            corpus: None,
            changed: changed.clone(),
            files: Vec::new(),
            line: None,
            code: Hits::default(),
            selected: 0,
            naming: true,
            searching: true,
            open_first: false,
            latest: Arc::default(),
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            task: None,
        };
        window.focus(&finder.focus, cx);
        self.settings_open = false;
        self.picker = None;
        self.pr_picker = None;
        self.finder = Some(finder);
        cx.notify();

        let root = self.root.clone();
        let commit = self.baseline().head_commit();
        let files: Option<Vec<PathBuf>> = self.tree.as_ref().map(|t| {
            let files = t.nodes.iter().filter(|n| !n.is_dir);
            files.map(|n| n.path.clone()).collect()
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let corpus = cx
                .background_executor()
                .spawn(async move {
                    let files = files.unwrap_or_else(|| {
                        let exclude = &crate::settings::get().files_exclude;
                        let nodes = FileTree::scan(&root, exclude).nodes;
                        let files = nodes.into_iter().filter(|n| !n.is_dir);
                        files.map(|n| n.path).collect()
                    });
                    Arc::new(Corpus::new(root, commit, files, &changed))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                if let Some(finder) = &mut this.finder {
                    finder.corpus = Some(corpus);
                    this.run_find(window, cx);
                }
            })
            .ok();
        });
        if let Some(finder) = &mut self.finder {
            finder.task = Some(task);
        }
    }

    fn close_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut finder) = self.finder.take() {
            self.last_find = finder.query.clone();
            // Freeing a big project's text takes a moment.
            let corpus = finder.corpus.take();
            finder.task = None;
            cx.background_executor()
                .spawn(async move { drop(corpus) })
                .detach();
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Searches for the current query: file names first, then code.
    fn run_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(finder) = &mut self.finder else {
            return;
        };
        finder.naming = true;
        finder.searching = true;
        finder.selected = 0;
        finder.scroll.scroll_to_item(0, ScrollStrategy::Top);
        // Still listing files: searched as soon as that is done.
        let Some(corpus) = finder.corpus.clone() else {
            return;
        };
        let latest = finder.latest.clone();
        let id = latest.fetch_add(1, Ordering::Relaxed) + 1;
        let query = finder.query.clone();
        finder.task = Some(cx.spawn_in(window, async move |this, cx| {
            let (names, q) = (corpus.clone(), query.clone());
            let (files, line) = cx
                .background_executor()
                .spawn(async move {
                    let (name, line) = find::split_line(&q);
                    (names.files(name), line)
                })
                .await;
            let shown = this.update_in(cx, |this, window, cx| {
                let Some(finder) = &mut this.finder else {
                    return;
                };
                // The old code results stay until the new ones are in, but a
                // moved selection must not point at something else.
                if finder.selected < finder.files.len() || finder.selected == 0 {
                    finder.selected = finder.selected.min(files.len().saturating_sub(1));
                }
                finder.files = files;
                finder.naming = false;
                finder.line = line;
                if finder.open_first && !finder.files.is_empty() {
                    this.open_choice(0, window, cx);
                }
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            let found = cx
                .background_executor()
                .spawn(async move {
                    let found = corpus.code(&query, &latest, id);
                    if found.is_some() && query.trim().is_empty() {
                        // Nothing to search for yet: read the files meanwhile.
                        corpus.warm(&latest, id);
                    }
                    found
                })
                .await;
            let Some(found) = found else { return };
            this.update_in(cx, |this, window, cx| {
                let Some(finder) = &mut this.finder else {
                    return;
                };
                finder.code = found;
                finder.searching = false;
                finder.selected = finder.selected.min(finder.len().saturating_sub(1));
                if std::mem::take(&mut finder.open_first) {
                    this.open_choice(0, window, cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn open_choice(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((rel, target)) = self.finder.as_ref().and_then(|f| f.choice(ix)) else {
            return;
        };
        self.close_finder(window, cx);
        let open = self.open.as_ref().is_some_and(|o| o.rel == rel) && self.loading.is_none();
        match target {
            Some(target) if open => self.land_on(&target),
            Some(target) => {
                self.pending_jump = Some(Jump::Found(target));
                self.open_file(rel, cx);
            }
            None => self.open_file(rel, cx),
        }
        cx.notify();
    }

    /// Scrolls the open file to a search result and selects the match.
    pub(super) fn land_on(&mut self, target: &Target) {
        // Results point into the source, so leave a Markdown preview.
        self.preview &= !self.showing_preview();
        let Some(open) = &mut self.open else { return };
        let rows = &open.doc.rows;
        let line = |r: &doc::Row| r.new_no;
        let Some(mut row) = rows
            .iter()
            .position(|r| line(r).is_some_and(|n| n >= target.line))
            .or_else(|| rows.iter().rposition(|r| line(r).is_some()))
        else {
            return;
        };
        // Lines moved since the search: the nearest one with the same text.
        let mut same = true;
        if let Some(text) = &target.text
            && rows[row].text != *text
        {
            let nearest = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| line(r).is_some() && r.text == *text)
                .min_by_key(|(_, r)| line(r).unwrap_or(0).abs_diff(target.line));
            match nearest {
                Some((r, _)) => row = r,
                None => same = false,
            }
        }
        let (start, lines, end) = match target.cols {
            Some(cols) if same => cols,
            _ => (0, 0, rows[row].text.len()),
        };
        // The match may span removed lines, which the search didn't see.
        let last = rows
            .iter()
            .enumerate()
            .skip(row)
            .filter(|(_, r)| line(r).is_some())
            .nth(lines)
            .map_or(row, |(r, _)| r);
        self.selection = Some(Selection {
            anchor: Pos { row, col: start },
            head: Pos {
                row: last,
                col: end,
            },
        });
        // Unfold the match and a few lines around it.
        open.collapsed = false;
        let around = row.saturating_sub(8)..(last + 9).min(open.revealed.len());
        for r in &mut open.revealed[around] {
            *r = true;
        }
        self.blame_row = None;
        self.relayout();
        if let Some(open) = &self.open {
            let ix = doc::item_for_row(&open.items, row);
            self.scroll
                .scroll_to_item_strict(ix, ScrollStrategy::Center);
        }
    }

    fn finder_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let Some(finder) = &mut self.finder else {
            return;
        };
        let ctrl = ks.modifiers.control || ks.modifiers.platform;
        let n = finder.len();
        let before = finder.query.clone();
        match ks.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                return self.close_finder(window, cx);
            }
            "enter" => {
                cx.stop_propagation();
                // Never open a result of the previous query.
                if finder.naming || (finder.searching && finder.selected >= finder.files.len()) {
                    finder.open_first = true;
                } else if n > 0 {
                    let ix = finder.selected;
                    self.open_choice(ix, window, cx);
                }
                return;
            }
            "up" if n > 0 => finder.selected = (finder.selected + n - 1) % n,
            "down" if n > 0 => finder.selected = (finder.selected + 1) % n,
            "pageup" => finder.selected = finder.selected.saturating_sub(VISIBLE),
            "pagedown" if n > 0 => finder.selected = (finder.selected + VISIBLE).min(n - 1),
            "backspace" => {
                if ctrl || finder.replace {
                    finder.query.clear();
                } else {
                    finder.query.pop();
                }
            }
            "a" if ctrl => finder.replace = !finder.query.is_empty(),
            "v" if ctrl => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    if finder.replace {
                        finder.query.clear();
                    }
                    finder.query.push_str(&text);
                }
            }
            _ => match &ks.key_char {
                Some(ch) if !ctrl && !ch.chars().any(char::is_control) => {
                    if finder.replace {
                        finder.query.clear();
                    }
                    finder.query.push_str(ch);
                }
                _ => return,
            },
        }
        cx.stop_propagation();
        if finder.query != before {
            finder.replace = false;
            finder.open_first = false;
            self.run_find(window, cx);
        } else {
            finder
                .scroll
                .scroll_to_item(finder.selected, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    pub(super) fn render_finder(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let finder = self.finder.as_ref()?;
        let n = finder.len();
        let typed = !finder.query.trim().is_empty();
        let footer = if !typed {
            "Finds files and code \u{b7} name:120 goes to a line \u{b7} paste a snippet to find it"
                .to_string()
        } else if finder.query.len() > find::MAX_QUERY {
            "That snippet is too long: use a shorter part of it".to_string()
        } else if finder.searching && n == 0 {
            "Searching\u{2026}".to_string()
        } else if n == 0 {
            "No files or code match".to_string()
        } else {
            let lines = finder.code.hits.len();
            let more = if finder.code.more { "+" } else { "" };
            let s = if lines == 1 { "" } else { "s" };
            format!(
                "{lines}{more} matching line{s} \u{b7} \u{2191} \u{2193} to choose \u{b7} Enter opens"
            )
        };
        // A snippet's line breaks, on one line.
        let shown = finder
            .query
            .lines()
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" \u{21b5} ");

        let list = uniform_list(
            "finder-rows",
            n,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|ix| this.render_finder_row(ix, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&finder.scroll)
        .h(px(ROW_H * n.min(VISIBLE) as f32))
        .w_full();

        let input = div()
            .h(px(34.))
            .px_3()
            .rounded_md()
            .bg(Theme::editor_bg())
            .border_1()
            .border_color(Theme::accent_border())
            .flex()
            .flex_row()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(Theme::text())
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when(finder.replace, |d| d.bg(Theme::selection()))
                    .child(shown),
            )
            .child(
                div()
                    .flex_none()
                    .ml(px(1.))
                    .w(px(1.5))
                    .h(px(15.))
                    .bg(Theme::cyan()),
            )
            .when(finder.query.is_empty(), |d| {
                d.child(
                    div()
                        .ml_1()
                        .text_color(Theme::text_faint())
                        .child("Search files and code in this project"),
                )
            });

        let panel = div()
            .id("finder")
            .key_context("Finder")
            .track_focus(&finder.focus)
            .on_key_down(cx.listener(|this, e, window, cx| this.finder_key(e, window, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(820.))
            .max_w_full()
            .p_2()
            .rounded_lg()
            .bg(Theme::raised())
            .border_1()
            .border_color(Theme::border_strong())
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_1()
            .font_family(theme::ui_font())
            .text_size(px(12.5))
            .child(input)
            .when(n > 0, |d| d.child(list))
            .child(
                div()
                    .mt_1()
                    .px_3()
                    .text_size(px(11.))
                    .text_color(Theme::text_faint())
                    .child(footer),
            );

        Some(
            div()
                .id("finder-backdrop")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(64.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_finder(window, cx)),
                )
                .child(panel)
                .into_any_element(),
        )
    }

    fn render_finder_row(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let finder = self.finder.as_ref()?;
        let active = ix == finder.selected;
        let hit = ix
            .checked_sub(finder.files.len())
            .map(|i| &finder.code.hits[i]);
        let path = match hit {
            Some(hit) => &hit.file,
            None => &finder.files[ix],
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder = path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let (badge, badge_color) = file_badge(path);
        let main = match hit {
            Some(hit) => {
                let style = HighlightStyle {
                    background_color: Some(Theme::search()),
                    ..Default::default()
                };
                div()
                    .font_family(theme::code_font())
                    .text_size(px(12.))
                    .text_color(Theme::text_soft())
                    .child(
                        StyledText::new(SharedString::from(hit.excerpt.clone()))
                            .with_highlights([(hit.mark.clone(), style)]),
                    )
            }
            None => div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(Theme::text())
                .child(match finder.line {
                    Some(line) => format!("{name}:{line}"),
                    None => name.clone(),
                }),
        };
        let detail = match hit {
            Some(hit) => format!("{name}:{}", hit.line),
            None => folder,
        };
        let tag = match hit {
            Some(hit) if hit.definition => Some(("definition", Theme::cyan())),
            _ if finder.changed.contains(path) => Some(("changed", Theme::modified())),
            _ => None,
        };
        Some(
            div()
                .id(("find", ix))
                .h(px(ROW_H))
                .w_full()
                .px_3()
                .rounded_md()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .when(active, |d| d.bg(Theme::selected()))
                .when(!active, |d| d.hover(|s| s.bg(Theme::hover())))
                .child(
                    div()
                        .w(px(26.))
                        .flex_none()
                        .text_size(px(9.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(badge_color)
                        .child(badge),
                )
                .child(
                    main.flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis(),
                )
                .when_some(tag, |d, (label, color)| {
                    d.child(
                        div()
                            .flex_none()
                            .text_size(px(10.5))
                            .text_color(color)
                            .child(label),
                    )
                })
                .child(
                    div()
                        .max_w(px(260.))
                        .flex_none()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(11.))
                        .text_color(Theme::text_muted())
                        .child(detail),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_choice(ix, window, cx);
                    }),
                )
                .into_any_element(),
        )
    }
}
