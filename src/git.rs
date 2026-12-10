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
            Baseline::Snapshot(commit) => self.changes_since_snapshot(commit),
        }
    }

    /// File content at `baseline`; `None` if absent there or binary.
    pub fn content_at(&self, baseline: Baseline, rel: &Path) -> Option<String> {
        let tree = match baseline {
            Baseline::Head => self.repo.head().ok()?.peel_to_tree().ok()?,
            Baseline::Snapshot(commit) => self.repo.find_commit(commit).ok()?.tree().ok()?,
        };
        let entry = tree.get_path(rel).ok()?;
        let blob = self.repo.find_blob(entry.id()).ok()?;
        if blob.is_binary() {
            return None;
        }
        String::from_utf8(blob.content().to_vec()).ok()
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
        let tree = self.repo.find_tree(self.worktree_tree()?)?;
        let sig = Signature::now("codelens", "codelens@localhost")?;
        let commit = self.repo.commit(None, &sig, &sig, message, &tree, &[])?;
        self.repo
            .reference("refs/codelens/turn", commit, true, "codelens turn snapshot")?;
        Ok(commit)
    }

    fn changes_since_snapshot(&self, commit: Oid) -> Result<Vec<Change>> {
        let old = self.repo.find_commit(commit)?.tree()?;
        let new = self.repo.find_tree(self.worktree_tree()?)?;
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
