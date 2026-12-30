#!/bin/sh
# Builds Marea and puts it in the applications menu, with its icon, for this user only.
# `./install.sh --remove` takes it away again.
set -eu
cd "$(dirname "$0")"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin/swell-marea"
entry="$data/applications/swell-marea.desktop"
icon="$data/icons/hicolor/scalable/apps/swell-marea.svg"
small="$data/icons/hicolor/256x256/apps/swell-marea.png"

if [ "${1:-}" = --remove ]; then
    rm -f "$bin" "$entry" "$icon" "$small"
else
    cargo build --release
    install -Dm755 "${CARGO_TARGET_DIR:-target}/release/swell-marea" "$bin"
    install -Dm644 data/swell-marea.svg "$icon"
    install -Dm644 data/swell-marea.png "$small"
    mkdir -p "$(dirname "$entry")"
    # The menu may not look for programs in ~/.local/bin.
    sed "s|^Exec=.*|Exec=\"$bin\"|" data/swell-marea.desktop > "$entry"
fi
# The desktop finds out by itself, only later.
update-desktop-database "$data/applications" 2>/dev/null || true
gtk-update-icon-cache -qtf "$data/icons/hicolor" 2>/dev/null || true
