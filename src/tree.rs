//! Project file tree, honoring .gitignore.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Node {
    /// Path relative to the root.
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
    pub children: Vec<usize>,
}

pub struct FileTree {
    pub nodes: Vec<Node>,
    /// Top-level node indices.
    pub roots: Vec<usize>,
}

impl FileTree {
    /// Scans `root`, hiding paths that match a `files.exclude` glob.
    pub fn scan(root: &Path, exclude: &[String]) -> FileTree {
        let mut overrides = ignore::overrides::OverrideBuilder::new(root);
        for glob in exclude {
            // A leading `!` makes an override an exclusion.
            if let Err(err) = overrides.add(&format!("!{glob}")) {
                log::warn!("files.exclude: {glob}: {err}");
            }
        }
        let overrides = overrides
            .build()
            .unwrap_or_else(|_| ignore::overrides::Override::empty());
        let mut paths: Vec<(PathBuf, bool)> = ignore::WalkBuilder::new(root)
            .hidden(false)
            .overrides(overrides)
            .filter_entry(|e| e.file_name() != ".git")
            .build()
            .filter_map(Result::ok)
            .filter(|e| e.depth() > 0)
            .filter_map(|e| {
                let is_dir = e.file_type()?.is_dir();
                let rel = e.path().strip_prefix(root).ok()?.to_path_buf();
                Some((rel, is_dir))
            })
            .collect();
        paths.sort();
        FileTree::from_paths(paths)
    }

    fn from_paths(paths: Vec<(PathBuf, bool)>) -> FileTree {
        let mut nodes: Vec<Node> = Vec::with_capacity(paths.len());
        let mut roots = Vec::new();
        let mut index: std::collections::HashMap<PathBuf, usize> = Default::default();
        for (path, is_dir) in paths {
            let ix = nodes.len();
            let depth = path.components().count() - 1;
            nodes.push(Node {
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: path.clone(),
                is_dir,
                depth,
                children: Vec::new(),
            });
            match path.parent().and_then(|p| index.get(p)) {
                Some(&parent) => nodes[parent].children.push(ix),
                None => roots.push(ix),
            }
            if is_dir {
                index.insert(path, ix);
            }
        }
        // Folders first, then files, each alphabetically (case-insensitive).
        let key = |n: &Node| (!n.is_dir, n.name.to_lowercase());
        let mut sorted_children: Vec<Vec<usize>> =
            nodes.iter().map(|n| n.children.clone()).collect();
        for children in &mut sorted_children {
            children.sort_by_key(|&c| key(&nodes[c]));
        }
        for (node, children) in nodes.iter_mut().zip(sorted_children) {
            node.children = children;
        }
        roots.sort_by_key(|&c| key(&nodes[c]));
        FileTree { nodes, roots }
    }

    /// Visible node indices given the set of expanded folders.
    pub fn visible(&self, expanded: &HashSet<PathBuf>) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.roots.iter().rev().copied().collect();
        while let Some(ix) = stack.pop() {
            out.push(ix);
            let node = &self.nodes[ix];
            if node.is_dir && expanded.contains(&node.path) {
                stack.extend(node.children.iter().rev());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_first_and_expansion() {
        let p = |s: &str, d| (PathBuf::from(s), d);
        let tree = FileTree::from_paths(vec![
            p("b.rs", false),
            p("src", true),
            p("src/main.rs", false),
            p("src/ui", true),
            p("src/ui/view.rs", false),
            p("a.rs", false),
        ]);
        let names = |v: Vec<usize>| -> Vec<String> {
            v.into_iter().map(|i| tree.nodes[i].name.clone()).collect()
        };
        assert_eq!(
            names(tree.visible(&HashSet::new())),
            ["src", "a.rs", "b.rs"]
        );
        let expanded: HashSet<_> = [PathBuf::from("src")].into();
        assert_eq!(
            names(tree.visible(&expanded)),
            ["src", "ui", "main.rs", "a.rs", "b.rs"]
        );
    }
}
