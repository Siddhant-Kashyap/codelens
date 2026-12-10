//! The main window: sidebar (changes / files), code viewer, status bar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, KeyBinding, ListHorizontalSizingBehavior, ParentElement, Render, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, StyledText, Task, UniformListScrollHandle,
    Window, actions, div, prelude::FluentBuilder, px, uniform_list,
};

use crate::doc::{self, Doc, Item, Mode, Row, RowKind};
use crate::git::{Change, ChangeKind, Repo};
use crate::theme::{self, Theme};
use crate::tree::FileTree;

actions!(
    codelens,
    [
        ToggleMode,
        NextChange,
        PrevChange,
        NextFile,
        PrevFile,
        Refresh,
        ShowChanges,
        ShowFiles,
        ScrollUp,
        ScrollDown,
        PageUp,
        PageDown,
        ScrollTop,
        ScrollBottom,
        Quit,
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("d", ToggleMode, None),
        KeyBinding::new("f7", NextChange, None),
        KeyBinding::new("shift-f7", PrevChange, None),
        KeyBinding::new("n", NextChange, None),
        KeyBinding::new("shift-n", PrevChange, None),
        KeyBinding::new("]", NextFile, None),
        KeyBinding::new("[", PrevFile, None),
        KeyBinding::new("alt-down", NextFile, None),
        KeyBinding::new("alt-up", PrevFile, None),
        KeyBinding::new("r", Refresh, None),
        KeyBinding::new("ctrl-1", ShowChanges, None),
        KeyBinding::new("ctrl-2", ShowFiles, None),
        KeyBinding::new("up", ScrollUp, None),
        KeyBinding::new("k", ScrollUp, None),
        KeyBinding::new("down", ScrollDown, None),
        KeyBinding::new("j", ScrollDown, None),
        KeyBinding::new("pageup", PageUp, None),
        KeyBinding::new("shift-space", PageUp, None),
        KeyBinding::new("pagedown", PageDown, None),
        KeyBinding::new("space", PageDown, None),
        KeyBinding::new("home", ScrollTop, None),
        KeyBinding::new("end", ScrollBottom, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Changes,
    Files,
}

#[derive(Clone, Copy)]
enum Jump {
    FirstChange,
    LastChange,
}

struct OpenFile {
    rel: PathBuf,
    kind: Option<ChangeKind>,
    doc: Doc,
    items: Vec<Item>,
    revealed: Vec<bool>,
}

pub struct Workspace {
    root: PathBuf,
    is_repo: bool,
    branch: Option<String>,
    changes: Vec<Change>,
    tree: Option<FileTree>,
    visible_nodes: Vec<usize>,
    expanded: HashSet<PathBuf>,
    tab: Tab,
    open: Option<OpenFile>,
    loading: Option<PathBuf>,
    mode: Mode,
    current_hunk: Option<usize>,
    pending_jump: Option<Jump>,
    scroll: UniformListScrollHandle,
    sidebar_scroll: UniformListScrollHandle,
    focus: FocusHandle,
    first_load: bool,
    load_task: Option<Task<()>>,
    refresh_task: Option<Task<()>>,
    watch_task: Option<Task<()>>,
    _watcher: Option<notify::RecommendedWatcher>,
}

impl Workspace {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let (root, is_repo, branch) = match Repo::discover(&path) {
            Ok(repo) => (repo.root().to_path_buf(), true, repo.branch()),
            Err(_) => (path, false, None),
        };
        let mut this = Workspace {
            root,
            is_repo,
            branch,
            changes: Vec::new(),
            tree: None,
            visible_nodes: Vec::new(),
            expanded: HashSet::new(),
            tab: if is_repo { Tab::Changes } else { Tab::Files },
            open: None,
            loading: None,
            mode: Mode::Diff,
            current_hunk: None,
            pending_jump: None,
            scroll: UniformListScrollHandle::new(),
            sidebar_scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            first_load: true,
            load_task: None,
            refresh_task: None,
            watch_task: None,
            _watcher: None,
        };
        this.refresh(cx);
        this.start_watcher(cx);
        this
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn title(&self) -> String {
        let name = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.root.display().to_string());
        format!("{name} — codelens")
    }

    // ---- Loading ---------------------------------------------------------

    /// Re-reads git status and the file tree, then reloads the open file.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let is_repo = self.is_repo;
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let (changes, branch, tree) = cx
                .background_executor()
                .spawn(async move {
                    let (changes, branch) = match is_repo.then(|| Repo::discover(&root)) {
                        Some(Ok(repo)) => (repo.changes().unwrap_or_default(), repo.branch()),
                        _ => (Vec::new(), None),
                    };
                    (changes, branch, FileTree::scan(&root))
                })
                .await;
            this.update(cx, |this, cx| {
                this.changes = changes;
                this.branch = branch;
                this.tree = Some(tree);
                this.update_visible_nodes();
                if std::mem::take(&mut this.first_load) {
                    if let Some(first) = this.changes.first() {
                        let path = first.path.clone();
                        this.open_file(path, cx);
                    }
                } else if let Some(rel) = this.open.as_ref().map(|o| o.rel.clone()) {
                    this.load(rel, true, cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn open_file(&mut self, rel: PathBuf, cx: &mut Context<Self>) {
        self.current_hunk = None;
        if self.pending_jump.is_none() && self.mode == Mode::Full {
            self.pending_jump = Some(Jump::FirstChange);
        }
        self.load(rel, false, cx);
    }

    fn load(&mut self, rel: PathBuf, keep_position: bool, cx: &mut Context<Self>) {
        let kind = self.change_kind(&rel);
        let root = self.root.clone();
        self.loading = Some(rel.clone());
        cx.notify();
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let rel_bg = rel.clone();
            let doc = cx
                .background_executor()
                .spawn(async move { read_doc(&root, &rel_bg, kind) })
                .await;
            this.update(cx, |this, cx| this.set_doc(rel, kind, doc, keep_position, cx))
                .ok();
        }));
    }

    fn set_doc(
        &mut self,
        rel: PathBuf,
        kind: Option<ChangeKind>,
        doc: Doc,
        keep_position: bool,
        cx: &mut Context<Self>,
    ) {
        if self.loading.as_ref() == Some(&rel) {
            self.loading = None;
        }
        // Remember what the reader was looking at, by line number.
        let same_file = self.open.as_ref().is_some_and(|o| o.rel == rel);
        let (anchor_line, revealed_lines) = match &self.open {
            Some(open) if same_file && keep_position => {
                let anchor = self
                    .top_row()
                    .and_then(|r| open.doc.rows.get(r))
                    .and_then(|r| r.new_no.or(r.old_no));
                let revealed: HashSet<u32> = open
                    .doc
                    .rows
                    .iter()
                    .zip(&open.revealed)
                    .filter(|(_, rev)| **rev)
                    .filter_map(|(row, _)| row.new_no)
                    .collect();
                (anchor, revealed)
            }
            _ => (None, HashSet::new()),
        };

        let revealed: Vec<bool> = doc
            .rows
            .iter()
            .map(|r| r.new_no.is_some_and(|n| revealed_lines.contains(&n)))
            .collect();
        let items = doc.layout(self.mode, &revealed);
        self.open = Some(OpenFile { rel, kind, doc, items, revealed });

        if let Some(line) = anchor_line {
            let open = self.open.as_ref().unwrap();
            let row = open
                .doc
                .rows
                .iter()
                .position(|r| r.new_no.or(r.old_no).is_some_and(|n| n >= line))
                .unwrap_or(0);
            self.scroll
                .scroll_to_item_strict(doc::item_for_row(&open.items, row), ScrollStrategy::Top);
        } else {
            self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
            match self.pending_jump.take() {
                Some(Jump::FirstChange) => self.go_to_hunk(Some(0)),
                Some(Jump::LastChange) => {
                    let n = self.open.as_ref().map_or(0, |o| o.doc.hunk_starts.len());
                    self.go_to_hunk(n.checked_sub(1));
                }
                None => {}
            }
        }
        cx.notify();
    }

    fn change_kind(&self, rel: &Path) -> Option<ChangeKind> {
        self.changes.iter().find(|c| c.path == rel).map(|c| c.kind)
    }

    fn update_visible_nodes(&mut self) {
        self.visible_nodes = self
            .tree
            .as_ref()
            .map(|t| t.visible(&self.expanded))
            .unwrap_or_default();
    }

    fn start_watcher(&mut self, cx: &mut Context<Self>) {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let root = self.root.clone();
        self.watch_task = Some(cx.spawn(async move |this, cx| {
            // Registering watches walks the whole tree: keep it off the UI thread.
            let watcher = cx
                .background_executor()
                .spawn(async move {
                    use notify::Watcher as _;
                    let mut watcher =
                        notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                            let Ok(event) = res else { return };
                            if event.kind.is_access() {
                                return;
                            }
                            if event.paths.iter().all(|p| is_noise(p)) {
                                return;
                            }
                            let _ = tx.unbounded_send(());
                        })
                        .ok()?;
                    watcher.watch(&root, notify::RecursiveMode::Recursive).ok()?;
                    Some(watcher)
                })
                .await;
            if this.update(cx, |this, _| this._watcher = watcher).is_err() {
                return;
            }
            while rx.next().await.is_some() {
                // Debounce: agents write many files in quick succession.
                cx.background_executor().timer(Duration::from_millis(150)).await;
                while rx.try_recv().is_ok() {}
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    // ---- Navigation ------------------------------------------------------

    fn top_item(&self) -> usize {
        self.scroll.0.borrow().base_handle.logical_scroll_top().0
    }

    /// First real row at or below the top of the viewport.
    fn top_row(&self) -> Option<usize> {
        let open = self.open.as_ref()?;
        let top = self.top_item();
        open.items[top.min(open.items.len().saturating_sub(1))..]
            .iter()
            .find_map(|item| match item {
                Item::Row(r) => Some(*r),
                Item::Fold(_) => None,
            })
            .or_else(|| doc::row_for_item(&open.items, top))
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        let anchor = self.top_row();
        self.mode = mode;
        if let Some(open) = &mut self.open {
            open.items = open.doc.layout(mode, &open.revealed);
            if let Some(row) = anchor {
                let ix = doc::item_for_row(&open.items, row);
                self.scroll.scroll_to_item_strict(ix, ScrollStrategy::Top);
            }
        }
        cx.notify();
    }

    fn toggle_mode(&mut self, _: &ToggleMode, _: &mut Window, cx: &mut Context<Self>) {
        let next = match self.mode {
            Mode::Diff => Mode::Full,
            Mode::Full => Mode::Diff,
        };
        self.set_mode(next, cx);
    }

    fn go_to_hunk(&mut self, hunk: Option<usize>) {
        let Some(open) = &self.open else { return };
        let Some(h) = hunk.filter(|&h| h < open.doc.hunk_starts.len()) else {
            return;
        };
        self.current_hunk = Some(h);
        let row = open.doc.hunk_starts[h];
        let ix = doc::item_for_row(&open.items, row);
        self.scroll.scroll_to_item_strict(ix, ScrollStrategy::Center);
    }

    fn step_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.open.as_ref().map_or(0, |o| o.doc.hunk_starts.len());
        let target = match (self.current_hunk, forward) {
            (None, true) => Some(0),
            (None, false) => count.checked_sub(1),
            (Some(h), true) => Some(h + 1).filter(|&h| h < count),
            (Some(h), false) => h.checked_sub(1),
        };
        match target {
            Some(h) if count > 0 => self.go_to_hunk(Some(h)),
            // Past the last change: continue in the next changed file.
            _ => {
                self.pending_jump = Some(if forward { Jump::FirstChange } else { Jump::LastChange });
                if !self.step_file(forward, cx) {
                    self.pending_jump = None;
                }
            }
        }
        cx.notify();
    }

    fn next_change(&mut self, _: &NextChange, _: &mut Window, cx: &mut Context<Self>) {
        self.step_change(true, cx);
    }

    fn prev_change(&mut self, _: &PrevChange, _: &mut Window, cx: &mut Context<Self>) {
        self.step_change(false, cx);
    }

    /// Opens the next/previous changed file. Returns false at the ends.
    fn step_file(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        if self.changes.is_empty() {
            return false;
        }
        let current = self
            .open
            .as_ref()
            .and_then(|o| self.changes.iter().position(|c| c.path == o.rel));
        let next = match (current, forward) {
            (None, _) => Some(0),
            (Some(i), true) => Some(i + 1).filter(|&i| i < self.changes.len()),
            (Some(i), false) => i.checked_sub(1),
        };
        let Some(i) = next else { return false };
        let path = self.changes[i].path.clone();
        self.sidebar_scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        self.open_file(path, cx);
        true
    }

    fn next_file(&mut self, _: &NextFile, _: &mut Window, cx: &mut Context<Self>) {
        self.step_file(true, cx);
    }

    fn prev_file(&mut self, _: &PrevFile, _: &mut Window, cx: &mut Context<Self>) {
        self.step_file(false, cx);
    }

    fn on_refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        self.refresh(cx);
    }

    fn show_changes(&mut self, _: &ShowChanges, _: &mut Window, cx: &mut Context<Self>) {
        self.tab = Tab::Changes;
        cx.notify();
    }

    fn show_files(&mut self, _: &ShowFiles, _: &mut Window, cx: &mut Context<Self>) {
        self.tab = Tab::Files;
        cx.notify();
    }

    fn scroll_by(&mut self, lines: f32, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let state = self.scroll.0.borrow();
        let handle = &state.base_handle;
        let viewport = f32::from(handle.bounds().size.height);
        let content = open.items.len() as f32 * f32::from(theme::LINE_HEIGHT);
        let min_y = -(content - viewport).max(0.);
        let mut offset = handle.offset();
        let y = f32::from(offset.y) - lines * f32::from(theme::LINE_HEIGHT);
        offset.y = px(y.clamp(min_y, 0.));
        handle.set_offset(offset);
        drop(state);
        cx.notify();
    }

    fn page_lines(&self) -> f32 {
        let height = f32::from(self.scroll.0.borrow().base_handle.bounds().size.height);
        (height / f32::from(theme::LINE_HEIGHT) - 2.).max(1.)
    }

    fn scroll_up(&mut self, _: &ScrollUp, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(-3., cx);
    }

    fn scroll_down(&mut self, _: &ScrollDown, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(3., cx);
    }

    fn page_up(&mut self, _: &PageUp, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.page_lines();
        self.scroll_by(-n, cx);
    }

    fn page_down(&mut self, _: &PageDown, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.page_lines();
        self.scroll_by(n, cx);
    }

    fn scroll_top(&mut self, _: &ScrollTop, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn scroll_bottom(&mut self, _: &ScrollBottom, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.open.as_ref().map_or(0, |o| o.items.len());
        self.scroll
            .scroll_to_item_strict(n.saturating_sub(1), ScrollStrategy::Bottom);
        cx.notify();
    }

    fn quit(&mut self, _: &Quit, _: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }

    fn reveal(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            for r in &mut open.revealed[range] {
                *r = true;
            }
            open.items = open.doc.layout(self.mode, &open.revealed);
        }
        cx.notify();
    }

    fn toggle_dir(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.expanded.remove(&path) {
            self.expanded.insert(path);
        }
        self.update_visible_nodes();
        cx.notify();
    }

    // ---- Rendering -------------------------------------------------------

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tab_button = |id: &'static str, label: String, tab: Tab, active: bool| {
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_color(if active { Theme::text() } else { Theme::text_muted() })
                .when(active, |d| d.bg(Theme::selected()))
                .hover(|s| s.bg(Theme::hover()))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.tab = tab;
                    cx.notify();
                }))
        };
        let changes_label = format!("Changes  {}", self.changes.len());
        let tabs = div()
            .flex()
            .flex_row()
            .gap_1()
            .px_2()
            .h(px(40.))
            .items_center()
            .border_b_1()
            .border_color(Theme::border())
            .child(tab_button(
                "tab-changes",
                changes_label,
                Tab::Changes,
                self.tab == Tab::Changes,
            ))
            .child(tab_button("tab-files", "Files".into(), Tab::Files, self.tab == Tab::Files));

        let body: AnyElement = match self.tab {
            Tab::Changes if self.changes.is_empty() => div()
                .p_4()
                .text_color(Theme::text_muted())
                .child(if self.is_repo {
                    "No uncommitted changes.\nThe working tree is clean."
                } else {
                    "Not a git repository."
                })
                .into_any_element(),
            Tab::Changes => uniform_list(
                "changes",
                self.changes.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|ix| this.render_change(ix, cx).into_any_element())
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.sidebar_scroll)
            .flex_1()
            .into_any_element(),
            Tab::Files => uniform_list(
                "files",
                self.visible_nodes.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|ix| this.render_node(ix, cx).into_any_element())
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .into_any_element(),
        };

        div()
            .w(px(290.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(Theme::sidebar_bg())
            .border_r_1()
            .border_color(Theme::border())
            .child(tabs)
            .child(div().flex_1().min_h_0().flex().flex_col().py_1().child(body))
            .into_any_element()
    }

    fn is_open(&self, rel: &Path) -> bool {
        self.open.as_ref().is_some_and(|o| o.rel == rel) || self.loading.as_deref() == Some(rel)
    }

    fn render_change(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let change = &self.changes[ix];
        let path = change.path.clone();
        let name = file_name(&path);
        let dir = path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let selected = self.is_open(&path);
        div()
            .id(("change", ix))
            .h(px(26.))
            .mx_1()
            .px_2()
            .rounded_md()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .when(selected, |d| d.bg(Theme::selected()))
            .when(!selected, |d| d.hover(|s| s.bg(Theme::hover())))
            .child(
                div()
                    .w(px(12.))
                    .flex_none()
                    .font_weight(FontWeight::BOLD)
                    .text_color(kind_color(change.kind))
                    .child(change.kind.letter()),
            )
            .child(div().flex_none().text_color(Theme::text()).child(name))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(Theme::text_faint())
                    .child(dir),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_file(path.clone(), cx);
                window.focus(&this.focus, cx);
            }))
    }

    fn render_node(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = self.tree.as_ref().unwrap();
        let node = &tree.nodes[self.visible_nodes[ix]];
        let path = node.path.clone();
        let is_dir = node.is_dir;
        let expanded = is_dir && self.expanded.contains(&path);
        let kind = self.change_kind(&path);
        let selected = !is_dir && self.is_open(&path);
        let color = match kind {
            Some(k) => kind_color(k),
            None if is_dir => Theme::text_muted(),
            None => Theme::text(),
        };
        div()
            .id(("node", ix))
            .h(px(24.))
            .mx_1()
            .pr_2()
            .pl(px(8. + node.depth as f32 * 14.))
            .rounded_md()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .cursor_pointer()
            .when(selected, |d| d.bg(Theme::selected()))
            .when(!selected, |d| d.hover(|s| s.bg(Theme::hover())))
            .child(
                div()
                    .w(px(14.))
                    .flex_none()
                    .text_color(Theme::text_faint())
                    .child(if !is_dir {
                        ""
                    } else if expanded {
                        "▾"
                    } else {
                        "▸"
                    }),
            )
            .child(
                div()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(color)
                    .child(node.name.clone()),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if is_dir {
                    this.toggle_dir(path.clone(), cx);
                } else {
                    this.open_file(path.clone(), cx);
                    window.focus(&this.focus, cx);
                }
            }))
    }

    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = &self.open else {
            return div()
                .h(px(40.))
                .border_b_1()
                .border_color(Theme::border())
                .into_any_element();
        };
        let dir = open
            .rel
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| format!("{}/", p.display()))
            .unwrap_or_default();
        let hunks = open.doc.hunk_starts.len();
        let segment = |id: &'static str, label: &'static str, mode: Mode, active: bool| {
            div()
                .id(id)
                .px_3()
                .h_full()
                .flex()
                .items_center()
                .cursor_pointer()
                .rounded_md()
                .text_color(if active { Theme::text() } else { Theme::text_muted() })
                .when(active, |d| d.bg(Theme::selected()))
                .when(!active, |d| d.hover(|s| s.bg(Theme::hover())))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_mode(mode, cx)))
        };
        let nav_button = |id: &'static str, label: &'static str, forward: bool| {
            div()
                .id(id)
                .w(px(26.))
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .text_color(Theme::text_muted())
                .hover(|s| s.bg(Theme::hover()).text_color(Theme::text()))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.step_change(forward, cx)
                }))
        };

        div()
            .h(px(40.))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .px_4()
            .bg(Theme::header_bg())
            .border_b_1()
            .border_color(Theme::border())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(div().text_color(Theme::text_muted()).child(dir))
                    .child(
                        div()
                            .text_color(Theme::text())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(file_name(&open.rel)),
                    ),
            )
            .when_some(
                match open.kind {
                    Some(ChangeKind::Added) => Some(("New file", Theme::added())),
                    Some(ChangeKind::Deleted) => Some(("Deleted", Theme::removed())),
                    _ => None,
                },
                |d, (label, color)| {
                    d.child(
                        div()
                            .px_2()
                            .rounded_md()
                            .border_1()
                            .border_color(color)
                            .text_color(color)
                            .text_size(px(11.))
                            .child(label),
                    )
                },
            )
            .when(open.doc.is_changed(), |d| {
                d.child(
                    div()
                        .flex()
                        .gap_2()
                        .font_family(theme::CODE_FONT)
                        .text_size(px(12.))
                        .child(
                            div()
                                .text_color(Theme::added())
                                .child(format!("+{}", open.doc.additions)),
                        )
                        .child(
                            div()
                                .text_color(Theme::removed())
                                .child(format!("−{}", open.doc.deletions)),
                        ),
                )
            })
            .child(div().flex_1())
            .when(hunks > 0, |d| {
                let label = match self.current_hunk {
                    Some(h) => format!("{} of {hunks}", h + 1),
                    None => format!("{hunks} change{}", if hunks == 1 { "" } else { "s" }),
                };
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(nav_button("prev-change", "↑", false))
                        .child(nav_button("next-change", "↓", true))
                        .child(
                            div()
                                .min_w(px(64.))
                                .text_color(Theme::text_muted())
                                .child(label),
                        ),
                )
            })
            .when(open.doc.has_diff, |d| {
                d.child(
                    div()
                        .h(px(28.))
                        .p(px(2.))
                        .flex()
                        .flex_row()
                        .rounded_lg()
                        .border_1()
                        .border_color(Theme::border())
                        .child(segment("mode-diff", "Diff", Mode::Diff, self.mode == Mode::Diff))
                        .child(segment("mode-full", "Full", Mode::Full, self.mode == Mode::Full)),
                )
            })
            .into_any_element()
    }

    fn render_viewer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = &self.open else {
            let message = if self.loading.is_some() {
                ""
            } else if self.changes.is_empty() {
                "Select a file to read."
            } else {
                "Select a changed file."
            };
            return centered(message).into_any_element();
        };
        if let Some(notice) = &open.doc.notice {
            return centered(notice.clone()).into_any_element();
        }
        if open.doc.rows.is_empty() {
            return centered("Empty file").into_any_element();
        }
        if open.items.is_empty() {
            return centered("This file was deleted. Press D to see what was removed.")
                .into_any_element();
        }
        uniform_list(
            "code",
            open.items.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|ix| this.render_item(ix, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .size_full()
        .font_family(theme::CODE_FONT)
        .text_size(theme::CODE_SIZE)
        .line_height(theme::LINE_HEIGHT)
        .into_any_element()
    }

    fn render_item(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let open = self.open.as_ref().unwrap();
        let diff_view = self.mode == Mode::Diff && open.doc.has_diff;
        match &open.items[ix] {
            Item::Row(r) => render_row(&open.doc.rows[*r], ix, diff_view, open.doc.has_diff)
                .into_any_element(),
            Item::Fold(range) => {
                let range = range.clone();
                let count = range.len();
                div()
                    .id(("fold", ix))
                    .h(theme::LINE_HEIGHT)
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .bg(Theme::fold_bg())
                    .hover(|s| s.bg(Theme::fold_hover()))
                    .cursor_pointer()
                    .text_color(Theme::accent())
                    .child(
                        div()
                            .w(px(if diff_view { 104. } else { 52. }))
                            .flex()
                            .justify_center()
                            .child("⋯"),
                    )
                    .child(
                        div()
                            .pl(px(21.))
                            .font_family(theme::UI_FONT)
                            .text_size(px(12.))
                            .child(format!(
                                "{count} unchanged line{} · click to expand",
                                if count == 1 { "" } else { "s" }
                            )),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.reveal(range.clone(), cx)
                    }))
                    .into_any_element()
            }
        }
    }

    fn render_status(&self) -> impl IntoElement {
        let mut left = Vec::new();
        if let Some(branch) = &self.branch {
            left.push(format!("⎇ {branch}"));
        }
        if self.is_repo {
            left.push(format!("{} changed", self.changes.len()));
        }
        let mut right = Vec::new();
        if let Some(open) = &self.open {
            if let Some(lang) = open.doc.lang {
                right.push(lang.name().to_string());
            }
            let lines = open.doc.rows.iter().filter(|r| r.new_no.is_some()).count();
            right.push(format!("{lines} lines"));
        }
        right.push("D diff/full · N next change · ] next file".into());
        div()
            .h(px(26.))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_3()
            .bg(Theme::sidebar_bg())
            .border_t_1()
            .border_color(Theme::border())
            .text_size(px(12.))
            .text_color(Theme::text_muted())
            .child(left.join("   "))
            .child(right.join("   ·   "))
    }
}

fn render_row(row: &Row, ix: usize, diff_view: bool, has_diff: bool) -> impl IntoElement {
    let (bg, gutter_bg, bar, sign) = match row.kind {
        RowKind::Context => (None, None, None, " "),
        RowKind::Added if diff_view => (
            Some(Theme::added_bg()),
            Some(Theme::added_gutter_bg()),
            Some(Theme::added()),
            "+",
        ),
        RowKind::Added => (
            None,
            None,
            Some(if row.modified { Theme::modified() } else { Theme::added() }),
            " ",
        ),
        RowKind::Removed => (
            Some(Theme::removed_bg()),
            Some(Theme::removed_gutter_bg()),
            Some(Theme::removed()),
            "−",
        ),
    };
    let line_no = |n: Option<u32>| {
        div()
            .w(px(52.))
            .pr_3()
            .flex()
            .justify_end()
            .child(n.map(|n| n.to_string()).unwrap_or_default())
    };
    let highlights: Vec<_> = row
        .spans
        .iter()
        .filter(|(range, _)| range.end <= row.text.len())
        .map(|(range, class)| (range.clone(), theme::syntax_style(*class)))
        .collect();
    let text = StyledText::new(SharedString::from(row.text.clone())).with_highlights(highlights);
    let deletion_marker = has_diff && !diff_view && row.deleted_above;

    div()
        .id(("row", ix))
        .h(theme::LINE_HEIGHT)
        .w_full()
        .flex()
        .flex_row()
        .when_some(bg, |d, bg| d.bg(bg))
        .child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .text_color(Theme::text_faint())
                .when_some(gutter_bg, |d, bg| d.bg(bg))
                .when(diff_view, |d| d.child(line_no(row.old_no)))
                .child(line_no(row.new_no)),
        )
        .child(
            div()
                .flex_none()
                .w(px(3.))
                .h_full()
                .relative()
                .when_some(bar, |d, c| d.bg(c))
                .when(deletion_marker, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .left_0()
                            .w(px(8.))
                            .h(px(6.))
                            .rounded_sm()
                            .bg(Theme::removed()),
                    )
                }),
        )
        .child(
            div()
                .flex_none()
                .w(px(18.))
                .flex()
                .justify_center()
                .text_color(match row.kind {
                    RowKind::Added => Theme::added(),
                    RowKind::Removed => Theme::removed(),
                    RowKind::Context => Theme::text_faint(),
                })
                .child(if diff_view { sign } else { "" }),
        )
        .child(
            div()
                .flex_none()
                .pr_8()
                .whitespace_nowrap()
                .text_color(Theme::text())
                .child(text),
        )
}

fn read_doc(root: &Path, rel: &Path, kind: Option<ChangeKind>) -> Doc {
    let new = match std::fs::read(root.join(rel)) {
        Ok(bytes) => bytes,
        Err(_) if kind == Some(ChangeKind::Deleted) => Vec::new(),
        Err(err) => return Doc::notice(format!("Cannot read {}: {err}", rel.display())),
    };
    let old = match kind {
        None => None,
        Some(ChangeKind::Added) => Some(String::new()),
        Some(_) => Some(
            Repo::discover(root)
                .ok()
                .and_then(|repo| repo.head_content(rel))
                .unwrap_or_default(),
        ),
    };
    Doc::load(rel, old.as_deref(), &new)
}

/// Paths whose changes never affect what we show.
fn is_noise(path: &Path) -> bool {
    let mut in_git = false;
    for c in path.components() {
        let s = c.as_os_str();
        if in_git {
            // Inside .git only the index, HEAD and refs matter.
            return !(s == "index" || s == "HEAD" || s == "refs");
        }
        if s == ".git" {
            in_git = true;
        } else if s == "target" || s == "node_modules" || s == ".next" || s == "__pycache__" {
            return true;
        }
    }
    false
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn kind_color(kind: ChangeKind) -> gpui::Hsla {
    match kind {
        ChangeKind::Added => Theme::added(),
        ChangeKind::Modified | ChangeKind::Renamed => Theme::modified(),
        ChangeKind::Deleted => Theme::removed(),
    }
}

fn centered(text: impl Into<SharedString>) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(Theme::text_muted())
        .child(text.into())
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self.render_sidebar(cx);
        let header = self.render_header(cx);
        let viewer = self.render_viewer(cx);
        div()
            .key_context("Workspace")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::toggle_mode))
            .on_action(cx.listener(Self::next_change))
            .on_action(cx.listener(Self::prev_change))
            .on_action(cx.listener(Self::next_file))
            .on_action(cx.listener(Self::prev_file))
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::show_changes))
            .on_action(cx.listener(Self::show_files))
            .on_action(cx.listener(Self::scroll_up))
            .on_action(cx.listener(Self::scroll_down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::scroll_top))
            .on_action(cx.listener(Self::scroll_bottom))
            .on_action(cx.listener(Self::quit))
            .size_full()
            .flex()
            .flex_col()
            .bg(Theme::editor_bg())
            .text_color(Theme::text())
            .font_family(theme::UI_FONT)
            .text_size(theme::UI_SIZE)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(sidebar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(header)
                            .child(div().flex_1().min_h_0().child(viewer)),
                    ),
            )
            .child(self.render_status())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_filter() {
        assert!(is_noise(Path::new("/r/target/debug/x")));
        assert!(is_noise(Path::new("/r/web/node_modules/a/b.js")));
        assert!(is_noise(Path::new("/r/.git/objects/ab/cd")));
        assert!(!is_noise(Path::new("/r/.git/index")));
        assert!(!is_noise(Path::new("/r/.git/refs/heads/main")));
        assert!(!is_noise(Path::new("/r/src/main.rs")));
    }
}
