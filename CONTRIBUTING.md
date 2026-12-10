# Contributing to codelens

Thanks for your interest! Bug reports, ideas and pull requests are welcome.

## Reporting bugs and asking for features

Use [GitHub issues](https://github.com/Siddhant-Kashyap/codelens/issues). For
bugs, include your OS and desktop (e.g. "Ubuntu 24.04, GNOME on Wayland"), the
codelens version (`codelens --version`) and steps to reproduce. Run with
`RUST_LOG=codelens=debug codelens ...` to get logs.

Security problems: see [SECURITY.md](SECURITY.md) instead of opening an issue.

## Building

You need a recent stable Rust (`rustup update stable`).

On Linux also install the windowing and font libraries:

```sh
# Debian / Ubuntu
sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libvulkan-dev libx11-xcb-dev libfontconfig-dev libfreetype-dev
# Fedora
sudo dnf install libxkbcommon-devel libxkbcommon-x11-devel wayland-devel \
  vulkan-loader-devel libxcb-devel fontconfig-devel freetype-devel
```

Then:

```sh
cargo run -- /path/to/some/repo
```

## Before opening a pull request

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs the same checks on Linux, macOS and Windows.

For UI changes, attach a screenshot. You can render one headlessly:

```sh
cargo run --features snapshot -- --snapshot /path/to/repo out.png codelens::NextFile
```

Steps after the output path run in order: action names (`codelens::ToggleMode`),
`keys:ctrl-f t o d o`, `append:<file>=<text>` (to test live refresh) and
`wait:<seconds>`.

## Code layout

See the table in the [README](README.md#layout). In short: `doc.rs` is the
diff model and has no UI code; `workspace.rs` holds window state and behavior;
`workspace/ui.rs` renders it.

## Guidelines

- Keep codelens fast: no blocking work on the UI thread (use background tasks
  as `workspace.rs` does for loading and git).
- Add tests for logic changes (diff model, git, hooks, parsing).
- Keep pull requests focused; one change per PR is easiest to review.

## License

By contributing, you agree that your contributions are dual-licensed under
MIT OR Apache-2.0, like the rest of the project, without additional terms.
