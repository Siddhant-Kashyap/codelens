//! Where codelens keeps its files, following each platform's conventions:
//! Linux `~/.config` / `~/.cache`, macOS `~/Library/...`, Windows `%APPDATA%`.

use std::path::{Path, PathBuf};

pub fn config_dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("codelens"))
}

pub fn cache_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("codelens"))
}

/// Canonical form for comparing paths that came from different tools
/// (e.g. `C:\a\b` from Claude Code vs `C:/a/b` from libgit2).
pub fn normalize(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Path text that every shell understands. Windows accepts `/`, and unlike
/// `\` it survives Git Bash, which Claude Code uses to run hooks there.
pub fn for_shell(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        text.strip_prefix(r"\\?\")
            .unwrap_or(&text)
            .replace('\\', "/")
    } else {
        text
    }
}

/// Finds an executable on PATH, plus the places installers put it that a
/// desktop-launched app may not have on PATH (macOS apps get a minimal PATH).
pub fn find_program(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".claude/local"));
        dirs.push(home.join(".npm-global/bin"));
        dirs.push(home.join(".bun/bin"));
        dirs.push(home.join(".volta/bin"));
    }
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
    } else {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    }
    dirs.iter()
        .flat_map(|dir| exts.iter().map(move |ext| dir.join(format!("{name}{ext}"))))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_on_path() {
        let name = if cfg!(windows) { "cmd" } else { "sh" };
        assert!(find_program(name).is_some());
        assert!(find_program("definitely-not-a-real-program-xyz").is_none());
    }
}
