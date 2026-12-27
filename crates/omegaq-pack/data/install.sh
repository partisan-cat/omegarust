#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts OmegaQ's editor in ~/.local, or takes it away again (--remove).
set -eu
cd "$(dirname "$0")"
bin="$HOME/.local/bin"
share="${XDG_DATA_HOME:-$HOME/.local/share}"
if [ "${1:-}" = "--remove" ]; then
    rm -f "$bin/omegaq-editor" "$bin/omegaq" "$share/applications/omegaq-editor.desktop" \
        "$share/icons/hicolor/256x256/apps/omegaq-editor.png" "$share/mime/packages/omegaq.xml"
else
    mkdir -p "$bin" "$share/applications" "$share/icons/hicolor/256x256/apps" "$share/mime/packages"
    install -m 755 omegaq-editor omegaq "$bin"
    install -m 644 omegaq-editor.png "$share/icons/hicolor/256x256/apps"
    install -m 644 omegaq.xml "$share/mime/packages"
    # menus do not always know ~/.local/bin
    sed "s|^Exec=omegaq-editor|Exec=\"$bin/omegaq-editor\"|" omegaq-editor.desktop > "$share/applications/omegaq-editor.desktop"
fi
command -v update-mime-database > /dev/null && update-mime-database "$share/mime" || true
command -v update-desktop-database > /dev/null && update-desktop-database "$share/applications" || true
echo Done.
