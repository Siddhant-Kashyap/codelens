//! Search across the whole project: file names and code, for the search box
//! (Ctrl+P). There is no index to build or keep fresh: each file is read once
//! per opening of the box, then searched in memory on every core.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use git2::Oid;
use regex::{Regex, RegexBuilder};

use crate::doc::normalize;
use crate::git::{Repo, is_generated};

/// Files larger than this are data, not code to read.
const MAX_FILE: u64 = 2 * 1024 * 1024;
/// Text kept in memory while the box is open; past it, files are read again
/// for each search.
const MAX_MEMORY: usize = 256 * 1024 * 1024;
/// Stop after this many matching lines: the query is too vague.
pub const MAX_HITS: usize = 1000;
/// Matching lines listed per file.
const MAX_PER_FILE: usize = 100;
/// File names listed above the code.
pub const MAX_FILES: usize = 8;
/// Longest query searched for (a pasted snippet).
pub const MAX_QUERY: usize = 4000;

/// Everything searchable, in the order results are listed.
pub struct Corpus {
    root: PathBuf,
    /// Search this commit (a pull request's head) instead of the disk.
    commit: Option<Oid>,
    files: Vec<File>,
    loaded: AtomicUsize,
}

struct File {
    rel: PathBuf,
    /// Lowercase, with `/` separators.
    path: String,
    /// Read on first use; `None` inside for binary, huge or unreadable files.
    text: OnceLock<Option<String>>,
}

/// A matching line of code.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub file: PathBuf,
    /// 1-based.
    pub line: u32,
    /// The line around the match, cut to fit a result row.
    pub excerpt: String,
    /// The match within `excerpt`.
    pub mark: Range<usize>,
    /// The line defines the name searched for.
    pub definition: bool,
    pub target: Target,
}

/// What to select after opening the file. Columns are bytes into the line as
/// displayed (tabs expanded).
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub line: u32,
    /// The first matching line as displayed, to find it again if the file
    /// changed since the search.
    pub text: Option<String>,
    /// Start column, how many lines further the match ends, and end column.
    pub cols: Option<(usize, usize, usize)>,
}

#[derive(Default, Debug)]
pub struct Hits {
    pub hits: Vec<Hit>,
    /// More lines match than are listed.
    pub more: bool,
}

impl Corpus {
    /// `changed` files come first in results, generated ones last.
    pub fn new(
        root: PathBuf,
        commit: Option<Oid>,
        files: Vec<PathBuf>,
        changed: &HashSet<PathBuf>,
    ) -> Corpus {
        let files = match commit {
            Some(commit) => Repo::discover(&root)
                .map(|r| r.files_at(commit))
                .unwrap_or_default(),
            None => files,
        };
        let mut files: Vec<File> = files
            .into_iter()
            .map(|rel| File {
                path: rel.to_string_lossy().replace('\\', "/").to_lowercase(),
                rel,
                text: OnceLock::new(),
            })
            .collect();
        files.sort_by_cached_key(|f| {
            (
                is_generated(&f.rel),
                !changed.contains(&f.rel),
                f.path.clone(),
            )
        });
        Corpus {
            root,
            commit,
            files,
            loaded: AtomicUsize::new(0),
        }
    }

    /// Files whose name or path matches every word of `query`, best first.
    pub fn files(&self, query: &str) -> Vec<PathBuf> {
        let query = query.trim().replace('\\', "/").to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() || query.len() > 200 {
            return Vec::new();
        }
        let mut found: Vec<(u32, usize, usize)> = self
            .files
            .iter()
            .enumerate()
            .filter_map(|(ix, f)| {
                let score = words
                    .iter()
                    .map(|w| score(&f.path, w))
                    .sum::<Option<u32>>()?;
                // Same quality: the shorter path, then listing order.
                Some((score, f.path.len(), ix))
            })
            .collect();
        found.sort_unstable();
        // Loose matches only help when nothing matches properly.
        let best = found.first().map_or(0, |f| f.0);
        found
            .into_iter()
            .take_while(|f| best >= LOOSE || f.0 < LOOSE)
            .take(MAX_FILES)
            .map(|(_, _, ix)| self.files[ix].rel.clone())
            .collect()
    }

    /// Reads every file into memory, so the first search is fast too.
    pub fn warm(&self, latest: &AtomicU64, id: u64) {
        self.each(latest, id, |_, _| true);
    }

    /// Lines matching `query`, or `None` if a newer search took over
    /// (`latest` moved on from `id`).
    pub fn code(&self, query: &str, latest: &AtomicU64, id: u64) -> Option<Hits> {
        let Some(pattern) = pattern(query) else {
            return Some(Hits::default());
        };
        let name = is_name(query.trim());
        let found: Mutex<Vec<(bool, usize, Hit)>> = Mutex::new(Vec::new());
        let count = AtomicUsize::new(0);
        self.each(latest, id, |ix, text| {
            let hits = hits_in(&self.files[ix].rel, text, &pattern, name);
            if !hits.is_empty() {
                count.fetch_add(hits.len(), Ordering::Relaxed);
                let mut found = found.lock().unwrap();
                found.extend(hits.into_iter().map(|h| (!h.definition, ix, h)));
            }
            count.load(Ordering::Relaxed) <= MAX_HITS
        });
        if latest.load(Ordering::Relaxed) != id {
            return None;
        }
        let mut found = found.into_inner().unwrap();
        found.sort_by_key(|(not_def, ix, h)| (*not_def, *ix, h.line));
        let more = found.len() > MAX_HITS;
        Some(Hits {
            hits: found.into_iter().take(MAX_HITS).map(|f| f.2).collect(),
            more,
        })
    }

    /// Runs `visit` on every file's text, in parallel and roughly in order,
    /// until it returns false or a newer search starts.
    fn each(&self, latest: &AtomicU64, id: u64, visit: impl Fn(usize, &str) -> bool + Sync) {
        let next = AtomicUsize::new(0);
        let work = || {
            let repo = self.commit.and_then(|_| Repo::discover(&self.root).ok());
            loop {
                let ix = next.fetch_add(1, Ordering::Relaxed);
                if ix >= self.files.len() || latest.load(Ordering::Relaxed) != id {
                    return;
                }
                if let Some(text) = self.text(ix, repo.as_ref())
                    && !visit(ix, &text)
                {
                    next.store(self.files.len(), Ordering::Relaxed);
                    return;
                }
            }
        };
        let threads = std::thread::available_parallelism()
            .map_or(4, usize::from)
            .min(self.files.len() / 16 + 1);
        std::thread::scope(|s| {
            for _ in 1..threads {
                s.spawn(work);
            }
            work();
        });
    }

    fn text(&self, ix: usize, repo: Option<&Repo>) -> Option<Cow<'_, str>> {
        let file = &self.files[ix];
        if file.text.get().is_none() && self.loaded.load(Ordering::Relaxed) >= MAX_MEMORY {
            return self.read(&file.rel, repo).map(Cow::Owned);
        }
        file.text
            .get_or_init(|| {
                let text = self.read(&file.rel, repo)?;
                self.loaded.fetch_add(text.len(), Ordering::Relaxed);
                Some(text)
            })
            .as_deref()
            .map(Cow::Borrowed)
    }

    fn read(&self, rel: &Path, repo: Option<&Repo>) -> Option<String> {
        let bytes = match self.commit {
            Some(commit) => repo?.bytes_at(commit, rel)?,
            None => {
                let path = self.root.join(rel);
                let meta = std::fs::metadata(&path).ok()?;
                if !meta.is_file() || meta.len() > MAX_FILE {
                    return None;
                }
                std::fs::read(path).ok()?
            }
        };
        if bytes.len() as u64 > MAX_FILE || bytes.contains(&0) {
            return None;
        }
        Some(
            String::from_utf8(bytes)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        )
    }
}

/// Splits `main.rs:120` into the file part and the line.
pub fn split_line(query: &str) -> (&str, Option<u32>) {
    match query.trim().rsplit_once(':') {
        Some((file, line)) if !file.is_empty() => match line.parse() {
            Ok(n) if n > 0 => (file, Some(n)),
            _ if line.is_empty() => (file, None),
            _ => (query, None),
        },
        _ => (query, None),
    }
}

/// Score of letters merely found in order.
const LOOSE: u32 = 100;

/// How well `word` matches a path (both lowercase); lower is better.
fn score(path: &str, word: &str) -> Option<u32> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.split('.').next().unwrap_or(name);
    if name == word {
        Some(0)
    } else if stem == word {
        Some(1)
    } else if name.starts_with(word) || (word.contains('/') && path.ends_with(word)) {
        Some(2)
    } else if name.contains(word) {
        Some(3)
    } else if path.contains(word) {
        Some(5)
    } else {
        // Letters in order within the name: `thpick` finds theme_picker.rs.
        let mut chars = name.chars();
        (word.chars().count() >= 3 && word.chars().all(|w| chars.any(|c| c == w))).then_some(LOOSE)
    }
}

/// Matches `query` literally, ignoring case, and with any amount of
/// whitespace where it has some: a pasted snippet is found however it is
/// indented.
fn pattern(query: &str) -> Option<Regex> {
    let query = query.trim();
    if query.chars().count() < 2 || query.len() > MAX_QUERY {
        return None;
    }
    let mut pattern = String::new();
    let mut rest = query;
    while !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        pattern.push_str(&regex::escape(&rest[..end]));
        rest = &rest[end..];
        let end = rest
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(rest.len());
        if end > 0 {
            let newline = rest[..end].contains('\n');
            pattern.push_str(if newline { r"\s+" } else { r"[ \t]+" });
            rest = &rest[end..];
        }
    }
    RegexBuilder::new(&pattern)
        .case_insensitive(true)
        .build()
        .ok()
}

fn is_name(query: &str) -> bool {
    query.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn hits_in(rel: &Path, text: &str, pattern: &Regex, name: bool) -> Vec<Hit> {
    let mut hits = Vec::new();
    let (mut line, mut counted) = (1u32, 0);
    // One hit per line, however often it matches.
    let mut line_end = 0;
    for m in pattern.find_iter(text) {
        if !hits.is_empty() && m.start() < line_end {
            continue;
        }
        let start = text[..m.start()].rfind('\n').map_or(0, |i| i + 1);
        line_end = text[m.start()..]
            .find('\n')
            .map_or(text.len(), |i| m.start() + i);
        line += newlines(&text[counted..start]);
        counted = start;
        let first = text[start..line_end].trim_end_matches('\r');
        let cols = m.start() - start..m.end().min(start + first.len()) - start;
        let (excerpt, mark) = excerpt(first, cols.clone());
        let last_start = text[..m.end()].rfind('\n').map_or(0, |i| i + 1);
        hits.push(Hit {
            file: rel.to_path_buf(),
            line,
            excerpt,
            mark,
            definition: name && defines(first, cols),
            target: Target {
                line,
                text: Some(normalize(first)),
                cols: Some((
                    normalize(&text[start..m.start()]).len(),
                    newlines(m.as_str()) as usize,
                    normalize(&text[last_start..m.end()]).len(),
                )),
            },
        });
        if hits.len() >= MAX_PER_FILE {
            break;
        }
    }
    hits
}

fn newlines(text: &str) -> u32 {
    text.bytes().filter(|b| *b == b'\n').count() as u32
}

/// Whether the name at `at` is what this line declares, e.g. `fn name(`.
fn defines(line: &str, at: Range<usize>) -> bool {
    const KEYWORDS: &[&str] = &[
        "fn",
        "def",
        "class",
        "function",
        "func",
        "struct",
        "enum",
        "trait",
        "interface",
        "type",
        "mod",
        "const",
        "static",
        "macro_rules!",
    ];
    let whole = !line[at.end..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
    let before = &line[..at.start];
    whole
        && before.ends_with(char::is_whitespace)
        && before
            .split_whitespace()
            .next_back()
            .is_some_and(|w| KEYWORDS.contains(&w))
}

/// The part of `line` around the match that fits a result row.
fn excerpt(line: &str, mark: Range<usize>) -> (String, Range<usize>) {
    const BEFORE: usize = 48;
    const LENGTH: usize = 180;
    let indent = line.len() - line.trim_start().len();
    let mut from = indent.min(mark.start);
    let mut cut = false;
    if mark.start - from > BEFORE {
        from = mark.start - BEFORE;
        while !line.is_char_boundary(from) {
            from += 1;
        }
        cut = true;
    }
    let mut to = line.len().min(from + LENGTH);
    while !line.is_char_boundary(to) {
        to -= 1;
    }
    let lead = if cut { "\u{2026}" } else { "" };
    // One byte for one byte, so the match stays where it is.
    let out = format!("{lead}{}", line[from..to].replace(['\t', '\r'], " "));
    let at = |i: usize| lead.len() + i.clamp(from, to) - from;
    (out, at(mark.start)..at(mark.end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn corpus(name: &str, files: &[(&str, &str)], changed: &[&str]) -> (PathBuf, Corpus) {
        let dir = std::env::temp_dir().join(format!("codelens-find-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (rel, text) in files {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let rels = files.iter().map(|(f, _)| PathBuf::from(f)).collect();
        let changed = changed.iter().map(PathBuf::from).collect();
        let corpus = Corpus::new(dir.clone(), None, rels, &changed);
        (dir, corpus)
    }

    fn places(c: &Corpus, query: &str) -> Vec<(String, u32)> {
        c.code(query, &AtomicU64::new(0), 0)
            .unwrap()
            .hits
            .into_iter()
            .map(|h| (h.file.to_string_lossy().replace('\\', "/"), h.line))
            .collect()
    }

    #[test]
    fn code_definitions_then_changed_files_first() {
        let (dir, c) = corpus(
            "order",
            &[
                ("a.rs", "x\nload_doc(); load_doc();\n"),
                ("b.rs", "\tLOAD_DOC\n"),
                ("z.rs", "\n\npub fn load_doc() {}\n"),
                ("data.bin", "load_doc\0"),
                ("Cargo.lock", "load_doc"),
            ],
            &["b.rs"],
        );
        let at = |f: &str, l| (f.to_string(), l);
        assert_eq!(
            places(&c, "load_doc"),
            [
                at("z.rs", 3),
                at("b.rs", 1),
                at("a.rs", 2),
                at("Cargo.lock", 1)
            ]
        );
        assert!(places(&c, "l").is_empty(), "one letter is too vague");
        assert!(
            c.code("load_doc", &AtomicU64::new(1), 0).is_none(),
            "a newer search cancels"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn snippets_match_whatever_the_indentation() {
        let (dir, c) = corpus(
            "snippet",
            &[("a.rs", "one\r\n\tif a {\r\n\t\tgo(b);\r\n\t}\r\n")],
            &[],
        );
        let hits = c
            .code("if a {\n    go(b);\n", &AtomicU64::new(0), 0)
            .unwrap()
            .hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].excerpt, "if a {");
        assert_eq!(hits[0].line, 2);
        let tab = normalize("\t").len();
        assert_eq!(hits[0].target.cols, Some((tab, 1, 2 * tab + 6)));
        assert!(
            places(&c, "a { go").is_empty(),
            "one line stays on one line"
        );
        assert!(places(&c, "go(.)").is_empty(), "not a pattern");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn file_names() {
        let (dir, c) = corpus(
            "names",
            &[
                ("src/workspace/ui.rs", ""),
                ("src/workspace.rs", ""),
                ("src/workspace/theme_picker.rs", ""),
                ("src/theme.rs", ""),
            ],
            &[],
        );
        let top = |q: &str| {
            c.files(q)
                .first()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        };
        assert_eq!(top("workspace").as_deref(), Some("src/workspace.rs"));
        assert_eq!(top("Theme.rs").as_deref(), Some("src/theme.rs"));
        assert_eq!(top("workspace/ui").as_deref(), Some("src/workspace/ui.rs"));
        assert_eq!(top("work pick"), top("thpick"));
        assert_eq!(top("nothing"), None);
        assert_eq!(split_line("ui.rs:12"), ("ui.rs", Some(12)));
        assert_eq!(split_line("a::b"), ("a::b", None));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pull_request_is_searched_as_committed() {
        let (dir, _) = corpus("commit", &[("src/a.rs", "one\nneedle\n")], &[]);
        let repo = git2::Repository::init(&dir).unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("src/a.rs")).unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let who = git2::Signature::now("t", "t@example.com").unwrap();
        let commit = repo.commit(None, &who, &who, "m", &tree, &[]).unwrap();
        fs::write(dir.join("src/a.rs"), "changed on disk\n").unwrap();
        let c = Corpus::new(dir.clone(), Some(commit), Vec::new(), &HashSet::new());
        assert_eq!(places(&c, "needle"), [("src/a.rs".to_string(), 2)]);
        assert!(places(&c, "on disk").is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    /// CODELENS_BENCH=<folder> cargo test --release bench_find -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench_find() {
        let root = PathBuf::from(std::env::var("CODELENS_BENCH").unwrap());
        let timed = |what: &str, run: &mut dyn FnMut() -> usize| {
            let start = std::time::Instant::now();
            let n = run();
            println!("{what}: {n} in {:?}", start.elapsed());
        };
        let nodes = crate::tree::FileTree::scan(&root, &[]).nodes;
        let files = nodes.into_iter().filter(|n| !n.is_dir).map(|n| n.path);
        let c = Corpus::new(root, None, files.collect(), &HashSet::new());
        println!("{} files", c.files.len());
        let code = |q: &str| c.code(q, &AtomicU64::new(0), 0).unwrap().hits.len();
        timed("first search", &mut || code("no such text anywhere"));
        println!("{} MB", c.loaded.load(Ordering::Relaxed) >> 20);
        timed("no match", &mut || code("no such text anywhere"));
        timed("name", &mut || code("workspace"));
        timed("common", &mut || code("re"));
        timed("files", &mut || c.files("main").len());
    }

    #[test]
    fn long_lines_are_cut_around_the_match() {
        let line = format!("{}é needle {}", "x".repeat(300), "y".repeat(300));
        let at = line.find("needle").unwrap();
        let (text, mark) = excerpt(&line, at..at + 6);
        assert_eq!(&text[mark], "needle");
        assert!(text.chars().count() < 200);
    }
}
