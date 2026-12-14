//! The main window's state and behavior: what is open, what changed, where
//! the reader is, and what the agent is doing. Rendering lives in `ui.rs`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use gpui::{
    App, ClipboardItem, Context, FocusHandle, KeyBinding, KeyDownEvent, PathPromptOptions,
    ScrollStrategy, Task, UniformListScrollHandle, Window, actions, px,
};

use crate::agent::{self, EditNote, Turn};
use crate::doc::{self, Card, CardKind, Doc, Item, Mode, RowKind};
use crate::git::{Baseline, Change, ChangeKind, Repo, is_generated};
use crate::summarize::{self, Summary};
use crate::theme;
use crate::tree::FileTree;

mod finder;
mod markdown_view;
mod pr_picker;
mod settings_panel;
mod theme_picker;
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
        ScrollLeft,
        ScrollRight,
        PageUp,
        PageDown,
        ScrollTop,
        ScrollBottom,
        Quit,
        Copy,
        SelectAll,
        OpenSearch,
        Explain,
        ToggleCards,
        ToggleSince,
        OpenFolder,
        OpenSettings,
        TogglePreview,
        CloseTab,
        ToggleSplit,
        OpenPullRequests,
        SearchEverywhere,
        SelectTheme,
        InstallTheme,
    ]
);

/// The platform's command modifier: Cmd on macOS, Ctrl elsewhere.
/// (`KeyBinding::new` needs `&'static str`, hence a macro.)
macro_rules! cmd {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// How the command modifier is written in hints, e.g. "Ctrl+O" / "⌘O".
pub fn cmd_label(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

pub fn bind_keys(cx: &mut App) {
    // Single-key shortcuts must not fire while typing in the search box.
    const VIEW: Option<&str> = Some("Workspace && !searching && !picking");
    cx.bind_keys([
        KeyBinding::new("d", ToggleMode, VIEW),
        KeyBinding::new("p", TogglePreview, VIEW),
        KeyBinding::new("s", ToggleSplit, VIEW),
        KeyBinding::new("shift-p", OpenPullRequests, VIEW),
        KeyBinding::new("f7", NextChange, None),
        KeyBinding::new("shift-f7", PrevChange, None),
        KeyBinding::new("n", NextChange, VIEW),
        KeyBinding::new("shift-n", PrevChange, VIEW),
        KeyBinding::new("]", NextFile, VIEW),
        KeyBinding::new("[", PrevFile, VIEW),
        KeyBinding::new("alt-down", NextFile, None),
        KeyBinding::new("alt-up", PrevFile, None),
        KeyBinding::new("r", Refresh, VIEW),
        KeyBinding::new(cmd!("1"), ShowChanges, None),
        KeyBinding::new(cmd!("2"), ShowFiles, None),
        KeyBinding::new("up", ScrollUp, VIEW),
        KeyBinding::new("k", ScrollUp, VIEW),
        KeyBinding::new("down", ScrollDown, VIEW),
        KeyBinding::new("j", ScrollDown, VIEW),
        KeyBinding::new("left", ScrollLeft, VIEW),
        KeyBinding::new("h", ScrollLeft, VIEW),
        KeyBinding::new("right", ScrollRight, VIEW),
        KeyBinding::new("l", ScrollRight, VIEW),
        KeyBinding::new("pageup", PageUp, VIEW),
        KeyBinding::new("shift-space", PageUp, VIEW),
        KeyBinding::new("pagedown", PageDown, VIEW),
        KeyBinding::new("space", PageDown, VIEW),
        KeyBinding::new("home", ScrollTop, VIEW),
        KeyBinding::new("end", ScrollBottom, VIEW),
        KeyBinding::new(cmd!("q"), Quit, None),
        KeyBinding::new(cmd!("c"), Copy, VIEW),
        KeyBinding::new(cmd!("a"), SelectAll, VIEW),
        KeyBinding::new(cmd!("f"), OpenSearch, None),
        KeyBinding::new("/", OpenSearch, VIEW),
        KeyBinding::new(cmd!("p"), SearchEverywhere, None),
        KeyBinding::new(cmd!("shift-f"), SearchEverywhere, None),
        KeyBinding::new("e", Explain, VIEW),
        KeyBinding::new("a", ToggleCards, VIEW),
        KeyBinding::new("t", ToggleSince, VIEW),
        KeyBinding::new(cmd!("o"), OpenFolder, None),
        KeyBinding::new(cmd!("w"), CloseTab, None),
        KeyBinding::new(cmd!(","), OpenSettings, None),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-k cmd-t"
            } else {
                "ctrl-k ctrl-t"
            },
            SelectTheme,
            None,
        ),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Changes,
    Files,
}

/// What the Changes list compares against.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Since {
    /// The last commit.
    Commit,
    /// The start of the agent's current turn.
    Turn,
    /// A GitHub pull request: its head against where it branched off.
    Pr,
}

enum Jump {
    FirstChange,
    LastChange,
    /// Back to where a tab was left (a row index).
    Row(usize),
    /// To a search result, selecting the match.
    Found(crate::find::Target),
}

/// A position in the document: row index and byte column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Pos {
    row: usize,
    col: usize,
}

#[derive(Clone, Copy, Debug)]
struct Selection {
    anchor: Pos,
    head: Pos,
}

impl Selection {
    fn ordered(&self) -> (Pos, Pos) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    /// Selected byte range within `row`, if any. `len` is the row's length.
    fn cols_in(&self, row: usize, len: usize) -> Option<Range<usize>> {
        let (a, b) = self.ordered();
        if row < a.row || row > b.row || a == b {
            return None;
        }
        let start = if row == a.row { a.col.min(len) } else { 0 };
        let end = if row == b.row { b.col.min(len) } else { len };
        Some(start..end)
    }
}

enum PrStatus {
    Fetching(u32),
    Failed(String),
}

struct Search {
    query: String,
    /// (row, byte range) of every match, in document order.
    matches: Vec<(usize, Range<usize>)>,
    current: Option<usize>,
}

enum Explaining {
    Idle,
    Running,
    Failed(String),
}

struct OpenFile {
    rel: PathBuf,
    kind: Option<ChangeKind>,
    doc: Doc,
    items: Vec<Item>,
    /// The item with the longest line, and its length in characters: they
    /// set how far the list scrolls sideways.
    widest: usize,
    widest_len: usize,
    revealed: Vec<bool>,
    /// Generated file (e.g. a lockfile) shown as a summary until expanded.
    collapsed: bool,
    /// Prompt for an AI summary of this exact content.
    prompt: String,
    summary: Option<Summary>,
    /// Parsed Markdown for the preview, if this is a Markdown file.
    markdown: Option<std::rc::Rc<markdown_view::Preview>>,
    /// Who changed each line; loaded on the first click on a line.
    blame: Option<std::sync::Arc<crate::git::FileBlame>>,
    /// Where the explained blocks are used in the project, by name.
    usages: Option<HashMap<String, Vec<crate::usages::Usage>>>,
}

/// Result of loading a file on a background thread.
struct Loaded {
    doc: Doc,
    prompt: String,
    summary: Option<Summary>,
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
    since: Since,
    turn: Option<Turn>,
    edits: Vec<EditNote>,
    open: Option<OpenFile>,
    loading: Option<PathBuf>,
    mode: Mode,
    show_cards: bool,
    current_hunk: Option<usize>,
    pending_jump: Option<Jump>,
    selection: Option<Selection>,
    dragging: bool,
    search: Option<Search>,
    explaining: Explaining,
    scroll: UniformListScrollHandle,
    sidebar_scroll: UniformListScrollHandle,
    focus: FocusHandle,
    search_focus: FocusHandle,
    first_load: bool,
    load_task: Option<Task<()>>,
    refresh_task: Option<Task<()>>,
    watch_task: Option<Task<()>>,
    /// Ends automatic turns once files go quiet.
    turn_tick: Option<Task<()>>,
    explain_task: Option<Task<()>>,
    _watcher: Option<notify::RecommendedWatcher>,
    picker: Option<theme_picker::ThemePicker>,
    pr_picker: Option<pr_picker::PrPicker>,
    finder: Option<finder::Finder>,
    /// What was last searched for across the project.
    last_find: String,
    /// The pull request being reviewed (with `Since::Pr`).
    pr: Option<crate::pr::Fetched>,
    /// A pull request being fetched, or why fetching it failed.
    pr_status: Option<PrStatus>,
    pr_task: Option<Task<()>>,
    settings_open: bool,
    /// Open files, in tab order; `open` is the active one.
    tabs: Vec<PathBuf>,
    /// Where each tab was scrolled to (top row), restored when switching back.
    tab_rows: HashMap<PathBuf, usize>,
    /// The clicked line (row index), whose blame is shown after it.
    blame_row: Option<usize>,
    /// How far both halves of the split view are scrolled sideways.
    split_x: f32,
    /// Width of one character of the code font, measured each frame.
    char_w: f32,
    blame_task: Option<Task<()>>,
    usages_task: Option<Task<()>>,
    /// Show Markdown files rendered.
    preview: bool,
    md_scroll: gpui::ScrollHandle,
    /// Settings this view was last built with, to spot changes that need a
    /// rescan (tab size, files.exclude) rather than just a repaint.
    settings_seen: std::sync::Arc<crate::settings::Settings>,
    _settings_sub: gpui::Subscription,
}

impl Workspace {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let (root, is_repo, branch) = match Repo::discover(&path) {
            Ok(repo) => (repo.root().to_path_buf(), true, repo.branch()),
            Err(_) => (path, false, None),
        };
        crate::recent::add(&root);
        let mut this = Workspace {
            root,
            is_repo,
            branch,
            changes: Vec::new(),
            tree: None,
            visible_nodes: Vec::new(),
            expanded: HashSet::new(),
            tab: if is_repo { Tab::Changes } else { Tab::Files },
            since: Since::Commit,
            turn: None,
            edits: Vec::new(),
            open: None,
            loading: None,
            mode: if crate::settings::get().default_full {
                Mode::Full
            } else {
                Mode::Diff
            },
            show_cards: true,
            current_hunk: None,
            pending_jump: None,
            selection: None,
            dragging: false,
            search: None,
            explaining: Explaining::Idle,
            scroll: UniformListScrollHandle::new(),
            sidebar_scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            search_focus: cx.focus_handle(),
            first_load: true,
            load_task: None,
            refresh_task: None,
            watch_task: None,
            turn_tick: None,
            explain_task: None,
            _watcher: None,
            picker: None,
            pr_picker: None,
            finder: None,
            last_find: String::new(),
            pr: None,
            pr_status: None,
            pr_task: None,
            settings_open: false,
            tabs: Vec::new(),
            tab_rows: HashMap::new(),
            blame_row: None,
            split_x: 0.,
            char_w: 8.,
            blame_task: None,
            usages_task: None,
            preview: true,
            md_scroll: gpui::ScrollHandle::new(),
            settings_seen: crate::settings::get(),
            _settings_sub: cx.observe_global::<crate::theme::SettingsVersion>(|this, cx| {
                let now = crate::settings::get();
                let rescan = now.tab_size != this.settings_seen.tab_size
                    || now.files_exclude != this.settings_seen.files_exclude;
                let split_changed = now.split != this.settings_seen.split;
                this.settings_seen = now;
                if split_changed {
                    let anchor = this.top_row();
                    this.relayout();
                    if let (Some(open), Some(row)) = (&this.open, anchor) {
                        let ix = doc::item_for_row(&open.items, row);
                        this.scroll.scroll_to_item_strict(ix, ScrollStrategy::Top);
                    }
                }
                if rescan {
                    this.refresh(cx);
                }
                cx.notify();
            }),
        };
        this.refresh(cx);
        this.start_watcher(cx);
        this.start_turn_tick(cx);
        this
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn title(&self) -> String {
        format!("{} — codelens", self.root_name())
    }

    fn root_name(&self) -> String {
        self.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.root.display().to_string())
    }

    fn baseline(&self) -> Baseline {
        match (&self.since, &self.turn, &self.pr) {
            (Since::Turn, Some(turn), _) => git2::Oid::from_str(&turn.commit)
                .map(Baseline::Snapshot)
                .unwrap_or(Baseline::Head),
            (Since::Pr, _, Some(pr)) => Baseline::Pr {
                base: pr.base,
                head: pr.head,
            },
            _ => Baseline::Head,
        }
    }

    // ---- Loading ---------------------------------------------------------

    /// Re-reads git status, agent state and the file tree; reloads the open file.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let is_repo = self.is_repo;
        let since = self.since;
        let pr = (since == Since::Pr).then(|| self.baseline());
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { scan(&root, is_repo, since, pr) })
                .await;
            this.update(cx, |this, cx| {
                let Scan {
                    changes,
                    branch,
                    tree,
                    turn,
                    edits,
                } = result;
                this.changes = changes;
                this.branch = branch;
                this.tree = Some(tree);
                this.turn = turn;
                this.edits = edits;
                this.update_visible_nodes();
                if std::mem::take(&mut this.first_load) {
                    // Start on real code, not on a lockfile.
                    let first = this
                        .changes
                        .iter()
                        .find(|c| !is_generated(&c.path))
                        .or(this.changes.first());
                    if let Some(first) = first {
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
        if self.open.as_ref().is_some_and(|o| o.rel == rel) && self.loading.is_none() {
            return;
        }
        // Remember where the current tab was, and add a tab for this file.
        if let (Some(open), Some(row)) = (&self.open, self.top_row()) {
            self.tab_rows.insert(open.rel.clone(), row);
        }
        if !self.tabs.contains(&rel) {
            let at = self
                .open
                .as_ref()
                .and_then(|o| self.tabs.iter().position(|t| *t == o.rel))
                .map_or(self.tabs.len(), |i| i + 1);
            self.tabs.insert(at, rel.clone());
        }
        // Back where the tab was left, unless a jump was asked for (n / N).
        if self.pending_jump.is_none()
            && let Some(row) = self.tab_rows.get(&rel)
        {
            self.pending_jump = Some(Jump::Row(*row));
        }
        self.blame_row = None;
        self.current_hunk = None;
        self.selection = None;
        if self.pending_jump.is_none() && self.mode == Mode::Full {
            self.pending_jump = Some(Jump::FirstChange);
        }
        self.load(rel, false, cx);
    }

    /// Closes a tab; closing the active one shows its neighbor.
    fn close_tab(&mut self, rel: &Path, cx: &mut Context<Self>) {
        let Some(ix) = self.tabs.iter().position(|t| t == rel) else {
            return;
        };
        self.tabs.remove(ix);
        self.tab_rows.remove(rel);
        let was_active = self.open.as_ref().is_some_and(|o| o.rel == rel)
            || self.loading.as_deref() == Some(rel);
        if was_active {
            let next = self
                .tabs
                .get(ix)
                .or(self.tabs.get(ix.wrapping_sub(1)))
                .cloned();
            self.open = None;
            self.loading = None;
            self.load_task = None;
            self.search = None;
            self.selection = None;
            self.blame_row = None;
            if let Some(next) = next {
                self.open_file(next, cx);
            }
        }
        cx.notify();
    }

    fn close_active_tab(&mut self, _: &CloseTab, _: &mut Window, cx: &mut Context<Self>) {
        let active = self
            .loading
            .clone()
            .or_else(|| self.open.as_ref().map(|o| o.rel.clone()));
        if let Some(rel) = active {
            self.close_tab(&rel, cx);
        }
    }

    /// Finds where the explained blocks are used, in the background.
    fn request_usages(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let Some(summary) = &open.summary else { return };
        if open.usages.is_some() {
            return;
        }
        let names: Vec<(String, u32)> = summary
            .sections
            .iter()
            .filter(|s| !s.name.is_empty())
            .map(|s| (s.name.clone(), s.line))
            .collect();
        let (root, rel) = (self.root.clone(), open.rel.clone());
        let exclude = crate::settings::get().files_exclude.clone();
        self.usages_task = Some(cx.spawn(async move |this, cx| {
            let rel_bg = rel.clone();
            let found = cx
                .background_executor()
                .spawn(async move { crate::usages::find(&root, &exclude, &rel_bg, &names) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(open) = this.open.as_mut().filter(|o| o.rel == rel) {
                    open.usages = Some(found);
                    this.rebuild_cards();
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Loads blame for the open file in the background.
    fn request_blame(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        if !self.is_repo || open.blame.is_some() {
            return;
        }
        let (root, rel) = (self.root.clone(), open.rel.clone());
        let baseline = self.baseline();
        self.blame_task = Some(cx.spawn(async move |this, cx| {
            let rel_bg = rel.clone();
            let blame = cx
                .background_executor()
                .spawn(async move {
                    Repo::discover(&root)
                        .ok()
                        .map(|r| r.blame(&rel_bg, baseline))
                })
                .await;
            this.update(cx, |this, cx| {
                if let (Some(open), Some(blame)) = (&mut this.open, blame)
                    && open.rel == rel
                {
                    open.blame = Some(std::sync::Arc::new(blame));
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn load(&mut self, rel: PathBuf, keep_position: bool, cx: &mut Context<Self>) {
        let kind = self.change_kind(&rel);
        let root = self.root.clone();
        let baseline = self.baseline();
        self.loading = Some(rel.clone());
        cx.notify();
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let rel_bg = rel.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move { read_doc(&root, &rel_bg, kind, baseline) })
                .await;
            this.update(cx, |this, cx| {
                this.set_doc(rel, kind, loaded, keep_position, cx)
            })
            .ok();
        }));
    }

    fn set_doc(
        &mut self,
        rel: PathBuf,
        kind: Option<ChangeKind>,
        loaded: Loaded,
        keep_position: bool,
        cx: &mut Context<Self>,
    ) {
        if self.loading.as_ref() == Some(&rel) {
            self.loading = None;
        }
        let Loaded {
            doc,
            prompt,
            summary,
        } = loaded;
        // Remember what the reader was looking at, by line number.
        let previous = self.open.as_ref().filter(|o| o.rel == rel && keep_position);
        let anchor_line = previous.and_then(|open| {
            self.top_row()
                .and_then(|r| open.doc.rows.get(r))
                .and_then(|r| r.new_no.or(r.old_no))
        });
        let revealed_lines: HashSet<u32> = previous
            .map(|open| {
                open.doc
                    .rows
                    .iter()
                    .zip(&open.revealed)
                    .filter(|(_, rev)| **rev)
                    .filter_map(|(row, _)| row.new_no)
                    .collect()
            })
            .unwrap_or_default();
        let collapsed = previous.map_or(is_generated(&rel) && doc.is_changed(), |o| o.collapsed);
        // Where blocks are used changes rarely: keep it while the file is edited.
        let usages = previous.and_then(|o| o.usages.clone());
        // Keep a summary across reloads while it still applies.
        let summary = summary.or_else(|| {
            previous
                .filter(|o| o.prompt == prompt)
                .and_then(|o| o.summary.clone())
        });

        let revealed: Vec<bool> = doc
            .rows
            .iter()
            .map(|r| r.new_no.is_some_and(|n| revealed_lines.contains(&n)))
            .collect();
        if !keep_position {
            self.selection = None;
            self.split_x = 0.;
        }
        let markdown = crate::markdown::is_markdown(&rel)
            .then(|| std::rc::Rc::new(markdown_view::Preview::new(&doc)));
        self.open = Some(OpenFile {
            rel,
            kind,
            doc,
            items: Vec::new(),
            widest: 0,
            widest_len: 0,
            revealed,
            collapsed,
            prompt,
            summary,
            markdown,
            blame: None,
            usages,
        });
        self.rebuild_cards();
        self.request_usages(cx);
        self.rerun_search();
        if keep_position && self.blame_row.is_some() {
            // The file changed on disk: blame it again.
            self.request_blame(cx);
        } else if !keep_position {
            self.blame_row = None;
        }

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
                Some(Jump::Row(row)) => {
                    if let Some(open) = &self.open {
                        let ix = doc::item_for_row(&open.items, row);
                        self.scroll.scroll_to_item_strict(ix, ScrollStrategy::Top);
                    }
                }
                Some(Jump::Found(target)) => self.land_on(&target),
                None => {}
            }
        }
        cx.notify();
    }

    /// Recomputes annotation cards (edit notes + AI summary) and the layout.
    fn rebuild_cards(&mut self) {
        let Some(open) = &mut self.open else { return };
        let mut cards = Vec::new();
        if let Some(summary) = &open.summary {
            let mut details = Vec::new();
            if !summary.flow.is_empty() {
                details.push(format!("Flow: {}", summary.flow.trim_matches('`')));
            }
            if !summary.change.is_empty() && open.doc.is_changed() {
                details.push(format!("Change: {}", summary.change));
            }
            cards.push(Card::with_details(
                0,
                CardKind::Overview,
                &summary.overview,
                &details,
            ));
            for section in &summary.sections {
                if let Some(row) = open
                    .doc
                    .rows
                    .iter()
                    .position(|r| r.new_no == Some(section.line))
                {
                    let mut details = Vec::new();
                    if !section.io.is_empty() {
                        details.push(section.io.trim_matches('`').to_string());
                    }
                    let used =
                        open.usages
                            .as_ref()
                            .and_then(|u| u.get(&section.name))
                            .map(|hits| {
                                crate::usages::describe(hits, &open.rel).map_or_else(
                                    || "Not used elsewhere".to_string(),
                                    |d| format!("Used in {d}"),
                                )
                            });
                    details.extend(used);
                    cards.push(Card::with_details(
                        row,
                        CardKind::Summary,
                        &section.summary,
                        &details,
                    ));
                }
            }
        }
        let mut seen: HashSet<(usize, String)> = HashSet::new();
        let notes = if self.since == Since::Pr {
            &[][..]
        } else {
            &self.edits[..]
        };
        for note in notes.iter().filter(|n| n.file == open.rel) {
            let row = anchor_row(&open.doc, &note.anchor).unwrap_or(0);
            let reason = if note.reason.is_empty() {
                format!("{} by the agent (no explanation captured)", note.tool)
            } else {
                note.reason.clone()
            };
            if seen.insert((row, reason.clone())) {
                cards.push(Card::new(row, CardKind::Note, &reason));
            }
        }
        open.doc.set_cards(cards);
        self.relayout();
    }

    fn relayout(&mut self) {
        let split = self.split_view();
        if let Some(open) = &mut self.open {
            open.items = open.doc.layout(self.mode, &open.revealed, self.show_cards);
            if split {
                open.items = doc::split(std::mem::take(&mut open.items), &open.doc.rows);
            }
            let rows = &open.doc.rows;
            (open.widest, open.widest_len) = open
                .items
                .iter()
                .enumerate()
                .filter_map(|(ix, item)| match item {
                    Item::Row(r) => Some((ix, rows.get(*r)?.text.chars().count())),
                    _ => None,
                })
                .max_by_key(|&(_, len)| len)
                .unwrap_or((0, 0));
        }
    }

    /// Scrolls both halves of the split view sideways by `dx` pixels, no
    /// further than the longest line needs.
    pub(crate) fn note_char_width(&mut self, window: &Window) {
        self.char_w = measure_char(window);
    }

    fn scroll_split_x(&mut self, dx: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let longest = open
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Pair { left, right } => Some([*left, *right]),
                _ => None,
            })
            .flatten()
            .flatten()
            .filter_map(|r| open.doc.rows.get(r))
            .map(|row| row.text.chars().count())
            .max()
            .unwrap_or(0);
        let char_w = measure_char(window);
        let view_w = f32::from(self.scroll.0.borrow().base_handle.bounds().size.width);
        // Each half: (view - divider) / 2, less the gutter (number, bar, sign).
        let half_text = ((view_w - 1.) / 2. - 50. - 3. - 22.).max(40.);
        let max = (longest as f32 * char_w + 40. - half_text).max(0.);
        let x = (self.split_x + dx).clamp(0., max);
        if x != self.split_x {
            self.split_x = x;
            cx.notify();
        }
    }

    /// Diff shown side by side (old left, new right).
    fn split_view(&self) -> bool {
        crate::settings::get().split
            && self.mode == Mode::Diff
            && self.open.as_ref().is_some_and(|o| o.doc.has_diff)
    }

    fn toggle_split(&mut self, _: &ToggleSplit, _: &mut Window, cx: &mut Context<Self>) {
        self.set_split(!crate::settings::get().split, cx);
    }

    fn set_split(&mut self, on: bool, cx: &mut Context<Self>) {
        // Choosing a diff layout shows the diff.
        if self.showing_preview() {
            self.preview = false;
        }
        if self.mode != Mode::Diff {
            self.set_mode(Mode::Diff, cx);
        }
        if let Err(err) = crate::settings::write_value("diffEditor.renderSideBySide", &on.into()) {
            crate::theme::set_notice(format!("Could not save settings: {err}"));
        }
        crate::theme::settings_changed(cx);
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

    /// Checks now and then whether an automatic turn has gone quiet.
    fn start_turn_tick(&mut self, cx: &mut Context<Self>) {
        if !self.is_repo {
            return;
        }
        let root = self.root.clone();
        self.turn_tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
                if !crate::settings::get().auto_turns {
                    continue;
                }
                let root = root.clone();
                let changed = cx
                    .background_executor()
                    .spawn(async move {
                        Repo::discover(&root)
                            .ok()
                            .is_some_and(|r| agent::track(&r).unwrap_or(false))
                    })
                    .await;
                if changed && this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        }));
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
                    watcher
                        .watch(&root, notify::RecursiveMode::Recursive)
                        .ok()?;
                    Some(watcher)
                })
                .await;
            if this.update(cx, |this, _| this._watcher = watcher).is_err() {
                return;
            }
            while rx.next().await.is_some() {
                // Debounce: agents write many files in quick succession.
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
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
                Item::Pair { left, right } => left.or(*right),
                _ => None,
            })
            .or_else(|| doc::row_for_item(&open.items, top))
    }

    /// First and last line (new side) on screen.
    fn visible_lines(&self) -> Option<(u32, u32)> {
        let open = self.open.as_ref()?;
        let shown = self.page_lines().ceil() as usize + 2;
        let (mut lo, mut hi) = (u32::MAX, 0);
        for item in open.items.iter().skip(self.top_item()).take(shown) {
            let rows = match item {
                Item::Row(r) | Item::Card { row: r, .. } => [Some(*r), None],
                Item::Pair { left, right } => [*left, *right],
                Item::Fold(range) => [Some(range.start), range.end.checked_sub(1)],
            };
            for n in rows
                .into_iter()
                .flatten()
                .filter_map(|r| open.doc.rows.get(r)?.new_no)
            {
                lo = lo.min(n);
                hi = hi.max(n);
            }
        }
        (hi > 0).then_some((lo, hi))
    }

    /// Whether the lines on screen have been explained.
    fn visible_explained(&self) -> bool {
        let Some(summary) = self.open.as_ref().and_then(|o| o.summary.as_ref()) else {
            return false;
        };
        self.visible_lines().is_none_or(|v| summary.covers(v))
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        // Choosing Diff or Full leaves the Markdown preview.
        if self.showing_preview() {
            self.preview = false;
            cx.notify();
        }
        if self.mode == mode {
            return;
        }
        let anchor = self.top_row();
        self.mode = mode;
        self.relayout();
        if let (Some(open), Some(row)) = (&self.open, anchor) {
            let ix = doc::item_for_row(&open.items, row);
            self.scroll.scroll_to_item_strict(ix, ScrollStrategy::Top);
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

    fn set_since(&mut self, since: Since, cx: &mut Context<Self>) {
        if self.since != since {
            self.since = since;
            self.first_load = true;
            self.open = None;
            self.refresh(cx);
            cx.notify();
        }
    }

    fn toggle_since(&mut self, _: &ToggleSince, _: &mut Window, cx: &mut Context<Self>) {
        if self.turn.is_none() {
            return;
        }
        let next = match self.since {
            Since::Commit => Since::Turn,
            Since::Turn => Since::Commit,
            Since::Pr => return,
        };
        self.set_since(next, cx);
    }

    fn toggle_cards(&mut self, _: &ToggleCards, _: &mut Window, cx: &mut Context<Self>) {
        let anchor = self.top_row();
        self.show_cards = !self.show_cards;
        self.relayout();
        if let (Some(open), Some(row)) = (&self.open, anchor) {
            let ix = doc::item_for_row(&open.items, row);
            self.scroll.scroll_to_item_strict(ix, ScrollStrategy::Top);
        }
        cx.notify();
    }

    fn go_to_hunk(&mut self, hunk: Option<usize>) {
        let Some(open) = &self.open else { return };
        let Some(h) = hunk.filter(|&h| h < open.doc.hunk_starts.len()) else {
            return;
        };
        self.current_hunk = Some(h);
        let row = open.doc.hunk_starts[h];
        let ix = doc::item_for_row(&open.items, row);
        self.scroll
            .scroll_to_item_strict(ix, ScrollStrategy::Center);
    }

    fn step_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self
            .open
            .as_ref()
            .filter(|o| !o.collapsed)
            .map_or(0, |o| o.doc.hunk_starts.len());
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
                self.pending_jump = Some(if forward {
                    Jump::FirstChange
                } else {
                    Jump::LastChange
                });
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
        self.sidebar_scroll
            .scroll_to_item(i, ScrollStrategy::Nearest);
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
        let content = open.items.len() as f32 * f32::from(theme::line_height());
        let min_y = -(content - viewport).max(0.);
        let mut offset = handle.offset();
        let y = f32::from(offset.y) - lines * f32::from(theme::line_height());
        offset.y = px(y.clamp(min_y, 0.));
        handle.set_offset(offset);
        drop(state);
        cx.notify();
    }

    fn page_lines(&self) -> f32 {
        let height = f32::from(self.scroll.0.borrow().base_handle.bounds().size.height);
        (height / f32::from(theme::line_height()) - 2.).max(1.)
    }

    /// Sideways, for long lines: both halves together in split view.
    fn scroll_x(&mut self, dx: f32, window: &mut Window, cx: &mut Context<Self>) {
        if self.split_view() {
            return self.scroll_split_x(dx, window, cx);
        }
        let state = self.scroll.0.borrow();
        let handle = &state.base_handle;
        let mut offset = handle.offset();
        let max = f32::from(handle.max_offset().x);
        offset.x = px((f32::from(offset.x) - dx).clamp(-max, 0.));
        handle.set_offset(offset);
        drop(state);
        cx.notify();
    }

    fn scroll_left(&mut self, _: &ScrollLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_x(-80., window, cx);
    }

    fn scroll_right(&mut self, _: &ScrollRight, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_x(80., window, cx);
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

    fn reveal(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            for r in &mut open.revealed[range] {
                *r = true;
            }
        }
        self.relayout();
        cx.notify();
    }

    fn expand_generated(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            open.collapsed = false;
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

    fn open_folder(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        crate::launcher::prompt_and_open(window, cx);
    }

    // ---- Selection & clipboard -------------------------------------------

    fn select_start(&mut self, pos: Pos, extend: bool, clicks: usize, cx: &mut Context<Self>) {
        // A plain click on a line shows who last changed it.
        if clicks == 1 && !extend {
            self.blame_row = Some(pos.row);
            self.request_blame(cx);
        }
        let Some(open) = &self.open else { return };
        let text = open.doc.rows.get(pos.row).map_or("", |r| r.text.as_str());
        self.selection = Some(match clicks {
            2 => {
                let w = word_at(text, pos.col);
                Selection {
                    anchor: Pos {
                        row: pos.row,
                        col: w.start,
                    },
                    head: Pos {
                        row: pos.row,
                        col: w.end,
                    },
                }
            }
            n if n >= 3 => Selection {
                anchor: Pos {
                    row: pos.row,
                    col: 0,
                },
                head: Pos {
                    row: pos.row,
                    col: text.len(),
                },
            },
            _ => match self.selection {
                Some(sel) if extend => Selection {
                    anchor: sel.anchor,
                    head: pos,
                },
                _ => Selection {
                    anchor: pos,
                    head: pos,
                },
            },
        });
        self.dragging = clicks == 1;
        cx.notify();
    }

    fn select_drag(&mut self, pos: Pos, cx: &mut Context<Self>) {
        if let Some(sel) = &mut self.selection
            && sel.head != pos
        {
            sel.head = pos;
            cx.notify();
        }
    }

    /// Text of the selection, as displayed (folded and hidden rows skipped).
    fn selected_text(&self) -> Option<String> {
        let open = self.open.as_ref()?;
        let sel = self.selection?;
        let (a, b) = sel.ordered();
        let mut lines = Vec::new();
        // Shown rows in document order (split view shows each pair's sides).
        let mut shown: Vec<usize> = open
            .items
            .iter()
            .flat_map(|item| match item {
                Item::Row(r) => vec![*r],
                Item::Pair { left, right } => left.iter().chain(right).copied().collect(),
                _ => Vec::new(),
            })
            .collect();
        shown.sort_unstable();
        shown.dedup();
        for r in &shown {
            if *r < a.row || *r > b.row {
                continue;
            }
            let text = &open.doc.rows[*r].text;
            if let Some(cols) = sel.cols_in(*r, text.len()) {
                lines.push(text[cols].to_string());
            } else if a == b {
                continue;
            }
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let Some(last) = open.doc.rows.len().checked_sub(1) else {
            return;
        };
        self.selection = Some(Selection {
            anchor: Pos { row: 0, col: 0 },
            head: Pos {
                row: last,
                col: open.doc.rows[last].text.len(),
            },
        });
        cx.notify();
    }

    // ---- Search ----------------------------------------------------------

    fn open_search(&mut self, _: &OpenSearch, window: &mut Window, cx: &mut Context<Self>) {
        // Find works on the source, so leave the preview.
        self.preview &= !self.showing_preview();
        if self.search.is_none() {
            // Seed with the selected word, like most editors.
            let query = self
                .selected_text()
                .filter(|t| !t.contains('\n') && t.len() <= 80)
                .unwrap_or_default();
            self.search = Some(Search {
                query,
                matches: Vec::new(),
                current: None,
            });
            self.rerun_search();
            self.step_search(true);
        }
        window.focus(&self.search_focus, cx);
        cx.notify();
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn rerun_search(&mut self) {
        let (Some(search), Some(open)) = (&mut self.search, &self.open) else {
            return;
        };
        search.matches.clear();
        search.current = None;
        let needle = search.query.to_ascii_lowercase();
        if needle.is_empty() {
            return;
        }
        let full = self.mode == Mode::Full && open.doc.has_diff;
        for (r, row) in open.doc.rows.iter().enumerate() {
            if full && row.kind == RowKind::Removed {
                continue;
            }
            // ASCII lowercasing keeps byte offsets valid for highlighting.
            let hay = row.text.to_ascii_lowercase();
            let mut from = 0;
            while let Some(i) = hay[from..].find(&needle) {
                let start = from + i;
                search.matches.push((r, start..start + needle.len()));
                from = start + needle.len().max(1);
            }
        }
    }

    /// Moves to the next/previous match, starting from the viewport top.
    fn step_search(&mut self, forward: bool) {
        let top = self.top_row().unwrap_or(0);
        let Some(search) = &mut self.search else {
            return;
        };
        let n = search.matches.len();
        if n == 0 {
            return;
        }
        let next = match (search.current, forward) {
            (Some(c), true) => (c + 1) % n,
            (Some(c), false) => (c + n - 1) % n,
            (None, true) => search
                .matches
                .iter()
                .position(|(r, _)| *r >= top)
                .unwrap_or(0),
            (None, false) => search
                .matches
                .iter()
                .rposition(|(r, _)| *r < top)
                .unwrap_or(n - 1),
        };
        search.current = Some(next);
        let row = search.matches[next].0;
        // Unfold the match if it is hidden in diff view.
        if let Some(open) = &mut self.open {
            open.collapsed = false;
            if let Some(r) = open.revealed.get_mut(row) {
                *r = true;
            }
        }
        self.relayout();
        if let Some(open) = &self.open {
            let ix = doc::item_for_row(&open.items, row);
            self.scroll
                .scroll_to_item_strict(ix, ScrollStrategy::Center);
        }
    }

    fn search_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let Some(search) = &mut self.search else {
            return;
        };
        let ctrl = ks.modifiers.control || ks.modifiers.platform;
        match ks.key.as_str() {
            "escape" => return self.close_search(window, cx),
            "enter" => {
                self.step_search(!ks.modifiers.shift);
                cx.notify();
                return;
            }
            "backspace" => {
                if ctrl {
                    search.query.clear();
                } else {
                    search.query.pop();
                }
            }
            "v" if ctrl => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    search.query.push_str(text.lines().next().unwrap_or(""));
                }
            }
            _ => match &ks.key_char {
                Some(ch) if !ctrl && !ch.chars().any(char::is_control) => search.query.push_str(ch),
                _ => return,
            },
        }
        cx.stop_propagation();
        self.rerun_search();
        self.step_search(true);
        cx.notify();
    }

    // ---- AI summaries ----------------------------------------------------

    fn explain(&mut self, _: &Explain, _: &mut Window, cx: &mut Context<Self>) {
        self.start_explain(cx);
    }

    fn start_explain(&mut self, cx: &mut Context<Self>) {
        if matches!(self.explaining, Explaining::Running) {
            return;
        }
        let Some(open) = &self.open else { return };
        if open.doc.rows.is_empty() || open.doc.notice.is_some() {
            return;
        }
        let rel = open.rel.clone();
        // The whole file's prompt: what its summary is saved under.
        let key = open.prompt.clone();
        let lines = prompt_lines(&open.doc);
        // A long file is explained a part at a time: what is on screen and
        // the code around it. Press E again further down for the next part.
        let part = (lines.len() > summarize::WHOLE_FILE_LINES).then(|| {
            let visible = self
                .visible_lines()
                .unwrap_or((1, 60.min(lines.len() as u32)));
            summarize::part(&lines, visible)
        });
        let prompt = match part {
            Some(range) => {
                let language = open.doc.lang.map_or("plain text", |l| l.name());
                summarize::part_prompt(&rel, language, &lines, range)
            }
            None => key.clone(),
        };
        drop(lines);
        self.explaining = Explaining::Running;
        self.show_cards = true;
        cx.notify();
        self.explain_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { summarize::summarize(&prompt) })
                .await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(summary) => {
                        this.explaining = Explaining::Idle;
                        if let Some(open) = this
                            .open
                            .as_mut()
                            .filter(|o| o.rel == rel && o.prompt == key)
                        {
                            let summary = match part {
                                Some(range) => {
                                    let merged =
                                        summarize::merge(open.summary.take(), summary, range);
                                    // Reopening the file shows every part explained so far.
                                    summarize::store(&key, &merged);
                                    merged
                                }
                                None => summary,
                            };
                            open.summary = Some(summary);
                            open.usages = None;
                            this.rebuild_cards();
                            this.request_usages(cx);
                        }
                    }
                    Err(err) => this.explaining = Explaining::Failed(format!("{err:#}")),
                }
                cx.notify();
            })
            .ok();
        }));
    }
}

/// Everything a refresh computes off the UI thread.
struct Scan {
    changes: Vec<Change>,
    branch: Option<String>,
    tree: FileTree,
    turn: Option<Turn>,
    edits: Vec<EditNote>,
}

fn scan(root: &Path, is_repo: bool, since: Since, pr: Option<Baseline>) -> Scan {
    let tree = FileTree::scan(root, &crate::settings::get().files_exclude);
    let Some(repo) = is_repo.then(|| Repo::discover(root).ok()).flatten() else {
        return Scan {
            changes: Vec::new(),
            branch: None,
            tree,
            turn: None,
            edits: Vec::new(),
        };
    };
    if crate::settings::get().auto_turns {
        let _ = agent::track(&repo);
    }
    let turn = agent::read_turn(repo.git_dir());
    let edits = agent::read_edits(repo.git_dir());
    let baseline = match (since, &turn, pr) {
        (Since::Pr, _, Some(pr)) => pr,
        (Since::Turn, Some(t), _) => git2::Oid::from_str(&t.commit)
            .map(Baseline::Snapshot)
            .unwrap_or(Baseline::Head),
        _ => Baseline::Head,
    };
    let mut changes = repo.changes_since(baseline).unwrap_or_default();
    for change in &mut changes {
        change.stats = file_stats(&repo, baseline, change);
    }
    Scan {
        changes,
        branch: repo.branch(),
        tree,
        turn,
        edits,
    }
}

fn file_stats(repo: &Repo, baseline: Baseline, change: &Change) -> Option<(usize, usize)> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    let path = repo.root().join(&change.path);
    let new = match (change.kind, baseline.head_commit()) {
        (ChangeKind::Deleted, _) => String::new(),
        (_, Some(head)) => {
            let bytes = repo.bytes_at(head, &change.path)?;
            if bytes.len() as u64 > LIMIT || bytes.contains(&0) {
                return None;
            }
            String::from_utf8_lossy(&bytes).into_owned()
        }
        _ => {
            if std::fs::metadata(&path).ok()?.len() > LIMIT {
                return None;
            }
            let bytes = std::fs::read(&path).ok()?;
            if bytes.contains(&0) {
                return None;
            }
            String::from_utf8_lossy(&bytes).into_owned()
        }
    };
    let old = match change.kind {
        ChangeKind::Added => String::new(),
        _ => repo.content_at(baseline, &change.path).unwrap_or_default(),
    };
    Some(doc::line_stats(&old, &new))
}

fn read_doc(root: &Path, rel: &Path, kind: Option<ChangeKind>, baseline: Baseline) -> Loaded {
    let doc = (|| {
        let new = if let Some(head) = baseline.head_commit() {
            // A pull request: the file as the PR has it, not as on disk.
            match Repo::discover(root)
                .ok()
                .and_then(|r| r.bytes_at(head, rel))
            {
                Some(bytes) => bytes,
                None if kind == Some(ChangeKind::Deleted) => Vec::new(),
                None => {
                    return Doc::notice(format!(
                        "{} is not in this pull request's version of the code.",
                        rel.display()
                    ));
                }
            }
        } else {
            match std::fs::read(root.join(rel)) {
                Ok(bytes) => bytes,
                Err(_) if kind == Some(ChangeKind::Deleted) => Vec::new(),
                Err(err) => return Doc::notice(format!("Cannot read {}: {err}", rel.display())),
            }
        };
        let old = match kind {
            None => None,
            Some(ChangeKind::Added) => Some(String::new()),
            Some(_) => Some(
                Repo::discover(root)
                    .ok()
                    .and_then(|repo| repo.content_at(baseline, rel))
                    .unwrap_or_default(),
            ),
        };
        Doc::load(rel, old.as_deref(), &new)
    })();
    let lines = prompt_lines(&doc);
    let language = doc.lang.map_or("plain text", |l| l.name());
    let prompt = summarize::prompt(rel, language, &lines);
    let summary = summarize::cached(&prompt);
    Loaded {
        doc,
        prompt,
        summary,
    }
}

/// Width of one character of the (monospace) code font.
fn measure_char(window: &Window) -> f32 {
    let font = gpui::font(theme::code_font());
    let text = window.text_system();
    text.advance(text.resolve_font(&font), theme::code_size(), 'm')
        .map_or(f32::from(theme::code_size()) * 0.6, |s| f32::from(s.width))
}

/// The file's current lines, as the AI sees them.
fn prompt_lines(doc: &Doc) -> Vec<summarize::Line<'_>> {
    doc.rows
        .iter()
        .filter_map(|r| {
            r.new_no.map(|number| summarize::Line {
                number,
                text: &r.text,
                changed: r.kind == RowKind::Added,
            })
        })
        .collect()
}

/// The row where an edit's inserted text starts.
fn anchor_row(doc: &Doc, anchor: &str) -> Option<usize> {
    let first = anchor
        .lines()
        .map(|l| doc::normalize(l).trim().to_owned())
        .find(|l| l.len() >= 3)?;
    let rows = &doc.rows;
    rows.iter()
        .position(|r| r.kind == RowKind::Added && r.text.trim() == first)
        .or_else(|| {
            rows.iter()
                .position(|r| r.new_no.is_some() && r.text.trim() == first)
        })
        .or_else(|| {
            rows.iter()
                .position(|r| r.new_no.is_some() && r.text.contains(&first))
        })
}

/// Byte range of the word around `col`.
fn word_at(text: &str, col: usize) -> Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let col = col.min(text.len());
    let start = text[..col]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(col, |(i, _)| i);
    let end = text[col..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(i, _)| col + i);
    start..end
}

/// Paths whose changes never affect what we show.
fn is_noise(path: &Path) -> bool {
    let mut in_git = false;
    for c in path.components() {
        let s = c.as_os_str();
        if in_git {
            // Inside .git only the index, HEAD, refs and our own state matter.
            return !(s == "index" || s == "HEAD" || s == "refs" || s == "codelens");
        }
        if s == ".git" {
            in_git = true;
        } else if s == "target" || s == "node_modules" || s == ".next" || s == "__pycache__" {
            return true;
        }
    }
    false
}

/// Folder picker for "Open Folder…"; shared with the launcher.
pub fn folder_prompt(
    cx: &App,
) -> futures::channel::oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
    cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Open in codelens".into()),
    })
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
        assert!(!is_noise(Path::new("/r/.git/codelens/edits.jsonl")));
        assert!(!is_noise(Path::new("/r/src/main.rs")));
    }

    #[test]
    fn words_and_selection() {
        assert_eq!(word_at("let total = 1;", 6), 4..9);
        assert_eq!(word_at("a.b", 1), 0..1);
        assert_eq!(word_at("a . b", 2), 2..2);
        let sel = Selection {
            anchor: Pos { row: 3, col: 4 },
            head: Pos { row: 1, col: 2 },
        };
        assert_eq!(sel.cols_in(1, 10), Some(2..10));
        assert_eq!(sel.cols_in(2, 10), Some(0..10));
        assert_eq!(sel.cols_in(3, 10), Some(0..4));
        assert_eq!(sel.cols_in(4, 10), None);
    }

    #[test]
    fn notes_anchor_to_inserted_line() {
        let doc = Doc::build(None, Some("a\nb\n"), "a\n\tlet x = 1;\nb\n");
        assert_eq!(anchor_row(&doc, "\tlet x = 1;\n"), Some(1));
        assert_eq!(anchor_row(&doc, ""), None);
    }
}
