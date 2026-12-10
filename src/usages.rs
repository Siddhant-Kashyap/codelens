//! Where names are used across the project: a plain whole-word search,
//! respecting .gitignore and `files.exclude`. Feeds the "Used in" line of
//! Explain cards, so callers come from the code, not from the AI's guess.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Files larger than this are skipped (generated or data files).
const MAX_FILE: u64 = 512 * 1024;
/// Stop collecting a name after this many hits: it's used everywhere.
pub const MANY: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub file: PathBuf,
    /// 1-based.
    pub line: u32,
}

/// For each name, its uses outside the line that defines it
/// (`defined_in` at `def_lines`). Other files come first.
pub fn find(
    root: &Path,
    exclude: &[String],
    defined_in: &Path,
    names: &[(String, u32)],
) -> HashMap<String, Vec<Usage>> {
    let names: Vec<&(String, u32)> = names
        .iter()
        .filter(|(n, _)| n.len() >= 3 && n.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .collect();
    let mut found: HashMap<String, Vec<Usage>> = HashMap::new();
    if names.is_empty() {
        return found;
    }
    let mut overrides = ignore::overrides::OverrideBuilder::new(root);
    for glob in exclude {
        let _ = overrides.add(&format!("!{glob}"));
    }
    let walker = ignore::WalkBuilder::new(root)
        .overrides(
            overrides
                .build()
                .unwrap_or_else(|_| ignore::overrides::Override::empty()),
        )
        .build();
    for entry in walker.flatten() {
        if !entry.file_type().is_some_and(|t| t.is_file())
            || entry.metadata().map_or(true, |m| m.len() > MAX_FILE)
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue; // binary or unreadable
        };
        let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
        let same_file = rel == defined_in;
        for (name, def_line) in &names {
            let hits = found.entry(name.clone()).or_default();
            if hits.len() >= MANY || !text.contains(name.as_str()) {
                continue;
            }
            for (no, line) in text.lines().enumerate() {
                let no = no as u32 + 1;
                if same_file && no == *def_line {
                    continue;
                }
                if contains_word(line, name) {
                    hits.push(Usage {
                        file: rel.to_path_buf(),
                        line: no,
                    });
                    if hits.len() >= MANY {
                        break;
                    }
                }
            }
        }
    }
    for hits in found.values_mut() {
        hits.sort_by_key(|u| (u.file == defined_in, u.file.clone(), u.line));
    }
    found
}

fn contains_word(line: &str, word: &str) -> bool {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(word).any(|(i, _)| {
        let before = line[..i].chars().next_back();
        let after = line[i + word.len()..].chars().next();
        !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
    })
}

/// "workspace.rs:412, ui.rs:88 +3", or `None` when unused.
pub fn describe(hits: &[Usage], defined_in: &Path) -> Option<String> {
    if hits.is_empty() {
        return None;
    }
    if hits.len() >= MANY {
        return Some(format!("used in {MANY}+ places"));
    }
    let shown: Vec<String> = hits
        .iter()
        .take(3)
        .map(|u| {
            let name = if u.file == defined_in {
                "this file".to_string()
            } else {
                u.file.file_name().map_or_else(
                    || u.file.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                )
            };
            format!("{name}:{}", u.line)
        })
        .collect();
    let more = hits.len().saturating_sub(3);
    Some(if more > 0 {
        format!("{} +{more}", shown.join(", "))
    } else {
        shown.join(", ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn finds_whole_word_uses_elsewhere_first() {
        let dir = std::env::temp_dir().join(format!("codelens-usages-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("src/lib.rs"),
            "fn load_doc() {}\nfn other() { load_doc(); }\n",
        )
        .unwrap();
        fs::write(
            dir.join("src/main.rs"),
            "use lib::load_doc;\nload_docs();\n",
        )
        .unwrap();
        fs::create_dir_all(dir.join("skip")).unwrap();
        fs::write(dir.join("skip/x.rs"), "load_doc()\n").unwrap();

        let names = [("load_doc".to_string(), 1), ("x".to_string(), 1)];
        let found = find(&dir, &["skip".into()], Path::new("src/lib.rs"), &names);
        let hits = &found["load_doc"];
        assert_eq!(
            hits,
            &vec![
                Usage {
                    file: "src/main.rs".into(),
                    line: 1
                },
                Usage {
                    file: "src/lib.rs".into(),
                    line: 2
                },
            ],
            "whole words only, definition and excluded folders skipped"
        );
        assert!(!found.contains_key("x"), "short names are ignored");
        assert_eq!(
            describe(hits, Path::new("src/lib.rs")).unwrap(),
            "main.rs:1, this file:2"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
