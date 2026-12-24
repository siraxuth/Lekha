#!/bin/sh
# Install Lekha for the current user, no root needed. `install.sh --remove` takes it away again;
# notes and settings are never touched.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin
files="$bin/lekha $data/applications/lekha.desktop $data/mime/packages/lekha.xml $data/icons/hicolor/scalable/apps/lekha.svg $data/icons/hicolor/256x256/apps/lekha.png"
if [ "${1:-}" = --remove ]; then
    rm -f $files
else
    exe=${1:-$here/target/release/lekha}
    # Copy next to the old program, then swap, so a running copy is not disturbed.
    mkdir -p "$bin"
    install -m755 "$exe" "$bin/.lekha.new"
    mv -f "$bin/.lekha.new" "$bin/lekha"
    install -Dm644 "$here/packaging/lekha.xml" "$data/mime/packages/lekha.xml"
    install -Dm644 "$here/assets/icon.svg" "$data/icons/hicolor/scalable/apps/lekha.svg"
    install -Dm644 "$here/assets/icon-256.png" "$data/icons/hicolor/256x256/apps/lekha.png"
    mkdir -p "$data/applications"
    sed "s|^Exec=lekha|Exec=$bin/lekha|" "$here/packaging/lekha.desktop" > "$data/applications/lekha.desktop"
fi
update-desktop-database -q "$data/applications" 2>/dev/null || true
update-mime-database "$data/mime" 2>/dev/null || true
gtk-update-icon-cache -qtf "$data/icons/hicolor" 2>/dev/null || true
