//! Agent integration through Claude Code hooks. No API calls: the running
//! agent tells codelens what it is doing.
//!
//! `codelens hook` is registered for three hook events and reads the hook's
//! JSON from stdin:
//!
//! * `UserPromptSubmit`: a turn starts. Snapshot the working tree so the
//!   viewer can show *only this turn's* edits, and remember the prompt.
//! * `PostToolUse` (Edit/Write/MultiEdit/NotebookEdit): record which file was
//!   edited and *why*: the agent's most recent explanation in the transcript.
//! * `Stop`: the turn is over.
//!
//! State lives in `.git/codelens/`, never in the working tree. A hook must
//! never break the agent, so every failure is swallowed (and logged).

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::git::Repo;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Turn {
    /// Snapshot commit id taken when the turn started.
    pub commit: String,
    pub prompt: String,
    pub started: u64,
    pub ended: Option<u64>,
}

impl Turn {
    pub fn is_running(&self) -> bool {
        self.ended.is_none()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EditNote {
    /// Path relative to the repository root.
    pub file: PathBuf,
    /// The agent's explanation around the time of the edit.
    pub reason: String,
    pub tool: String,
    /// Start of the inserted text, used to place the note in the file.
    pub anchor: String,
    pub ts: u64,
}

fn state_dir(git_dir: &Path) -> PathBuf {
    git_dir.join("codelens")
}

pub fn read_turn(git_dir: &Path) -> Option<Turn> {
    let text = fs::read_to_string(state_dir(git_dir).join("turn.json")).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn read_edits(git_dir: &Path) -> Vec<EditNote> {
    fs::read_to_string(state_dir(git_dir).join("edits.jsonl"))
        .map(|text| {
            text.lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Entry point for `codelens hook`. Always succeeds from the agent's view.
pub fn run_hook() {
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    let Ok(event) = serde_json::from_str::<Value>(&input) else {
        return;
    };
    let cwd = event["cwd"].as_str().map(PathBuf::from);
    let Some(repo) = cwd.as_deref().and_then(|c| Repo::discover(c).ok()) else {
        return;
    };
    if let Err(err) = handle(&repo, &event) {
        let log = state_dir(repo.git_dir()).join("hook.log");
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log) {
            let _ = writeln!(f, "{}: {err:#}", now());
        }
    }
}

fn handle(repo: &Repo, event: &Value) -> Result<()> {
    let dir = state_dir(repo.git_dir());
    fs::create_dir_all(&dir)?;
    match event["hook_event_name"].as_str().unwrap_or("") {
        "UserPromptSubmit" => {
            let commit = repo.snapshot("codelens: turn start")?;
            let turn = Turn {
                commit: commit.to_string(),
                prompt: event["prompt"].as_str().unwrap_or("").trim().to_owned(),
                started: now(),
                ended: None,
            };
            write_atomic(&dir.join("turn.json"), &serde_json::to_vec_pretty(&turn)?)?;
            write_atomic(&dir.join("edits.jsonl"), b"")?;
        }
        "PostToolUse" => {
            let tool = event["tool_name"].as_str().unwrap_or("");
            if !matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") {
                return Ok(());
            }
            let input = &event["tool_input"];
            let Some(file) = input["file_path"]
                .as_str()
                .or(input["notebook_path"].as_str())
            else {
                return Ok(());
            };
            // Compare normalized paths: on Windows Claude Code sends `C:\\...`
            // while libgit2 reports `C:/...`.
            let file = crate::paths::normalize(Path::new(file));
            let root = crate::paths::normalize(repo.root());
            let rel = file.strip_prefix(&root).unwrap_or(&file).to_path_buf();
            let anchor = match tool {
                "Edit" => input["new_string"].as_str().unwrap_or(""),
                "MultiEdit" => input["edits"][0]["new_string"].as_str().unwrap_or(""),
                "NotebookEdit" => input["new_source"].as_str().unwrap_or(""),
                _ => "",
            };
            let reason = event["transcript_path"]
                .as_str()
                .and_then(|p| last_assistant_text(Path::new(p)))
                .unwrap_or_default();
            let note = EditNote {
                file: rel,
                reason,
                tool: tool.to_owned(),
                anchor: anchor.chars().take(400).collect(),
                ts: now(),
            };
            let mut f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("edits.jsonl"))?;
            writeln!(f, "{}", serde_json::to_string(&note)?)?;
        }
        "Stop" => {
            if let Some(mut turn) = read_turn(repo.git_dir()) {
                turn.ended = Some(now());
                write_atomic(&dir.join("turn.json"), &serde_json::to_vec_pretty(&turn)?)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// The agent's latest explanation: the last assistant text block in the
/// session transcript (JSONL). Only the tail of the file is read.
pub fn last_assistant_text(transcript: &Path) -> Option<String> {
    const TAIL: u64 = 512 * 1024;
    let mut file = fs::File::open(transcript).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if entry["type"] != "assistant" {
            continue;
        }
        let Some(blocks) = entry["message"]["content"].as_array() else {
            continue;
        };
        let found = blocks
            .iter()
            .rev()
            .find_map(|b| (b["type"] == "text").then(|| b["text"].as_str()).flatten());
        if let Some(t) = found.map(str::trim).filter(|t| !t.is_empty()) {
            let one_line = t.split_whitespace().collect::<Vec<_>>().join(" ");
            return Some(one_line.chars().take(600).collect());
        }
    }
    None
}

/// Registers `codelens hook` in the project's `.claude/settings.local.json`
/// (personal, not committed) and keeps that file out of git.
pub fn install_hooks(project: &Path, exe: &Path) -> Result<PathBuf> {
    let repo = Repo::discover(project)?;
    let settings_path = repo.root().join(".claude").join("settings.local.json");
    let mut settings: Value = match fs::read_to_string(&settings_path) {
        Ok(text) => serde_json::from_str(&text)
            .with_context(|| format!("{} is not valid JSON", settings_path.display()))?,
        Err(_) => json!({}),
    };
    let command = format!("\"{}\" hook", crate::paths::for_shell(exe));
    let hooks = settings
        .as_object_mut()
        .context("settings must be a JSON object")?
        .entry("hooks")
        .or_insert_with(|| json!({}));
    for (event, matcher) in [
        ("UserPromptSubmit", None),
        ("PostToolUse", Some("Edit|Write|MultiEdit|NotebookEdit")),
        ("Stop", None),
    ] {
        let list = hooks
            .as_object_mut()
            .context("\"hooks\" must be an object")?
            .entry(event)
            .or_insert_with(|| json!([]));
        let list = list.as_array_mut().context("hook list must be an array")?;
        // Replace any earlier codelens entry (e.g. a different binary path).
        list.retain(|group| !group.to_string().contains("codelens"));
        let mut group = json!({ "hooks": [{ "type": "command", "command": command }] });
        if let Some(m) = matcher {
            group["matcher"] = json!(m);
        }
        list.push(group);
    }
    fs::create_dir_all(settings_path.parent().unwrap())?;
    fs::write(
        &settings_path,
        serde_json::to_string_pretty(&settings)? + "\n",
    )?;

    // Keep the personal settings file out of commits, without touching .gitignore.
    let exclude = repo.git_dir().join("info").join("exclude");
    let existing = fs::read_to_string(&exclude).unwrap_or_default();
    if !existing
        .lines()
        .any(|l| l.trim() == ".claude/settings.local.json")
    {
        fs::create_dir_all(exclude.parent().unwrap())?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&exclude)?;
        writeln!(f, ".claude/settings.local.json")?;
    }
    Ok(settings_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn temp_repo(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codelens-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
        dir
    }

    #[test]
    fn transcript_reason_is_latest_assistant_text() {
        let dir = temp_repo("transcript");
        let t = dir.join("t.jsonl");
        let lines = [
            json!({"type":"user","message":{"content":"fix it"}}),
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Old  plan"}]}}),
            json!({"type":"assistant","message":{"content":[
                {"type":"text","text":"Guard against\n a missing token."},
                {"type":"tool_use","name":"Edit","input":{}}]}}),
            json!({"type":"user","message":{"content":[{"type":"tool_result"}]}}),
        ];
        fs::write(
            &t,
            lines
                .iter()
                .map(|l| l.to_string() + "\n")
                .collect::<String>(),
        )
        .unwrap();
        assert_eq!(
            last_assistant_text(&t).unwrap(),
            "Guard against a missing token."
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hook_flow_records_turn_and_edits() {
        let dir = temp_repo("hookflow");
        fs::write(dir.join("a.ts"), "export const a = 1;\n").unwrap();
        let repo = Repo::discover(&dir).unwrap();
        let cwd = dir.to_str().unwrap();

        handle(
            &repo,
            &json!({"hook_event_name":"UserPromptSubmit","cwd":cwd,"prompt":" add b "}),
        )
        .unwrap();
        let turn = read_turn(repo.git_dir()).unwrap();
        assert_eq!(turn.prompt, "add b");
        assert!(turn.is_running());

        let file = dir.join("a.ts");
        handle(
            &repo,
            &json!({
                "hook_event_name":"PostToolUse","cwd":cwd,"tool_name":"Edit",
                "tool_input":{"file_path":file,"old_string":"","new_string":"export const b = 2;"}
            }),
        )
        .unwrap();
        handle(
            &repo,
            &json!({"hook_event_name":"PostToolUse","cwd":cwd,"tool_name":"Bash",
            "tool_input":{"command":"ls"}}),
        )
        .unwrap();
        let edits = read_edits(repo.git_dir());
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].file, PathBuf::from("a.ts"));
        assert_eq!(edits[0].anchor, "export const b = 2;");

        handle(&repo, &json!({"hook_event_name":"Stop","cwd":cwd})).unwrap();
        assert!(!read_turn(repo.git_dir()).unwrap().is_running());

        // A new turn starts a fresh edit log.
        handle(
            &repo,
            &json!({"hook_event_name":"UserPromptSubmit","cwd":cwd,"prompt":"next"}),
        )
        .unwrap();
        assert!(read_edits(repo.git_dir()).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn install_merges_and_is_idempotent() {
        let dir = temp_repo("install");
        fs::create_dir_all(dir.join(".claude")).unwrap();
        fs::write(
            dir.join(".claude/settings.local.json"),
            r#"{"permissions":{"allow":["Bash(ls)"]},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]}}"#,
        )
        .unwrap();
        let exe = Path::new("/opt/codelens");
        install_hooks(&dir, exe).unwrap();
        install_hooks(&dir, exe).unwrap();
        let v: Value = serde_json::from_str(
            &fs::read_to_string(dir.join(".claude/settings.local.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            v["permissions"]["allow"][0], "Bash(ls)",
            "existing settings kept"
        );
        assert_eq!(
            v["hooks"]["Stop"].as_array().unwrap().len(),
            2,
            "own hook kept, ours once"
        );
        assert_eq!(
            v["hooks"]["PostToolUse"][0]["matcher"],
            "Edit|Write|MultiEdit|NotebookEdit"
        );
        assert_eq!(
            v["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"],
            "\"/opt/codelens\" hook"
        );
        let exclude = fs::read_to_string(dir.join(".git/info/exclude")).unwrap();
        assert_eq!(exclude.matches(".claude/settings.local.json").count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
