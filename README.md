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
- **Agent turns**, with any terminal AI: the sidebar switches between *This turn*
  (only the latest round of edits) and *Since commit*. With no setup, a burst of
  edits after a quiet spell counts as a turn. With Claude Code hooks (below) turns
  are exact, the sidebar shows the prompt, and each edit carries the agent's own
  explanation as an **AGENT** card above the code it wrote. Other tools can mark
  turns with `codelens turn start` / `codelens turn end`.
- **Explain** (`E`): asks the AI command-line tool you already use (Claude Code,
  Codex, Gemini CLI, Cursor Agent, opencode, Qwen Code, or any command; no API key)
  for a short summary of the file and of each block, shown as **AI** cards in the
  code. Each card says what the block does, what goes in and comes out, and where
  it is used in the project (found by search, not guessed). Results are cached in
  the platform cache folder (`~/.cache/codelens`, `~/Library/Caches/codelens`,
  `%LOCALAPPDATA%\codelens`), so reopening unchanged code is instant.
- **Search everywhere** (`Ctrl+P`): one box for file names and code across the
  project. Type a name, `file:120`, or paste a whole snippet (indentation doesn't
  matter); `Enter` opens it with the match selected. Definitions and changed files
  come first. No index to build: files are searched in memory on every core, and
  in a pull request the PR's version of the code is searched.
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

### Other AI tools

Without hooks, codelens detects turns by itself while it is open. To mark turns
exactly, have your tool run `codelens turn start` when it begins and
`codelens turn end` when it finishes. For Codex, in `~/.codex/config.toml`:

```toml
notify = ["codelens", "turn", "end"]
```

## Keys

On macOS, `Ctrl` shortcuts below are `Cmd`.

| Key | Action |
|---|---|
| `D` | Toggle Diff / Full |
| `P` | Markdown: rendered preview / source |
| `S` | Diff: unified / split (side by side) |
| `Ctrl+W` | Close the current tab |
| `Shift+P` | Open a GitHub pull request: pick from the open ones, or type any PR number |
| Click a line | Show who last changed it: author, co-authors, when, commit |
| `N` / `F7` | Next change (continues into the next file) |
| `Shift+N` / `Shift+F7` | Previous change |
| `]` / `Alt+↓` | Next changed file |
| `[` / `Alt+↑` | Previous changed file |
| `T` | This turn / Since commit |
| `E` | Explain this file (AI summary); long files are explained by the part on screen, press again further down for more |
| `A` | Show / hide cards |
| `Ctrl+P` or `Ctrl+Shift+F` | Search files and code in the whole project (starts from the selected code) |
| `Ctrl+F` or `/` | Find (`Enter` / `Shift+Enter` to step, `Esc` to close) |
| `Ctrl+C`, `Ctrl+A` | Copy selection, select all |
| `J` `K` / `↑` `↓`, `Space` / `PgDn`, `Home` / `End` | Scroll |
| `H` `L` / `←` `→`, or Shift+wheel | Scroll sideways (in split view both sides move together) |
| `R` | Refresh |
| `Ctrl+1` / `Ctrl+2` | Changes / Files tab |
| `Ctrl+O` | Open folder |
| `Ctrl+K Ctrl+T` | Color theme (type to filter, `↑` `↓` to preview, `Enter` to keep) |
| `Ctrl+,` | Settings (also the gear, bottom left) |
| `Ctrl+Q` | Quit |

## Themes and settings

codelens has a dark theme (**codelens Midnight**) and a light one
(**codelens Daylight**), and it uses **VS Code color themes**: any theme
installed in VS Code, Cursor, Windsurf or VSCodium shows up in the theme
picker (`Ctrl+K Ctrl+T`), including VS Code's own (Dark Modern, Light+,
Monokai, Solarized, …). To add a theme without an editor, download its
`.vsix` (for example from [Open VSX](https://open-vsx.org)) and run:

```sh
codelens install-theme Dracula.vsix
codelens themes            # list every theme codelens can use
```

or use **Install Theme from VSIX…** in the app menu. codelens reads a
theme's colors and token colors; it doesn't run extension code, so other
kinds of VS Code extensions aren't supported.

The **gear** at the bottom of the left bar (or `Ctrl+,`) opens Settings, and
the **palette** next to it opens the theme picker. Settings are stored in
`settings.json`, in the same format and with the same names as VS Code's, so
you can copy settings across; edits to the file apply as soon as you save.

| Setting | Default | |
|---|---|---|
| `workbench.colorTheme` | `"codelens Midnight"` | Theme name |
| `window.autoDetectColorScheme` | `false` | Follow the system light/dark mode, using… |
| `workbench.preferredDarkColorTheme` | `"codelens Midnight"` | …this theme when dark |
| `workbench.preferredLightColorTheme` | `"codelens Daylight"` | …and this one when light |
| `editor.fontFamily` | `"JetBrains Mono"` | First installed font in the list is used |
| `editor.fontSize` | `13.5` | |
| `editor.lineHeight` | `0` | `0` automatic, below `8` a multiple of the font size, else pixels |
| `codelens.ui.fontFamily` | `"Inter"` | Font for the interface |
| `codelens.ui.fontSize` | `13` | |
| `editor.tabSize` | `4` | Columns per tab |
| `editor.lineNumbers` | `"on"` | `"on"` or `"off"` |
| `codelens.defaultView` | `"diff"` | `"diff"` or `"full"` |
| `files.exclude` | `{}` | Glob patterns to hide from the file tree, e.g. `{ "**/dist": true }` |
| `diffEditor.renderSideBySide` | `false` | Split (side-by-side) diff instead of unified |
| `codelens.ai.command` | `""` | AI tool for Explain: empty for the first installed, a name (`claude`, `codex`, `gemini`, `cursor-agent`, `opencode`, `qwen`), or any command reading the prompt on stdin (`{prompt}` passes it as an argument) |
| `codelens.turns.auto` | `true` | Detect turns from bursts of edits when no hooks are set up |

The file is at `~/.config/codelens/settings.json` on Linux,
`~/Library/Application Support/codelens/settings.json` on macOS and
`%APPDATA%\codelens\settings.json` on Windows.

## Layout

| File | Purpose |
|---|---|
| `src/doc.rs` | Unified diff model; layouts, folds, word diff, cards |
| `src/syntax.rs` | Language detection and tree-sitter highlighting |
| `src/find.rs` | Project-wide search of file names and code |
| `src/highlight.rs` | Merges syntax colors with diff/search/selection highlights |
| `src/git.rs` | Status, baselines, turn snapshots (libgit2) |
| `src/agent.rs` | Claude Code hook handler, turn and edit log, hook installer |
| `src/summarize.rs` | Explain: prompt, reply parsing, cache |
| `src/ai.rs` | Running AI command-line tools (Claude Code, Codex, Gemini CLI, …) |
| `src/usages.rs` | Where explained functions are used across the project |
| `src/tree.rs` | File tree |
| `src/workspace.rs` | Window state: navigation, selection, search, watching |
| `src/workspace/ui.rs` | Rendering |
| `src/chrome.rs` | Title bar and resize edges |
| `src/launcher.rs`, `src/recent.rs` | Start screen and recent projects |
| `src/theme.rs`, `src/fonts.rs` | Palettes (built-in themes), metrics, bundled fonts |
| `src/vscode_theme.rs` | Finding and loading VS Code themes; `.vsix` install |
| `src/settings.rs`, `src/jsonc.rs` | `settings.json` (VS Code format) |
| `src/workspace/theme_picker.rs` | Color theme picker |
| `src/paths.rs` | Per-platform config/cache folders, finding `claude` |
| `src/snapshot.rs` | Dev tool: headless render to PNG |

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md)
for building, testing and the headless screenshot tool, and please follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

### Releasing

Work lands on `dev`; `master` is what's released. Bump the version in
`Cargo.toml` and `CHANGELOG.md` on `dev`, merge `dev` into `master` with a pull
request, then run `scripts/release.sh X.Y.Z`. The script tags `master` only if
it carries that version and CI passed on it; the release build refuses any tag
that doesn't match `Cargo.toml`. Homebrew and Scoop pick up the new release
within the hour.

## Roadmap

1. ~~Viewer, git diff, diff/full toggle~~
2. Navigation: LSP Ctrl+click / go-to-definition, back/forward history,
   ~~Search Everywhere~~, find usages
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
