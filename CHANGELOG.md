# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.5.0] - 2026-12-14

### Added

- Search everywhere: `Ctrl+P` (or `Ctrl+Shift+F`, or the search button on the
  left) finds files and code across the project. Type part of a name,
  `file:120` for a line, or paste a snippet; Enter opens the file with the
  match selected, unfolding it if needed. Definitions and changed files are
  listed first. In a pull request it searches the PR's version of the code.

## [0.4.2] - 2026-12-11

### Fixed

- Changing the color theme no longer freezes the window, most noticeably on
  macOS. The list of installed themes is now read once in the background
  instead of on every preview and every pick.

## [0.4.1] - 2026-12-11

### Fixed

- Long lines can be scrolled sideways in split view: both sides move
  together with a trackpad, Shift+wheel, or `←` `→` (`H` `L`). Before, they
  were cut off, and sideways scrolling moved the code up and down instead.
- Unified view scrolls sideways to the end of the longest line, not just as
  far as the first lines on screen reached.

## [0.4.0] - 2026-12-11

### Added

- Pull request view: Shift+P (or the pull request button on the left) lists
  the repository's open GitHub pull requests; pick one, or type any PR
  number, including merged ones. Its diff opens side by side, exactly as
  GitHub shows it (the PR's head against where it branched off), with blame
  for both sides. Lists PRs with the GitHub CLI (`gh`) if installed; fetching
  needs only git. Your branches and working copy are never touched.

### Changed

- Explain on long files (over 400 lines) now explains what is on screen and
  the code around it, instead of only the top of the file. Scroll further and
  press E again ("Explain this part") to add the next part; every part
  explained so far is kept and shown when the file is reopened.

## [0.3.0] - 2026-12-10

### Added
- Works with any terminal AI. Explain uses Claude Code, Codex, Gemini CLI,
  Cursor Agent, opencode, Qwen Code or any command (`codelens.ai.command`).
- Turns without hooks: a burst of edits after a quiet spell is a turn
  (`codelens.turns.auto`). `codelens turn start|end` for tools with hooks,
  such as Codex's `notify`.
- Explain cards show, briefly, the data flow of the file, what goes in and
  out of each block, and where each block is used in the project.

## [0.2.0] - 2026-12-10

### Added
- Split diff: old and new side by side, next to the unified view. Switch with
  `S`, the Unified / Split control, or `diffEditor.renderSideBySide`.
- Tabs: opening a file adds a tab instead of replacing the current one; each
  tab remembers its scroll position. Close with ×, middle-click or `Ctrl+W`.
- Line blame: click a line to see who last changed it, when, in which commit,
  and any `Co-authored-by` names. Uncommitted lines say so.
- Markdown preview: `.md` files open rendered (headings, lists, task lists,
  tables, quotes, highlighted code blocks, local images, README-style HTML).
  Changed blocks are marked in the margin. Links open in the browser, or in
  codelens for files in the project. `P` or the Preview button toggles it.
- Light theme, **codelens Daylight**, alongside the dark **codelens Midnight**.
- VS Code color themes: themes installed in VS Code, Cursor, Windsurf or
  VSCodium appear automatically; `codelens install-theme FILE.vsix` (or
  **Install Theme from VSIX…**) adds more. `codelens themes` lists them.
- Theme picker (`Ctrl+K Ctrl+T`) with live preview.
- Settings screen (gear button, bottom left, or `Ctrl+,`) and a theme button
  (palette icon).
- `settings.json` in VS Code's format (`Ctrl+,`), applied on save: theme,
  following the system light/dark mode, editor and UI fonts and sizes, line
  height, tab size, line numbers, default view, and `files.exclude`.

## [0.1.2]

### Fixed
- macOS: the Dock showed a generic icon when codelens was installed with
  Homebrew or `cargo install`; it now shows the codelens icon.

## [0.1.1]

### Fixed
- macOS: text was not drawn (the macOS text renderer was not compiled in).

## [0.1.0]

First public release.

### Review
- Changes sidebar with per-file `+/−` counts; generated files (lockfiles,
  minified files) listed last and collapsed.
- Diff and Full views of the same file, switching with `D` while keeping your
  place; word-level highlights inside modified lines.
- Live refresh while files change on disk.
- Syntax highlighting for TypeScript/TSX, JavaScript/JSX, Python, Rust, Go,
  Java, CSS, HTML and JSON.
- Find in file, mouse selection and copy, file explorer.

### Agents
- Claude Code hooks (`codelens install-hooks`): per-turn snapshots with a
  "This turn" view, and the agent's explanation shown above each edit.
- Explain: file and block summaries from the local `claude` CLI, cached.

### Platforms
- Linux (Wayland and X11, with its own title bar on GNOME), macOS, Windows.
- Start screen with recent projects; bundled fonts.

[Unreleased]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.5.0...HEAD
[0.5.0]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.4.2...v0.5.0
[0.4.2]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/Siddhant-Kashyap/codelens/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/Siddhant-Kashyap/codelens/releases/tag/v0.1.0
