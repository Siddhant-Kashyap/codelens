//! Reading the repository: which files changed against a baseline (HEAD or
//! an agent-turn snapshot), and file contents at that baseline.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use git2::{Delta, DiffOptions, IndexAddOption, Oid, Repository, Signature, Status, StatusOptions};

/// What changes are measured against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Baseline {
    /// The last commit: all uncommitted work.
    Head,
    /// A snapshot commit taken when the agent's current turn began.
    Snapshot(Oid),
    /// A pull request: `base` (where it branched off) against the commit
    /// `head`, not the working copy.
    Pr { base: Oid, head: Oid },
}

impl Baseline {
    /// The commit shown as the new side, when it is not the working copy.
    pub fn head_commit(self) -> Option<Oid> {
        match self {
            Baseline::Pr { head, .. } => Some(head),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
}

impl ChangeKind {
    pub fn letter(self) -> &'static str {
        match self {
            ChangeKind::Added => "A",
            ChangeKind::Modified => "M",
            ChangeKind::Deleted => "D",
            ChangeKind::Renamed => "R",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Change {
    /// Path relative to the repository root.
    pub path: PathBuf,
    pub kind: ChangeKind,
    /// Lines added and removed, once computed.
    pub stats: Option<(usize, usize)>,
}

/// Machine-generated files (lockfiles and the like): listed last, collapsed.
pub fn is_generated(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.ends_with(".lock")
        || name.ends_with("-lock.json")
        || name.ends_with("-lock.yaml")
        || name.ends_with(".min.js")
        || name.ends_with(".min.css")
        || name.ends_with(".snap")
        || matches!(name, "go.sum" | "pnpm-lock.yaml" | "npm-shrinkwrap.json")
}

pub struct Repo {
    repo: Repository,
    root: PathBuf,
}

impl Repo {
    pub fn discover(path: &Path) -> Result<Repo> {
        let repo = Repository::discover(path)
            .with_context(|| format!("{} is not inside a git repository", path.display()))?;
        let root = repo
            .workdir()
            .context("bare repositories are not supported")?
            .to_path_buf();
        Ok(Repo { repo, root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The `.git` directory.
    pub fn git_dir(&self) -> &Path {
        self.repo.path()
    }

    /// Changes against `baseline`.
    pub fn changes_since(&self, baseline: Baseline) -> Result<Vec<Change>> {
        match baseline {
            Baseline::Head => self.changes(),
            Baseline::Snapshot(commit) => {
                let new = self.worktree_tree()?;
                self.diff_trees(self.repo.find_commit(commit)?.tree_id(), new)
            }
            Baseline::Pr { base, head } => self.diff_trees(
                self.repo.find_commit(base)?.tree_id(),
                self.repo.find_commit(head)?.tree_id(),
            ),
        }
    }

    /// File content at `baseline`; `None` if absent there or binary.
    pub fn content_at(&self, baseline: Baseline, rel: &Path) -> Option<String> {
        let tree = match baseline {
            Baseline::Head => self.repo.head().ok()?.peel_to_tree().ok()?,
            Baseline::Snapshot(commit) | Baseline::Pr { base: commit, .. } => {
                self.repo.find_commit(commit).ok()?.tree().ok()?
            }
        };
        let entry = tree.get_path(rel).ok()?;
        let blob = self.repo.find_blob(entry.id()).ok()?;
        if blob.is_binary() {
            return None;
        }
        String::from_utf8(blob.content().to_vec()).ok()
    }

    /// Raw bytes of `rel` in a commit; `None` if the commit lacks it.
    pub fn bytes_at(&self, commit: Oid, rel: &Path) -> Option<Vec<u8>> {
        let tree = self.repo.find_commit(commit).ok()?.tree().ok()?;
        let entry = tree.get_path(rel).ok()?;
        Some(self.repo.find_blob(entry.id()).ok()?.content().to_vec())
    }

    /// Every file in `commit`, relative to the root.
    pub fn files_at(&self, commit: Oid) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let tree = self.repo.find_commit(commit).and_then(|c| c.tree());
        if let Ok(tree) = tree {
            let _ = tree.walk(git2::TreeWalkMode::PreOrder, |dir, entry| {
                if entry.kind() == Some(git2::ObjectType::Blob)
                    && let Ok(name) = entry.name()
                {
                    files.push(PathBuf::from(format!("{dir}{name}")));
                }
                git2::TreeWalkResult::Ok
            });
        }
        files
    }

    /// Where a pull request branched off `base`: the commit GitHub diffs
    /// against. For a PR already merged with a merge commit, the branch is
    /// part of `base`, so look from the merge commit's first parent instead.
    pub fn pr_base(&self, base: Oid, head: Oid, merge_commit: Option<Oid>) -> Result<Oid> {
        let fork = self.repo.merge_base(base, head)?;
        if fork != head {
            return Ok(fork);
        }
        let merge = merge_commit.or_else(|| self.merge_of(base, head));
        if let Some(merge) = merge
            && let Ok(parent) = self.repo.find_commit(merge).and_then(|c| c.parent_id(0))
            && let Ok(fork) = self.repo.merge_base(parent, head)
        {
            return Ok(fork);
        }
        Ok(fork)
    }

    /// The merge commit on `base`'s first-parent line that brought `head`
    /// in, if any (looking back at most 5000 commits).
    fn merge_of(&self, base: Oid, head: Oid) -> Option<Oid> {
        let mut found = None;
        let mut at = self.repo.find_commit(base).ok()?;
        for _ in 0..5000 {
            let first = at.parent(0).ok()?;
            let contains =
                |c: Oid| c == head || self.repo.graph_descendant_of(c, head).unwrap_or(false);
            if !contains(first.id()) {
                // `head` arrives here, through another parent.
                if at.parent_count() > 1 {
                    found = Some(at.id());
                }
                break;
            }
            at = first;
        }
        found
    }

    /// Records the whole working tree (tracked and untracked files, honoring
    /// .gitignore) as a tree object. The on-disk index is left untouched.
    pub fn worktree_tree(&self) -> Result<Oid> {
        let mut index = self.repo.index()?;
        index.add_all(["*"].iter(), IndexAddOption::DEFAULT, None)?;
        index.update_all(["*"].iter(), None)?;
        let tree = index.write_tree()?;
        // Drop the in-memory changes; never call index.write().
        index.read(true)?;
        Ok(tree)
    }

    /// Commits the current working tree as a parentless snapshot and pins it
    /// under `refs/codelens/turn` so git keeps it.
    pub fn snapshot(&self, message: &str) -> Result<Oid> {
        let commit = self.snapshot_as("refs/codelens/turn", message)?;
        Ok(commit)
    }

    /// Commits the working tree (without touching the index) and points
    /// `reference` at it, which keeps it from being garbage-collected.
    pub fn snapshot_as(&self, reference: &str, message: &str) -> Result<Oid> {
        let tree = self.repo.find_tree(self.worktree_tree()?)?;
        let sig = Signature::now("codelens", "codelens@localhost")?;
        let commit = self.repo.commit(None, &sig, &sig, message, &tree, &[])?;
        self.repo.reference(reference, commit, true, message)?;
        Ok(commit)
    }

    /// Points `reference` at an existing commit.
    pub fn pin(&self, reference: &str, commit: Oid) -> Result<()> {
        self.repo.reference(reference, commit, true, "codelens")?;
        Ok(())
    }

    /// The commit a reference points at.
    pub fn ref_target(&self, reference: &str) -> Option<Oid> {
        self.repo.find_reference(reference).ok()?.target()
    }

    /// The tree a snapshot commit recorded.
    pub fn commit_tree(&self, commit: Oid) -> Option<Oid> {
        Some(self.repo.find_commit(commit).ok()?.tree_id())
    }

    fn diff_trees(&self, old: Oid, new: Oid) -> Result<Vec<Change>> {
        let old = self.repo.find_tree(old)?;
        let new = self.repo.find_tree(new)?;
        let mut opts = DiffOptions::new();
        let diff = self
            .repo
            .diff_tree_to_tree(Some(&old), Some(&new), Some(&mut opts))?;
        let mut out = Vec::new();
        for delta in diff.deltas() {
            let kind = match delta.status() {
                Delta::Added | Delta::Untracked | Delta::Copied => ChangeKind::Added,
                Delta::Deleted => ChangeKind::Deleted,
                Delta::Renamed => ChangeKind::Renamed,
                Delta::Modified | Delta::Typechange => ChangeKind::Modified,
                _ => continue,
            };
            let file = if kind == ChangeKind::Deleted {
                delta.old_file()
            } else {
                delta.new_file()
            };
            if let Some(p) = file.path() {
                out.push(Change {
                    path: p.to_path_buf(),
                    kind,
                    stats: None,
                });
            }
        }
        sort_changes(&mut out);
        Ok(out)
    }

    pub fn branch(&self) -> Option<String> {
        let head = self.repo.head().ok()?;
        head.shorthand().ok().map(str::to_owned)
    }

    /// Uncommitted changes (staged + unstaged + untracked) relative to HEAD.
    pub fn changes(&self) -> Result<Vec<Change>> {
        let mut opts = StatusOptions::new();
        opts.include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(false)
            .renames_head_to_index(true);
        let statuses = self.repo.statuses(Some(&mut opts))?;
        let mut out = Vec::new();
        for entry in statuses.iter() {
            let s = entry.status();
            let kind = if s.intersects(Status::WT_NEW | Status::INDEX_NEW) {
                ChangeKind::Added
            } else if s.intersects(Status::WT_DELETED | Status::INDEX_DELETED) {
                ChangeKind::Deleted
            } else if s.intersects(Status::WT_RENAMED | Status::INDEX_RENAMED) {
                ChangeKind::Renamed
            } else if s.intersects(
                Status::WT_MODIFIED
                    | Status::INDEX_MODIFIED
                    | Status::WT_TYPECHANGE
                    | Status::INDEX_TYPECHANGE,
            ) {
                ChangeKind::Modified
            } else {
                continue;
            };
            if let Ok(p) = entry.path() {
                out.push(Change {
                    path: PathBuf::from(p),
                    kind,
                    stats: None,
                });
            }
        }
        sort_changes(&mut out);
        Ok(out)
    }

    #[cfg(test)]
    /// File content at HEAD, or `None` if the file is new or binary.
    pub fn head_content(&self, rel: &Path) -> Option<String> {
        self.content_at(Baseline::Head, rel)
    }
}

/// Who last changed a line, and in which commit.
#[derive(Clone, Debug, PartialEq)]
pub struct BlameLine {
    /// Short commit id; empty for uncommitted lines.
    pub commit: String,
    /// Author, then any `Co-authored-by:` names from the message.
    pub authors: Vec<String>,
    /// Commit time, seconds since the epoch.
    pub time: i64,
    /// First line of the commit message.
    pub summary: String,
}

impl BlameLine {
    pub fn uncommitted(&self) -> bool {
        self.commit.is_empty()
    }
}

/// Blame for both sides of a diff: the working copy (`new`, by new line
/// number) and the last commit (`old`, by old line number).
#[derive(Clone, Debug, Default)]
pub struct FileBlame {
    pub new: Vec<BlameLine>,
    pub old: Vec<BlameLine>,
}

impl FileBlame {
    /// `line` is 1-based.
    pub fn line(&self, new_side: bool, line: u32) -> Option<&BlameLine> {
        let lines = if new_side { &self.new } else { &self.old };
        lines.get((line as usize).checked_sub(1)?)
    }
}

impl Repo {
    /// Blames `rel` at HEAD and in the working copy, or for a pull request
    /// at its base and head commits. Lines of a file that isn't committed at
    /// all count as uncommitted.
    pub fn blame(&self, rel: &Path, baseline: Baseline) -> FileBlame {
        if let Baseline::Pr { base, head } = baseline {
            return FileBlame {
                new: self.blame_at(rel, head),
                old: self.blame_at(rel, base),
            };
        }
        let current = std::fs::read(self.root.join(rel)).unwrap_or_default();
        let Ok(head) = self.repo.blame_file(rel, None) else {
            let n = current.split(|&b| b == b'\n').count();
            return FileBlame {
                new: vec![uncommitted(); n],
                old: Vec::new(),
            };
        };
        let mut commits = std::collections::HashMap::new();
        let mut collect = |blame: &git2::Blame, lines: usize| -> Vec<BlameLine> {
            (1..=lines)
                .map(|n| {
                    let Some(hunk) = blame.get_line(n) else {
                        return uncommitted();
                    };
                    let id = hunk.final_commit_id();
                    if id.is_zero() {
                        return uncommitted();
                    }
                    commits
                        .entry(id)
                        .or_insert_with(|| self.describe(id).unwrap_or_else(uncommitted))
                        .clone()
                })
                .collect()
        };
        let head_lines = self
            .content_at(Baseline::Head, rel)
            .map_or(0, |t| t.lines().count());
        let old = collect(&head, head_lines);
        let new_lines = String::from_utf8_lossy(&current).lines().count();
        let new = match head.blame_buffer(&current) {
            Ok(work) => collect(&work, new_lines),
            Err(_) => vec![uncommitted(); new_lines],
        };
        FileBlame { new, old }
    }

    /// Blame of `rel` as it is in `commit`.
    fn blame_at(&self, rel: &Path, commit: Oid) -> Vec<BlameLine> {
        let mut opts = git2::BlameOptions::new();
        opts.newest_commit(commit);
        let Ok(blame) = self.repo.blame_file(rel, Some(&mut opts)) else {
            return Vec::new();
        };
        let lines = self
            .bytes_at(commit, rel)
            .map_or(0, |b| String::from_utf8_lossy(&b).lines().count());
        let mut commits = std::collections::HashMap::new();
        (1..=lines)
            .map(|n| {
                let Some(id) = blame.get_line(n).map(|h| h.final_commit_id()) else {
                    return uncommitted();
                };
                commits
                    .entry(id)
                    .or_insert_with(|| self.describe(id).unwrap_or_else(uncommitted))
                    .clone()
            })
            .collect()
    }

    fn describe(&self, id: Oid) -> Option<BlameLine> {
        let commit = self.repo.find_commit(id).ok()?;
        let mut authors = vec![commit.author().name().unwrap_or("unknown").to_string()];
        let message = commit.message().unwrap_or("");
        for line in message.lines() {
            let line = line.trim();
            let Some(rest) = line
                .strip_prefix("Co-authored-by:")
                .or_else(|| line.strip_prefix("Co-Authored-By:"))
            else {
                continue;
            };
            let name = rest.split('<').next().unwrap_or("").trim().to_string();
            if !name.is_empty() && !authors.contains(&name) {
                authors.push(name);
            }
        }
        Some(BlameLine {
            commit: id.to_string()[..7].to_string(),
            authors,
            time: commit.time().seconds(),
            summary: commit.summary().unwrap_or(None).unwrap_or("").to_string(),
        })
    }
}

fn uncommitted() -> BlameLine {
    BlameLine {
        commit: String::new(),
        authors: Vec::new(),
        time: 0,
        summary: String::new(),
    }
}

/// Hand-written code first; generated files last.
fn sort_changes(changes: &mut [Change]) {
    changes.sort_by(|a, b| (is_generated(&a.path), &a.path).cmp(&(is_generated(&b.path), &b.path)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_files() {
        for p in [
            "backend/package-lock.json",
            "Cargo.lock",
            "yarn.lock",
            "go.sum",
            "a.min.js",
        ] {
            assert!(is_generated(Path::new(p)), "{p}");
        }
        for p in ["package.json", "src/lock.rs", "locker.ts"] {
            assert!(!is_generated(Path::new(p)), "{p}");
        }
    }
    use std::fs;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?} failed");
    }

    #[test]
    fn blames_lines_with_co_authors() {
        let dir = std::env::temp_dir().join(format!("codelens-blame-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        git(&dir, &["add", "."]);
        git(
            &dir,
            &["commit", "-qm", "First\n\nCo-authored-by: Ada <ada@x>"],
        );
        fs::write(dir.join("a.txt"), "one\nTWO\nthree\n").unwrap();

        let repo = Repo::discover(&dir).unwrap();
        let blame = repo.blame(Path::new("a.txt"), Baseline::Head);
        let first = blame.line(true, 1).unwrap();
        assert_eq!(first.summary, "First");
        assert_eq!(first.authors, ["t", "Ada"]);
        assert_eq!(first.commit.len(), 7);
        assert!(blame.line(true, 2).unwrap().uncommitted());
        assert!(blame.line(true, 3).unwrap().uncommitted());
        // The old side is the committed file.
        assert_eq!(blame.line(false, 2).unwrap().summary, "First");
        assert!(blame.line(true, 4).is_none());

        fs::write(dir.join("new.txt"), "x\n").unwrap();
        assert!(
            repo.blame(Path::new("new.txt"), Baseline::Head)
                .line(true, 1)
                .unwrap()
                .uncommitted()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_changes_and_reads_head() {
        let dir = std::env::temp_dir().join(format!("codelens-git-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap();
        fs::write(dir.join("b.rs"), "fn b() {}\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-qm", "init"]);

        fs::write(dir.join("a.rs"), "fn a() { 1 }\n").unwrap();
        fs::remove_file(dir.join("b.rs")).unwrap();
        fs::write(dir.join("c.rs"), "fn c() {}\n").unwrap();

        let repo = Repo::discover(&dir).unwrap();
        let changes = repo.changes().unwrap();
        let summary: Vec<_> = changes
            .iter()
            .map(|c| (c.path.to_str().unwrap().to_owned(), c.kind))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("a.rs".into(), ChangeKind::Modified),
                ("b.rs".into(), ChangeKind::Deleted),
                ("c.rs".into(), ChangeKind::Added),
            ]
        );
        assert_eq!(repo.head_content(Path::new("a.rs")).unwrap(), "fn a() {}\n");
        assert!(repo.head_content(Path::new("c.rs")).is_none());

        // A turn snapshot captures everything, including untracked files;
        // only edits made after it count as changes.
        let index_before = fs::read(dir.join(".git/index")).unwrap();
        let snap = repo.snapshot("turn").unwrap();
        assert_eq!(
            fs::read(dir.join(".git/index")).unwrap(),
            index_before,
            "index untouched"
        );
        assert!(
            repo.changes_since(Baseline::Snapshot(snap))
                .unwrap()
                .is_empty()
        );
        fs::write(dir.join("c.rs"), "fn c() { 2 }\n").unwrap();
        fs::write(dir.join("d.rs"), "fn d() {}\n").unwrap();
        let repo = Repo::discover(&dir).unwrap();
        let since: Vec<_> = repo
            .changes_since(Baseline::Snapshot(snap))
            .unwrap()
            .into_iter()
            .map(|c| (c.path.to_str().unwrap().to_owned(), c.kind))
            .collect();
        assert_eq!(
            since,
            vec![
                ("c.rs".into(), ChangeKind::Modified),
                ("d.rs".into(), ChangeKind::Added)
            ]
        );
        assert_eq!(
            repo.content_at(Baseline::Snapshot(snap), Path::new("c.rs"))
                .unwrap(),
            "fn c() {}\n"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
