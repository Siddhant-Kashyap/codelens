//! Reading the repository: which files changed, and their content at HEAD.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use git2::{Repository, Status, StatusOptions};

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
                out.push(Change { path: PathBuf::from(p), kind });
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// File content at HEAD, or `None` if the file is new or binary.
    pub fn head_content(&self, rel: &Path) -> Option<String> {
        let tree = self.repo.head().ok()?.peel_to_tree().ok()?;
        let entry = tree.get_path(rel).ok()?;
        let blob = self.repo.find_blob(entry.id()).ok()?;
        if blob.is_binary() {
            return None;
        }
        String::from_utf8(blob.content().to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        fs::remove_dir_all(&dir).unwrap();
    }
}
