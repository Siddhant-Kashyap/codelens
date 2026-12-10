//! The AI command-line tools codelens can ask for summaries: whichever the
//! user already has installed and signed in to. No API keys of our own.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};

/// How a tool takes the prompt and gives its answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply {
    /// `claude -p --output-format json`: `{"result": "...", "is_error": ..}`.
    ClaudeJson,
    /// The answer is printed as plain text.
    Text,
}

/// A known tool and how to run it without a conversation.
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    /// Arguments; `{prompt}` is replaced by the prompt. Without it, the
    /// prompt goes to stdin.
    args: &'static [&'static str],
    reply: Reply,
}

/// In order of preference when the setting is empty.
pub const PRESETS: &[Preset] = &[
    Preset {
        id: "claude",
        name: "Claude Code",
        args: &[
            "-p",
            "--output-format",
            "json",
            "--no-session-persistence",
            "--disallowedTools",
            "Bash,Edit,Write,MultiEdit,Read,Glob,Grep,WebFetch,WebSearch,Task,NotebookEdit",
        ],
        reply: Reply::ClaudeJson,
    },
    Preset {
        id: "codex",
        name: "Codex",
        args: &[
            "exec",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "-",
        ],
        reply: Reply::Text,
    },
    Preset {
        id: "gemini",
        name: "Gemini CLI",
        args: &["-p", "Answer the request above."],
        reply: Reply::Text,
    },
    Preset {
        id: "cursor-agent",
        name: "Cursor Agent",
        args: &["-p", "--output-format", "text", "{prompt}"],
        reply: Reply::Text,
    },
    Preset {
        id: "opencode",
        name: "opencode",
        args: &["run", "{prompt}"],
        reply: Reply::Text,
    },
    Preset {
        id: "qwen",
        name: "Qwen Code",
        args: &["-p", "Answer the request above."],
        reply: Reply::Text,
    },
];

/// A runnable tool: resolved program plus arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub reply: Reply,
}

/// The presets that are installed, in preference order.
pub fn installed() -> Vec<&'static Preset> {
    PRESETS
        .iter()
        .filter(|p| crate::paths::find_program(p.id).is_some())
        .collect()
}

/// The tool to use for `setting` (`codelens.ai.command`): empty for the
/// first installed preset, a preset id, or a custom command line.
pub fn resolve(setting: &str) -> Result<Tool> {
    let setting = setting.trim();
    if setting.is_empty() || setting.eq_ignore_ascii_case("auto") {
        let preset = installed().into_iter().next().with_context(|| {
            format!(
                "No AI command-line tool found. Install one of {}, or set \"codelens.ai.command\" in settings.",
                PRESETS
                    .iter()
                    .map(|p| format!("{} ({})", p.name, p.id))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
        return from_preset(preset);
    }
    if let Some(preset) = PRESETS.iter().find(|p| p.id == setting) {
        return from_preset(preset);
    }
    let words = split_words(setting);
    let (program, args) = words
        .split_first()
        .context("codelens.ai.command is empty")?;
    let path = crate::paths::find_program(program)
        .with_context(|| format!("`{program}` (codelens.ai.command) was not found"))?;
    Ok(Tool {
        name: program.clone(),
        program: path,
        args: args.to_vec(),
        reply: Reply::Text,
    })
}

fn from_preset(p: &Preset) -> Result<Tool> {
    let program = crate::paths::find_program(p.id)
        .with_context(|| format!("{} is not installed (no `{}` found)", p.name, p.id))?;
    Ok(Tool {
        name: p.name.into(),
        program,
        args: p.args.iter().map(|a| a.to_string()).collect(),
        reply: p.reply,
    })
}

/// Splits a command line on spaces, honoring "double" and 'single' quotes.
pub fn split_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started || !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if started || !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// Runs the tool on `prompt` (blocking) and returns the raw stdout.
pub fn run(tool: &Tool, prompt: &str, timeout: Duration) -> Result<String> {
    // Run outside the project so its hooks and settings (including our own
    // turn-tracking hooks) don't fire for this side request.
    let workdir = std::env::temp_dir().join("codelens-ai");
    std::fs::create_dir_all(&workdir)?;
    let inline = tool.args.iter().any(|a| a.contains("{prompt}"));
    let args: Vec<String> = tool
        .args
        .iter()
        .map(|a| a.replace("{prompt}", prompt))
        .collect();
    let mut child = Command::new(&tool.program)
        .args(&args)
        .current_dir(&workdir)
        .stdin(if inline {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not run `{}`", tool.program.display()))?;
    if !inline {
        let mut stdin = child.stdin.take().unwrap();
        let text = prompt.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    // Drain both pipes so a chatty tool can't block on a full pipe.
    let drain = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    };
    let out = drain(Box::new(child.stdout.take().unwrap()));
    let err = drain(Box::new(child.stderr.take().unwrap()));

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            bail!(
                "{} did not answer within {} s",
                tool.name,
                timeout.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let stdout = String::from_utf8_lossy(&out.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned();
    if !status.success() {
        // `claude -p --output-format json` reports most failures (including
        // "Not logged in") as JSON on stdout, with nothing on stderr.
        if tool.reply == Reply::ClaudeJson
            && serde_json::from_str::<serde_json::Value>(stdout.trim()).is_ok()
        {
            return Ok(stdout);
        }
        let last = stderr
            .trim()
            .lines()
            .rev()
            .chain(stdout.trim().lines().rev())
            .find(|l| !l.trim().is_empty())
            .unwrap_or("unknown error");
        bail!("{} failed: {}", tool.name, last.trim());
    }
    Ok(stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_command_lines() {
        assert_eq!(
            split_words(r#"ollama run "llama 3" --x '' {prompt}"#),
            ["ollama", "run", "llama 3", "--x", "", "{prompt}"]
        );
        assert!(split_words("   ").is_empty());
    }

    #[test]
    fn custom_commands_get_the_prompt() {
        // `cat` echoes stdin; `echo` gets it as an argument.
        let Ok(cat) = resolve("cat") else { return };
        assert_eq!(cat.reply, Reply::Text);
        let out = run(&cat, "hello", Duration::from_secs(10)).unwrap();
        assert_eq!(out, "hello");
        if let Ok(echo) = resolve("echo -n {prompt}") {
            assert_eq!(
                run(&echo, "hi there", Duration::from_secs(10)).unwrap(),
                "hi there"
            );
        }
        let err = resolve("definitely-not-a-real-tool-xyz").unwrap_err();
        assert!(err.to_string().contains("was not found"), "{err}");
    }

    #[test]
    fn failures_name_the_tool() {
        let Ok(tool) = resolve("false") else { return };
        let err = run(&tool, "", Duration::from_secs(10)).unwrap_err();
        assert!(err.to_string().starts_with("false failed"), "{err}");
    }
}
