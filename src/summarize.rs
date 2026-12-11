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
    /// Line ranges explained so far (inclusive). Empty in summaries saved
    /// before files were explained in parts: those cover the whole file.
    #[serde(default)]
    pub covered: Vec<(u32, u32)>,
}

impl Summary {
    /// Whether lines `a..=b` have been explained.
    pub fn covers(&self, (a, b): (u32, u32)) -> bool {
        self.covered.is_empty() || self.covered.iter().any(|&(x, y)| x <= a && b <= y)
    }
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
/// Files up to this long are explained whole; longer ones a part at a time:
/// what is on screen plus some code around it.
pub const WHOLE_FILE_LINES: usize = 400;
/// Lines of context explained above and below what is on screen.
const MARGIN: u32 = 80;
/// How far a part may stretch to start and end on whole blocks.
const SNAP: u32 = 60;
/// Longest part sent at once.
const MAX_PART: u32 = 600;
const TIMEOUT: Duration = Duration::from_secs(180);

pub fn prompt(rel: &Path, language: &str, lines: &[Line]) -> String {
    let lines: Vec<&Line> = lines.iter().collect();
    prompt_for(rel, language, &lines, None)
}

/// A prompt for lines `a..=b` only, of a file with `lines` in all.
pub fn part_prompt(rel: &Path, language: &str, lines: &[Line], (a, b): (u32, u32)) -> String {
    let part: Vec<&Line> = lines
        .iter()
        .filter(|l| (a..=b).contains(&l.number))
        .collect();
    prompt_for(rel, language, &part, Some((a, b, lines.len())))
}

/// The part of a long file to explain: the visible lines `a..=b`, a margin
/// around them, stretched to whole top-level blocks where that is cheap.
pub fn part(lines: &[Line], (a, b): (u32, u32)) -> (u32, u32) {
    let total = lines.len() as u32;
    let starts_block = |n: u32| {
        lines.get(n as usize - 1).is_some_and(|l| {
            let t = l.text;
            !t.trim().is_empty()
                && !t.starts_with(char::is_whitespace)
                && !t.starts_with(['}', ')', ']', '#', '/', '*', '@'])
        })
    };
    let mut start = a.saturating_sub(MARGIN).max(1);
    let floor = start.saturating_sub(SNAP).max(1);
    while start > floor && !starts_block(start) {
        start -= 1;
    }
    let mut end = (b + MARGIN).min(total);
    let ceil = (end + SNAP).min(total);
    while end < ceil && !starts_block(end + 1) {
        end += 1;
    }
    if end - start + 1 > MAX_PART {
        // Keep what is on screen, trimming the margins evenly.
        let extra = end - start + 1 - MAX_PART;
        start += (extra / 2).min(a.saturating_sub(start));
        end = (start + MAX_PART - 1).min(total);
    }
    (start, end)
}

/// Adds a newly explained part to what was explained before.
pub fn merge(old: Option<Summary>, new: Summary, part: (u32, u32)) -> Summary {
    let Some(mut out) = old else {
        return Summary {
            covered: vec![part],
            ..new
        };
    };
    for (mine, theirs) in [
        (&mut out.overview, new.overview),
        (&mut out.change, new.change),
        (&mut out.flow, new.flow),
    ] {
        if mine.is_empty() {
            *mine = theirs;
        }
    }
    // The new part's sections replace any old ones in the same lines.
    out.sections
        .retain(|s| !(part.0..=part.1).contains(&s.line));
    out.sections.extend(new.sections);
    out.sections.sort_by_key(|s| s.line);
    out.sections.dedup_by_key(|s| s.line);
    out.covered.push(part);
    out.covered.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (a, b) in out.covered {
        match merged.last_mut() {
            Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    out.covered = merged;
    out
}

fn prompt_for(
    rel: &Path,
    language: &str,
    lines: &[&Line],
    part: Option<(u32, u32, usize)>,
) -> String {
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
    let scope = match part {
        Some((a, b, total)) => format!(
            " You see only lines {a}-{b} of {total}: describe the whole file as best \
             you can tell from them, and make sections only for blocks that start in them."
        ),
        None => String::new(),
    };
    format!(
        "You annotate source code for a developer reviewing it in a code viewer.\n\
         File: {path} ({language}). Each line is `<mark><line number> | <code>`; \
         mark `+` means the line was just added or changed{changed_note}.{scope}\n\n\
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

/// Saves `summary` as the answer to `prompt`.
pub fn store(prompt: &str, summary: &Summary) {
    if let Some(path) = cache_path(prompt)
        && let Ok(text) = serde_json::to_string(summary)
    {
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, text);
    }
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
    store(prompt, &summary);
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

    fn numbered(texts: &[&'static str]) -> Vec<Line<'static>> {
        texts
            .iter()
            .enumerate()
            .map(|(i, t)| Line {
                number: i as u32 + 1,
                text: t,
                changed: false,
            })
            .collect()
    }

    #[test]
    fn parts_snap_to_whole_blocks() {
        // 1000 lines: a function starts every 50 lines.
        let texts: Vec<&'static str> = (0..1000)
            .map(|i| {
                if i % 50 == 0 {
                    "fn block() {"
                } else {
                    "    body();"
                }
            })
            .collect();
        let lines = numbered(&texts);
        let (a, b) = part(&lines, (500, 540));
        assert_eq!(a, 401, "starts on the block holding line 420");
        assert_eq!(b, 650, "ends before the next block after line 620");
        assert!(part(&lines, (1, 40)).0 == 1);
        assert_eq!(part(&lines, (960, 1000)).1, 1000);
        let p = part_prompt(Path::new("x.rs"), "Rust", &lines, (a, b));
        assert!(p.contains("lines 401-650 of 1000"));
        assert!(p.contains("  401 | fn block()") && !p.contains("  400 |"));
    }

    #[test]
    fn merges_parts() {
        let section = |line: u32, s: &str| Section {
            line,
            summary: s.into(),
            name: String::new(),
            io: String::new(),
        };
        let first = Summary {
            overview: "Parses.".into(),
            sections: vec![section(1, "a"), section(90, "old")],
            ..Summary::default()
        };
        let one = merge(None, first, (1, 100));
        assert!(one.covers((10, 50)) && !one.covers((90, 120)));
        let second = Summary {
            overview: "Different.".into(),
            sections: vec![section(90, "new"), section(150, "b")],
            ..Summary::default()
        };
        let two = merge(Some(one), second, (80, 200));
        assert_eq!(two.overview, "Parses.");
        let got: Vec<_> = two.sections.iter().map(|s| s.summary.as_str()).collect();
        assert_eq!(got, ["a", "new", "b"]);
        assert_eq!(two.covered, vec![(1, 200)]);
        assert!(two.covers((90, 120)));
        assert!(Summary::default().covers((5, 6)), "old summaries cover all");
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
/// live_explain -- --ignored --nocapture`. With `CODELENS_PART=1`, explains
/// one part of a long file instead.
#[cfg(test)]
#[test]
#[ignore]
fn live_explain() {
    let tool = crate::ai::resolve(&std::env::var("CODELENS_AI").unwrap_or_default()).unwrap();
    let part_mode = std::env::var("CODELENS_PART").is_ok();
    let file = if part_mode {
        "src/workspace/ui.rs"
    } else {
        "src/jsonc.rs"
    };
    let text = std::fs::read_to_string(file).unwrap();
    let lines: Vec<Line> = text
        .lines()
        .enumerate()
        .map(|(i, t)| Line {
            number: i as u32 + 1,
            text: t,
            changed: false,
        })
        .collect();
    let p = if part_mode {
        let range = part(&lines, (1000, 1040));
        println!("part {range:?}");
        part_prompt(Path::new(file), "Rust", &lines, range)
    } else {
        prompt(Path::new(file), "Rust", &lines)
    };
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
