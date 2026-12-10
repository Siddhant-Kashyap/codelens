<div align="center">

# codelens

**A fast, read-first code viewer for reviewing what AI agents change.**

Native Rust · GPU-rendered · Linux, macOS and Windows

[![CI](https://github.com/Siddhant-Kashyap/codelens/actions/workflows/ci.yml/badge.svg)](https://github.com/Siddhant-Kashyap/codelens/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Siddhant-Kashyap/codelens)](https://github.com/Siddhant-Kashyap/codelens/releases/latest)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)

<img src="docs/screenshot.png" alt="codelens showing an agent's turn: the prompt, the edit with the agent's explanation, and AI summaries" width="900">

</div>

When an agent writes your code, your job shifts from typing to **reading and
reviewing**. Editors are built for typing. codelens is built for reading: it
shows exactly what changed, why the agent changed it, and what the code does.

## Install

**macOS** (Homebrew): installs **codelens.app** into Applications (Launchpad,
Spotlight) plus the `codelens` command

```sh
brew install --cask siddhant-kashyap/tap/codelens
```

**macOS and Linux, command line only** (Homebrew)

```sh
brew install siddhant-kashyap/tap/codelens
```

**Debian / Ubuntu** and **Fedora / openSUSE**: download the `.deb` or `.rpm`
from the [latest release](https://github.com/Siddhant-Kashyap/codelens/releases/latest), then

```sh
sudo apt install ./codelens-*.deb     # Debian, Ubuntu
sudo dnf install ./codelens-*.rpm     # Fedora
```

**Any Linux** (no root): extract the release tarball into `~/.local`, which
also adds codelens to your app menu:

```sh
tar -xzf codelens-*-linux-x86_64.tar.gz --strip-components=1 -C ~/.local
```

**Windows** ([Scoop](https://scoop.sh))

```powershell
scoop bucket add codelens https://github.com/Siddhant-Kashyap/scoop-bucket
scoop install codelens
```

or download the `.zip` from the [latest release](https://github.com/Siddhant-Kashyap/codelens/releases/latest).

**macOS app, manual download**: the release also has
`codelens-*-macos-universal-app.zip`. It is not notarized by Apple yet, so on
first launch right-click the app → **Open** (the Homebrew cask avoids this).

**From source** (any platform, Rust required; see [CONTRIBUTING](CONTRIBUTING.md#building) for Linux packages):

```sh
cargo install --git https://github.com/Siddhant-Kashyap/codelens
```

## Use

```sh
codelens                         # start screen: recent projects + Open Folder…
codelens ~/my/project            # open a project
codelens install-hooks ~/my/project   # optional: record Claude Code turns (below)
```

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

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md)
for building, testing and the headless screenshot tool, and please follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

## Roadmap

1. ~~Viewer, git diff, diff/full toggle~~
2. Navigation: LSP Ctrl+click / go-to-definition, back/forward history,
   Search Everywhere, find usages
3. ~~Agent: per-turn snapshots, edit reasons via hooks, AI summary cards~~
4. Claude Code IDE integration (MCP over local WebSocket)

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

The bundled fonts keep their own licenses: JetBrains Mono (Apache-2.0) and
Inter (SIL Open Font License 1.1), in [`assets/fonts/`](assets/fonts/).

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or
conditions.
