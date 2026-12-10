//! AI summaries from the locally installed `claude` CLI: no API key, it uses
//! the agent you already run. Results are cached on disk by content, so a
//! file is only summarized again when it changes.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Summary {
    /// What the file does.
    pub overview: String,
    /// What the highlighted changes do (empty if none).
    #[serde(default)]
    pub change: String,
    #[serde(default)]
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Section {
    /// 1-based line number where the block starts.
    pub line: u32,
    pub summary: String,
}

/// One line of the file as the model sees it.
pub struct Line<'a> {
    pub number: u32,
    pub text: &'a str,
    pub changed: bool,
}

const MAX_LINES: usize = 1500;
const TIMEOUT: Duration = Duration::from_secs(180);

pub fn prompt(rel: &Path, language: &str, lines: &[Line]) -> String {
    let mut body = String::new();
    for line in lines.iter().take(MAX_LINES) {
        let mark = if line.changed { '+' } else { ' ' };
        body.push_str(&format!("{mark}{:>5} | {}\n", line.number, line.text));
    }
    if lines.len() > MAX_LINES {
        body.push_str(&format!(
            "… ({} more lines not shown)\n",
            lines.len() - MAX_LINES
        ));
    }
    let any_changed = lines.iter().any(|l| l.changed);
    format!(
        "You annotate source code for a developer reviewing it in a code viewer.\n\
         File: {path} ({language}). Each line is `<mark><line number> | <code>`; \
         mark `+` means the line was just added or changed{changed_note}.\n\n\
         Reply with ONLY a JSON object, no prose, no code fences:\n\
         {{\"overview\": \"1-2 sentences: what this file is for\",\n \
         \"change\": \"1-2 sentences: what the + lines change and why it matters, or empty\",\n \
         \"sections\": [{{\"line\": <first line number of the block>, \"summary\": \"one plain sentence, max 22 words\"}}]}}\n\n\
         Make one section per top-level function, class, React component, hook, route \
         handler, or other major block, in order (at most 30). Explain intent and behavior, \
         not syntax. Do not use tools.\n\n{body}",
        path = rel.display(),
        changed_note = if any_changed {
            ""
        } else {
            " (no lines are marked)"
        },
    )
}

fn cache_dir() -> Option<PathBuf> {
    Some(crate::paths::cache_dir()?.join("summaries"))
}

fn cache_path(prompt: &str) -> Option<PathBuf> {
    let key = git2::Oid::hash_object(git2::ObjectType::Blob, prompt.as_bytes()).ok()?;
    Some(cache_dir()?.join(format!("{key}.json")))
}

pub fn cached(prompt: &str) -> Option<Summary> {
    let text = std::fs::read_to_string(cache_path(prompt)?).ok()?;
    serde_json::from_str(&text).ok()
}

/// Runs `claude -p` (blocking). Call from a background thread.
pub fn summarize(prompt: &str) -> Result<Summary> {
    if let Some(hit) = cached(prompt) {
        return Ok(hit);
    }
    // Run outside the project so its hooks and settings (including our own
    // turn-tracking hooks) don't fire for this side request.
    let workdir = std::env::temp_dir().join("codelens-claude");
    std::fs::create_dir_all(&workdir)?;
    let claude = crate::paths::find_program("claude").context(
        "Claude Code is not installed (no `claude` found). Install it, sign in with `claude`, then retry.",
    )?;
    let mut child = Command::new(claude)
        .args([
            "-p",
            "--output-format",
            "json",
            "--no-session-persistence",
            "--disallowedTools",
            "Bash,Edit,Write,MultiEdit,Read,Glob,Grep,WebFetch,WebSearch,Task,NotebookEdit",
        ])
        .current_dir(&workdir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not run `claude`")?;
    child.stdin.take().unwrap().write_all(prompt.as_bytes())?;

    let started = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            break;
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            bail!("claude did not answer within {} s", TIMEOUT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let output = child.wait_with_output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        // `claude -p --output-format json` reports most failures (including
        // "Not logged in") as JSON on stdout, with nothing on stderr.
        if let Err(err) = parse_response(&stdout)
            && serde_json::from_str::<serde_json::Value>(stdout.trim()).is_ok()
        {
            return Err(err);
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "claude failed: {}",
            stderr.trim().lines().last().unwrap_or("unknown error")
        );
    }
    let summary = parse_response(&stdout)?;
    if let Some(path) = cache_path(prompt) {
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, serde_json::to_string(&summary)?);
    }
    Ok(summary)
}

/// `claude -p --output-format json` wraps the reply in `{"result": "..."}`.
pub fn parse_response(stdout: &str) -> Result<Summary> {
    let outer: serde_json::Value =
        serde_json::from_str(stdout.trim()).context("unexpected output from claude")?;
    if outer["is_error"] == true {
        let message = outer["result"].as_str().unwrap_or("unknown error");
        let lower = message.to_ascii_lowercase();
        if lower.contains("not logged in")
            || lower.contains("/login")
            || lower.contains("invalid api key")
        {
            bail!(
                "Not signed in to Claude Code. Run `claude` in a terminal, sign in with /login, then retry."
            );
        }
        bail!("claude reported an error: {message}");
    }
    let reply = outer["result"]
        .as_str()
        .context("claude returned no result")?;
    // Tolerate code fences or stray prose around the JSON object.
    let start = reply.find('{').context("no JSON in claude's reply")?;
    let end = reply.rfind('}').context("no JSON in claude's reply")?;
    serde_json::from_str(&reply[start..=end]).context("claude's reply was not the expected JSON")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logged_out_is_explained() {
        // Captured from `claude -p --output-format json` with no login.
        let out = r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login","terminal_reason":"api_error"}"#;
        let err = parse_response(out).unwrap_err().to_string();
        assert!(err.starts_with("Not signed in to Claude Code"), "{err}");
    }

    #[test]
    fn parses_fenced_reply() {
        let out = serde_json::json!({
            "type": "result",
            "is_error": false,
            "result": "```json\n{\"overview\":\"Lists tasks.\",\"change\":\"\",\"sections\":[{\"line\":3,\"summary\":\"Toggles a task.\"}]}\n```"
        })
        .to_string();
        let s = parse_response(&out).unwrap();
        assert_eq!(s.overview, "Lists tasks.");
        assert_eq!(
            s.sections,
            vec![Section {
                line: 3,
                summary: "Toggles a task.".into()
            }]
        );
    }

    #[test]
    fn reports_errors() {
        let out = r#"{"type":"result","is_error":true,"result":"Overloaded"}"#;
        assert!(
            parse_response(out)
                .unwrap_err()
                .to_string()
                .contains("Overloaded")
        );
    }

    #[test]
    fn prompt_marks_changed_lines() {
        let lines = [
            Line {
                number: 1,
                text: "a",
                changed: false,
            },
            Line {
                number: 2,
                text: "b",
                changed: true,
            },
        ];
        let p = prompt(Path::new("x.ts"), "TypeScript", &lines);
        assert!(p.contains("     1 | a\n+    2 | b\n"));
    }
}
