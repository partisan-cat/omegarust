#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts the editor in ~/.local, or takes it away again (--remove).
set -eu
cd "$(dirname "$0")"
# whose program it is; empty: OmegaQ as it is
id="{id}"
name="${id:-omegaq-editor}"
bin="$HOME/.local/bin"
share="${XDG_DATA_HOME:-$HOME/.local/share}"
desktop="$share/applications/$name.desktop"
icon="$share/icons/hicolor/256x256/apps/$name.png"
if [ -z "$id" ]; then
    files="$bin"
    program="$bin/omegaq-editor"
else
    # it has files beside the program, and other customers' can be on this computer
    files="$HOME/.local/lib/$id"
    program="$files/omegaq-editor"
fi
if [ "${1:-}" = "--remove" ]; then
    if [ -z "$id" ]; then
        rm -f "$bin/omegaq-editor" "$bin/omegaq" "$share/mime/packages/omegaq.xml"
    else
        # what the program keeps is elsewhere, in ~/.config
        rm -f "$bin/$id" "$files/omegaq-editor" "$files/omegaq" "$files/customer.zip" "$files/install.sh" \
            "$files/LICENSE.txt" "$files/THIRD-PARTY.txt" "$files/READ ME FIRST.txt" "$files/omegaq-editor.png" \
            "$files/omegaq-editor.desktop" "$files/omegaq.xml" "$files"/*.omegaq-old
        cd "$HOME"
        rmdir "$files" 2> /dev/null || true
    fi
    rm -f "$desktop" "$icon"
else
    mkdir -p "$bin" "$files" "$share/applications" "$share/icons/hicolor/256x256/apps" "$share/mime/packages"
    install -m 755 omegaq-editor omegaq "$files"
    if [ -n "$id" ]; then
        # all of them: the program updates itself in that folder
        install -m 644 customer.zip LICENSE.txt THIRD-PARTY.txt "READ ME FIRST.txt" omegaq-editor.png \
            omegaq-editor.desktop omegaq.xml "$files"
        install -m 755 install.sh "$files"
        ln -sf "$program" "$bin/$id"
    fi
    install -m 644 omegaq-editor.png "$icon"
    install -m 644 omegaq.xml "$share/mime/packages"
    # menus do not always know ~/.local/bin
    sed -e "s|^Exec=omegaq-editor|Exec=\"$program\"|" -e "s|omegaq-editor$|$name|" omegaq-editor.desktop > "$desktop"
fi
command -v update-mime-database > /dev/null && update-mime-database "$share/mime" || true
command -v update-desktop-database > /dev/null && update-desktop-database "$share/applications" || true
echo Done.
