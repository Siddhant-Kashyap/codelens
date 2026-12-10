# codelens

A fast, read-first code viewer for reviewing what AI agents change in your code.
Native Rust, GPU-rendered (GPUI).

## Run

```sh
cargo run --release -- /path/to/repo     # defaults to the current directory
```

## What it does (v1)

- **Changes** sidebar: every uncommitted change (modified, added, deleted, untracked) vs HEAD.
- **Diff and Full are the same screen.** Diff view folds unchanged code (3 lines of
  context, click a fold to expand). Full view shows the file exactly as on disk, with
  gutter marks for added (green), modified (blue) and deleted (red) lines.
  Switching keeps your reading position.
- **Live:** watches the repo and refreshes as the agent writes files.
- Syntax highlighting (tree-sitter): TypeScript/TSX, JavaScript/JSX, Python, Rust,
  Go, Java, CSS, HTML (with embedded `<script>`/`<style>`).
- **Files** tab: project tree, honoring `.gitignore`.

## Keys

| Key | Action |
|---|---|
| `D` | Toggle Diff / Full |
| `N` / `F7` | Next change (continues into the next file) |
| `Shift+N` / `Shift+F7` | Previous change |
| `]` / `Alt+↓` | Next changed file |
| `[` / `Alt+↑` | Previous changed file |
| `J` `K` / `↑` `↓`, `Space` / `PgDn`, `Home` / `End` | Scroll |
| `R` | Refresh |
| `Ctrl+1` / `Ctrl+2` | Changes / Files tab |
| `Ctrl+Q` | Quit |

## Layout

| File | Purpose |
|---|---|
| `src/doc.rs` | Unified diff model; diff/full layouts, folds, position anchoring |
| `src/syntax.rs` | Language detection and tree-sitter highlighting |
| `src/git.rs` | Status and HEAD contents (libgit2) |
| `src/tree.rs` | File tree |
| `src/workspace.rs` | The window: sidebar, viewer, keys, file watching |
| `src/theme.rs` | Colors and metrics |
| `src/snapshot.rs` | Dev tool: headless render to PNG |

## Development

```sh
cargo test
# Render the UI headlessly to a PNG, optionally after dispatching actions:
cargo run --features snapshot -- --snapshot <repo> out.png codelens::NextFile codelens::ToggleMode
```

## Roadmap

1. ~~Viewer, git diff, diff/full toggle~~
2. Navigation: LSP Ctrl+click / go-to-definition, back/forward history,
   Search Everywhere, find usages
3. Agent: per-turn snapshots ("what changed this turn"), edit-reason capture via
   Claude Code hooks, per-function summary cards
4. Claude Code IDE integration (MCP over local WebSocket)
