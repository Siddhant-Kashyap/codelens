#!/usr/bin/env sh
# Builds codelens and installs it for the current user:
#   ~/.local/bin/codelens, an app-menu entry and an icon.
set -eu
cd "$(dirname "$0")"
cargo build --release
BIN="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$BIN" "$DATA/applications" "$DATA/icons/hicolor/scalable/apps"
# Replace atomically so a running copy keeps working.
cp target/release/codelens "$BIN/codelens.new" && mv -f "$BIN/codelens.new" "$BIN/codelens"
cp packaging/codelens.svg "$DATA/icons/hicolor/scalable/apps/codelens.svg"
sed "s|^Exec=codelens|Exec=$BIN/codelens|" packaging/codelens.desktop > "$DATA/applications/codelens.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$DATA/applications" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$DATA/icons/hicolor" 2>/dev/null || true
echo "Installed $BIN/codelens"
case ":$PATH:" in *":$BIN:"*) ;; *) echo "Note: add $BIN to your PATH";; esac
