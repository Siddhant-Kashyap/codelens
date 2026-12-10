//! Recently opened projects, for the launcher.

use std::path::{Path, PathBuf};

const MAX: usize = 12;

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("codelens").join("recent.json"))
}

pub fn list() -> Vec<PathBuf> {
    file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Vec<PathBuf>>(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.is_dir())
        .collect()
}

pub fn add(path: &Path) {
    let Some(f) = file() else { return };
    let mut items = list();
    items.retain(|p| p != path);
    items.insert(0, path.to_path_buf());
    items.truncate(MAX);
    let _ = std::fs::create_dir_all(f.parent().unwrap());
    if let Ok(json) = serde_json::to_string_pretty(&items) {
        let _ = std::fs::write(f, json);
    }
}
