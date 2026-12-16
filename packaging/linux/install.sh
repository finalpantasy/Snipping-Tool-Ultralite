#!/bin/sh
# Installs Snipping Tool UL for the current user: binary in ~/.local/bin,
# menu entry and icon under ~/.local/share. No root needed.
# Remove with: sh install.sh --uninstall
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$bin/snipping-tool-ul" "$data/applications/snipping-tool-ul.desktop" \
        "$data/icons/hicolor/256x256/apps/snipping-tool-ul.png"
    echo "Removed Snipping Tool UL."
    exit 0
fi
mkdir -p "$bin" "$data/applications" "$data/icons/hicolor/256x256/apps"
install -m 755 "$here/snipping-tool-ul" "$bin/snipping-tool-ul"
install -m 644 "$here/snipping-tool-ul.png" "$data/icons/hicolor/256x256/apps/snipping-tool-ul.png"
sed "s|^Exec=.*|Exec=$bin/snipping-tool-ul|" "$here/snipping-tool-ul.desktop" \
    > "$data/applications/snipping-tool-ul.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$data/applications" || true
echo "Installed. Open Snipping Tool UL from your app menu, or run: $bin/snipping-tool-ul"
case "${XDG_SESSION_TYPE:-}" in
    wayland) echo "Note: this beta captures on X11 (Xorg) sessions only, not Wayland." ;;
esac
