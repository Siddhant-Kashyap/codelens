//! The main window: sidebar (changes / files), code viewer, status bar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use gpui::{
    App, Context, FocusHandle, KeyBinding, ScrollStrategy, Task, UniformListScrollHandle, Window,
    actions, px,
};

use crate::doc::{self, Doc, Item, Mode};
use crate::git::{Change, ChangeKind, Repo};
use crate::theme;
use crate::tree::FileTree;

mod ui;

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
