//! AI summaries from an AI command-line tool you already have installed
//! (Claude Code, Codex, Gemini CLI, ...; see `ai.rs`): no API key of ours. Results are cached on disk by content, so a
//! file is only summarized again when it changes.

use std::path::{Path, PathBuf};

use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Summary {
    /// What the file does.
    pub overview: String,
    /// What the highlighted changes do (empty if none).
    #[serde(default)]
    pub change: String,
    /// Where the file's data comes from and goes: "a → b → c".
    #[serde(default)]
    pub flow: String,
    #[serde(default)]
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Section {
    /// 1-based line number where the block starts.
    pub line: u32,
    pub summary: String,
    /// The identifier the block defines, for finding where it is used.
    #[serde(default)]
    pub name: String,
    /// What goes in and comes out: "path, baseline → Doc".
    #[serde(default)]
    pub io: String,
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
         {{\"overview\": \"one sentence, max 20 words: what this file is for\",\n \
         \"change\": \"one sentence, max 20 words: what the + lines change, or empty\",\n \
         \"flow\": \"how data moves through the file as `source → what happens → destination`, max 14 words, or empty\",\n \
         \"sections\": [{{\"line\": <first line number of the block>, \
         \"name\": \"the identifier it defines, exactly as in the code, or empty\", \
         \"summary\": \"what it does, max 14 words\", \
         \"io\": \"`inputs → output or effect`, max 10 words, or empty\"}}]}}\n\n\
         Make one section per top-level function, class, React component, hook, route \
         handler, or other major block, in order (at most 30). Be terse: plain words, no \
         filler, no restating the name. Explain intent, not syntax. Do not use tools.\n\n{body}",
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

/// Asks the configured AI tool (blocking). Call from a background thread.
pub fn summarize(prompt: &str) -> Result<Summary> {
    if let Some(hit) = cached(prompt) {
        return Ok(hit);
    }
    let tool = crate::ai::resolve(&crate::settings::get().ai_command)?;
    let stdout = crate::ai::run(&tool, prompt, TIMEOUT)?;
    let summary = match tool.reply {
        crate::ai::Reply::ClaudeJson => parse_response(&stdout)?,
        crate::ai::Reply::Text => extract(&stdout)
            .with_context(|| format!("{}'s reply was not the expected JSON", tool.name))?,
    };
    if let Some(path) = cache_path(prompt) {
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, serde_json::to_string(&summary)?);
    }
    Ok(summary)
}

/// The summary JSON object in a reply, ignoring code fences, prose and any
/// log lines around it.
pub fn extract(reply: &str) -> Option<Summary> {
    let starts: Vec<usize> = reply.match_indices('{').map(|(i, _)| i).take(200).collect();
    let ends: Vec<usize> = reply.match_indices('}').map(|(i, _)| i).collect();
    for &a in &starts {
        for &b in ends.iter().rev().take(200) {
            if b <= a {
                break;
            }
            if let Ok(summary) = serde_json::from_str::<Summary>(&reply[a..=b])
                && !summary.overview.is_empty()
            {
                return Some(summary);
            }
        }
    }
    None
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
    extract(reply).context("claude's reply was not the expected JSON")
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
                summary: "Toggles a task.".into(),
                name: String::new(),
                io: String::new(),
            }]
        );
    }

    #[test]
    fn extracts_json_from_noisy_text() {
        let out = "codex v1 {session}\nHere you go:\n```json\n{\"overview\":\"Parses args.\",\"sections\":[]}\n```\ntokens used: {12}\n";
        assert_eq!(extract(out).unwrap().overview, "Parses args.");
        assert!(extract("no json here").is_none());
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

/// Real run against an installed AI tool: `CODELENS_AI=codex cargo test
/// live_explain -- --ignored --nocapture`.
#[cfg(test)]
#[test]
#[ignore]
fn live_explain() {
    let tool = crate::ai::resolve(&std::env::var("CODELENS_AI").unwrap_or_default()).unwrap();
    let text = std::fs::read_to_string("src/jsonc.rs").unwrap();
    let lines: Vec<Line> = text
        .lines()
        .enumerate()
        .map(|(i, t)| Line {
            number: i as u32 + 1,
            text: t,
            changed: false,
        })
        .collect();
    let p = prompt(Path::new("src/jsonc.rs"), "Rust", &lines);
    let out = crate::ai::run(&tool, &p, TIMEOUT).unwrap();
    let s = match tool.reply {
        crate::ai::Reply::ClaudeJson => parse_response(&out).unwrap(),
        crate::ai::Reply::Text => extract(&out).unwrap(),
    };
    println!(
        "{}\n{}",
        tool.name,
        serde_json::to_string_pretty(&s).unwrap()
    );
}
