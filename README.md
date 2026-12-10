# codelens

A fast, read-first code viewer for reviewing what AI agents change in your code.
Native Rust, GPU-rendered (GPUI).

## Platforms

Linux (Wayland and X11), macOS 11+ (Apple Silicon and Intel), Windows 10/11.
CI tests all three on every push; tagged releases ship builds for each
(see [docs/LAUNCH.md](docs/LAUNCH.md) for distribution plans).

## Install

```sh
./install.sh        # Linux, from source: ~/.local/bin/codelens + app-menu entry and icon
cargo install --path .   # any platform, from source
codelens            # start screen: recent projects + Open Folder…
codelens ~/my/repo  # open a project directly
```

Building on Linux needs: `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
libvulkan-dev libx11-xcb-dev libfontconfig-dev libfreetype-dev`.

## What it does

- **Changes** sidebar: every uncommitted change with `+added −removed` counts.
  Lockfiles and other generated files are listed last and shown collapsed.
- **Diff and Full are the same screen.** Diff view folds unchanged code (click a fold
  to expand). Full view shows the file as on disk with gutter marks for added (green),
  modified (blue) and deleted (red) lines. Switching keeps your reading position.
  Changed words inside modified lines are highlighted.
- **Live:** watches the repo and refreshes as the agent writes files.
- **Agent turns** (with Claude Code hooks, below): the sidebar shows the prompt the
  agent is working on and switches between *This turn* (only what changed since that
  prompt) and *Since commit*. Each edit carries the agent's own explanation as an
  **AGENT** card above the code it wrote.
- **Explain** (`E`): asks your local `claude` CLI (no API key) for a summary of the
  file and of each block, shown as **AI** cards in the code. Results are cached in
  the platform cache folder (`~/.cache/codelens`, `~/Library/Caches/codelens`,
  `%LOCALAPPDATA%\codelens`), so reopening unchanged code is instant.
- Select with the mouse (double-click word, triple-click line), `Ctrl+C` to copy;
  `Ctrl+F` to find in file.
- Syntax highlighting (tree-sitter): TypeScript/TSX, JavaScript/JSX, Python, Rust,
  Go, Java, CSS, HTML (with embedded `<script>`/`<style>`), JSON.
- Own title bar and resize edges on desktops that leave decorations to apps
  (GNOME on Wayland). Fonts are bundled (JetBrains Mono, Inter).

### Claude Code hooks

```sh
codelens install-hooks /path/to/project
```

Adds `UserPromptSubmit`, `PostToolUse` (edits) and `Stop` hooks to the project's
`.claude/settings.local.json` (git-excluded, existing settings kept). Each prompt
snapshots the working tree to `refs/codelens/turn` without touching your index or
branches; state lives in `.git/codelens/`. The hook never fails the agent.

## Keys

On macOS, `Ctrl` shortcuts below are `Cmd`.

| Key | Action |
|---|---|
| `D` | Toggle Diff / Full |
| `N` / `F7` | Next change (continues into the next file) |
| `Shift+N` / `Shift+F7` | Previous change |
| `]` / `Alt+↓` | Next changed file |
| `[` / `Alt+↑` | Previous changed file |
| `T` | This turn / Since commit |
| `E` | Explain this file (AI summary) |
| `A` | Show / hide cards |
| `Ctrl+F` or `/` | Find (`Enter` / `Shift+Enter` to step, `Esc` to close) |
| `Ctrl+C`, `Ctrl+A` | Copy selection, select all |
| `J` `K` / `↑` `↓`, `Space` / `PgDn`, `Home` / `End` | Scroll |
| `R` | Refresh |
| `Ctrl+1` / `Ctrl+2` | Changes / Files tab |
| `Ctrl+O` | Open folder |
| `Ctrl+Q` | Quit |

## Layout

| File | Purpose |
|---|---|
| `src/doc.rs` | Unified diff model; layouts, folds, word diff, cards |
| `src/syntax.rs` | Language detection and tree-sitter highlighting |
| `src/highlight.rs` | Merges syntax colors with diff/search/selection highlights |
| `src/git.rs` | Status, baselines, turn snapshots (libgit2) |
| `src/agent.rs` | Claude Code hook handler, turn and edit log, hook installer |
| `src/summarize.rs` | AI summaries via the local `claude` CLI, with cache |
| `src/tree.rs` | File tree |
| `src/workspace.rs` | Window state: navigation, selection, search, watching |
| `src/workspace/ui.rs` | Rendering |
| `src/chrome.rs` | Title bar and resize edges |
| `src/launcher.rs`, `src/recent.rs` | Start screen and recent projects |
| `src/theme.rs`, `src/fonts.rs` | Colors, metrics, bundled fonts |
| `src/paths.rs` | Per-platform config/cache folders, finding `claude` |
| `src/snapshot.rs` | Dev tool: headless render to PNG |

## Development

```sh
cargo test
# Render the UI headlessly to a PNG after scripted steps:
cargo run --features snapshot -- --snapshot <repo> out.png \
  codelens::NextFile 'keys:ctrl-f t o d o' 'append:src/a.rs=// live edit' wait:2
```

## Roadmap

1. ~~Viewer, git diff, diff/full toggle~~
2. Navigation: LSP Ctrl+click / go-to-definition, back/forward history,
   Search Everywhere, find usages
3. ~~Agent: per-turn snapshots, edit reasons via hooks, AI summary cards~~
4. Claude Code IDE integration (MCP over local WebSocket)
