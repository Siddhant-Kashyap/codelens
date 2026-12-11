//! GitHub pull requests: listing them with the GitHub CLI (`gh`) when it is
//! installed, and fetching one with plain git so its diff can be shown like
//! GitHub's: the PR's head commit against where it branched off its base.
//!
//! Fetched commits are kept under `refs/codelens/pr/`; your branches, index
//! and working copy are never touched.

use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Context as _, Result, bail};
use git2::Oid;
use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PullRequest {
    pub number: u32,
    pub title: String,
    pub author: String,
    /// Branch the PR comes from.
    pub head_ref: String,
    /// Branch it would merge into.
    pub base_ref: String,
    pub draft: bool,
    /// Merge commit, for a PR already merged.
    pub merge_commit: Option<String>,
}

/// A pull request fetched and ready to diff.
#[derive(Clone, Debug)]
pub struct Fetched {
    pub pr: PullRequest,
    /// Where the PR branched off its base.
    pub base: Oid,
    pub head: Oid,
}

#[derive(Deserialize)]
struct GhPr {
    number: u32,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author: Option<GhAuthor>,
    #[serde(default, rename = "headRefName")]
    head_ref: String,
    #[serde(default, rename = "baseRefName")]
    base_ref: String,
    #[serde(default, rename = "isDraft")]
    draft: bool,
    #[serde(default, rename = "mergeCommit")]
    merge_commit: Option<GhCommit>,
}

#[derive(Deserialize)]
struct GhAuthor {
    #[serde(default)]
    login: String,
}

#[derive(Deserialize)]
struct GhCommit {
    #[serde(default)]
    oid: String,
}

impl From<GhPr> for PullRequest {
    fn from(p: GhPr) -> Self {
        PullRequest {
            number: p.number,
            title: p.title,
            author: p
                .author
                .map(|a| a.login.trim_start_matches("app/").to_string())
                .unwrap_or_default(),
            head_ref: p.head_ref,
            base_ref: p.base_ref,
            draft: p.draft,
            merge_commit: p.merge_commit.map(|c| c.oid).filter(|o| !o.is_empty()),
        }
    }
}

const FIELDS: &str = "number,title,author,headRefName,baseRefName,isDraft";

/// Open pull requests, newest first. Needs `gh`, signed in.
pub fn list(root: &Path) -> Result<Vec<PullRequest>> {
    let out = gh(
        root,
        &[
            "pr", "list", "--state", "open", "--limit", "100", "--json", FIELDS,
        ],
    )?;
    parse_list(&out)
}

fn parse_list(json: &str) -> Result<Vec<PullRequest>> {
    let prs: Vec<GhPr> = serde_json::from_str(json).context("unexpected output from gh")?;
    Ok(prs.into_iter().map(PullRequest::from).collect())
}

/// Details of one pull request, from `gh` if it is available.
fn view(root: &Path, number: u32) -> Option<PullRequest> {
    let fields = format!("{FIELDS},mergeCommit");
    let out = gh(
        root,
        &["pr", "view", &number.to_string(), "--json", &fields],
    )
    .ok()?;
    serde_json::from_str::<GhPr>(&out).ok().map(Into::into)
}

/// Fetches pull request `number` from GitHub (blocking).
pub fn fetch(root: &Path, number: u32) -> Result<Fetched> {
    let repo = git2::Repository::discover(root)?;
    let remote = remote_name(&repo).context("this repository has no remote to fetch from")?;
    let pr = view(root, number).unwrap_or_else(|| PullRequest {
        number,
        title: format!("Pull request #{number}"),
        ..PullRequest::default()
    });
    let base_ref = if pr.base_ref.is_empty() {
        default_branch(&repo, &remote).context("could not tell which branch the PR targets")?
    } else {
        pr.base_ref.clone()
    };
    let head_local = format!("refs/codelens/pr/{number}");
    let base_local = format!("refs/codelens/pr/{number}-base");
    git(
        root,
        &[
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            &remote,
            &format!("+refs/pull/{number}/head:{head_local}"),
            &format!("+refs/heads/{base_ref}:{base_local}"),
        ],
    )
    .map_err(|err| {
        let text = format!("{err:#}");
        if text.contains("couldn't find remote ref refs/pull") {
            anyhow::anyhow!("Pull request #{number} was not found on {remote}")
        } else {
            err
        }
    })?;
    let head = repo.refname_to_id(&head_local)?;
    let base_tip = repo.refname_to_id(&base_local)?;
    let merge = pr
        .merge_commit
        .as_deref()
        .and_then(|m| Oid::from_str(m).ok());
    let base = crate::git::Repo::discover(root)?.pr_base(base_tip, head, merge)?;
    let pr = PullRequest { base_ref, ..pr };
    Ok(Fetched { pr, base, head })
}

/// The remote pull requests live on: `upstream` for a fork, else `origin`,
/// else the only one there is.
fn remote_name(repo: &git2::Repository) -> Option<String> {
    let remotes = repo.remotes().ok()?;
    let names: Vec<&str> = remotes.iter().flatten().flatten().collect();
    ["upstream", "origin"]
        .into_iter()
        .find(|n| names.contains(n))
        .or(names.first().copied())
        .map(str::to_owned)
}

/// The remote's default branch, as last fetched, or `main` / `master`.
fn default_branch(repo: &git2::Repository, remote: &str) -> Option<String> {
    let head = format!("refs/remotes/{remote}/HEAD");
    if let Ok(r) = repo.find_reference(&head)
        && let Some(target) = r.symbolic_target().ok().flatten()
    {
        let prefix = format!("refs/remotes/{remote}/");
        return target.strip_prefix(&prefix).map(str::to_owned);
    }
    ["main", "master"]
        .into_iter()
        .find(|b| {
            repo.find_reference(&format!("refs/remotes/{remote}/{b}"))
                .is_ok()
        })
        .map(str::to_owned)
}

fn gh(root: &Path, args: &[&str]) -> Result<String> {
    let out = command("gh", root, args).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            anyhow::anyhow!(
                "The GitHub CLI (gh) is not installed. Install it to list pull requests, or type a PR number."
            )
        } else {
            anyhow::anyhow!("could not run gh: {err}")
        }
    })?;
    if !out.status.success() {
        let all = String::from_utf8_lossy(&out.stderr);
        if all.contains("gh auth login") || all.contains("GH_TOKEN") {
            bail!("Not signed in to GitHub. Run `gh auth login`, or type a PR number.");
        }
        bail!("gh failed: {}", last_line(&out));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn git(root: &Path, args: &[&str]) -> Result<()> {
    let out = command("git", root, args).context("could not run git")?;
    if !out.status.success() {
        bail!("git fetch failed: {}", last_line(&out));
    }
    Ok(())
}

fn command(program: &str, root: &Path, args: &[&str]) -> std::io::Result<Output> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(root)
        // Never wait on a password prompt nobody can see.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output()
}

fn last_line(out: &Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    err.trim()
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("unknown error")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gh_list() {
        let json = r#"[{"author":{"login":"app/dependabot","is_bot":true},"baseRefName":"master","headRefName":"deps","isDraft":true,"number":5,"title":"Bump x"}]"#;
        let prs = parse_list(json).unwrap();
        assert_eq!(
            prs,
            vec![PullRequest {
                number: 5,
                title: "Bump x".into(),
                author: "dependabot".into(),
                head_ref: "deps".into(),
                base_ref: "master".into(),
                draft: true,
                merge_commit: None,
            }]
        );
    }

    /// A PR branch fetched from a "GitHub" remote (a local bare repo with a
    /// `refs/pull/1/head` ref) diffs against where it branched off.
    #[test]
    fn fetches_a_pull_request() {
        let base = std::env::temp_dir().join(format!("codelens-pr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (origin, work) = (base.join("origin.git"), base.join("work"));
        std::fs::create_dir_all(&work).unwrap();
        let run = |dir: &Path, args: &[&str]| {
            let ok = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(ok.status.success(), "{args:?}: {}", last_line(&ok));
        };
        run(&base, &["init", "-q", "--bare", "origin.git"]);
        run(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("a.txt"), "one\n").unwrap();
        run(&work, &["add", "."]);
        run(&work, &["commit", "-qm", "base"]);
        run(&work, &["checkout", "-qb", "feature"]);
        std::fs::write(work.join("a.txt"), "one\ntwo\n").unwrap();
        run(&work, &["commit", "-qam", "feature"]);
        run(&work, &["checkout", "-q", "main"]);
        std::fs::write(work.join("b.txt"), "later\n").unwrap();
        run(&work, &["add", "."]);
        run(&work, &["commit", "-qm", "main moves on"]);
        run(
            &work,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        run(
            &work,
            &["push", "-q", "origin", "main", "feature:refs/pull/1/head"],
        );

        let fetched = fetch(&work, 1).unwrap();
        let repo = crate::git::Repo::discover(&work).unwrap();
        let baseline = crate::git::Baseline::Pr {
            base: fetched.base,
            head: fetched.head,
        };
        let changes = repo.changes_since(baseline).unwrap();
        // Only the PR's own change, not main's later b.txt.
        let paths: Vec<_> = changes.iter().map(|c| c.path.clone()).collect();
        assert_eq!(paths, vec![std::path::PathBuf::from("a.txt")]);
        assert_eq!(
            repo.bytes_at(fetched.head, Path::new("a.txt")).unwrap(),
            b"one\ntwo\n"
        );
        assert_eq!(
            repo.content_at(baseline, Path::new("a.txt")).as_deref(),
            Some("one\n")
        );
        let err = fetch(&work, 9).unwrap_err().to_string();
        assert!(err.contains("#9 was not found"), "{err}");
        let _ = std::fs::remove_dir_all(&base);
    }
}
