#!/usr/bin/env bash
# Installs RustMD for the current user, with no root needed (the Linux counterpart of
# install.ps1):
#   - copies rustmd to ~/.local/bin/rustmd, from this folder in a download, or from dist/
#     after building
#   - adds RustMD to the app launcher and the "Open with" menu for Markdown files
#     (rustmd --register writes ~/.local/share/applications/rustmd.desktop and its icon)
#
#   ./build.sh               build first (not needed in a download)
#   ./install.sh             install, or update the installed copy
#   ./install.sh --uninstall
set -euo pipefail
cd "$(dirname "$0")"

bin_dir="$HOME/.local/bin"
installed="$bin_dir/rustmd"
settings="${XDG_DATA_HOME:-$HOME/.local/share}/rustmd"

if [[ "${1:-}" == "--uninstall" ]]; then
    if [[ -x "$installed" ]]; then
        "$installed" --unregister
    fi
    rm -f "$installed"
    echo "RustMD is uninstalled. (Settings stay in $settings; delete that folder to remove them too.)"
    exit 0
elif [[ -n "${1:-}" ]]; then
    echo "Usage: ./install.sh [--uninstall]" >&2
    exit 2
fi

if [[ -f rustmd ]]; then
    built=rustmd
elif [[ -f dist/rustmd ]]; then
    built=dist/rustmd
else
    echo "There's no rustmd in this folder or in dist/. Build it first with ./build.sh" >&2
    exit 1
fi

mkdir -p "$bin_dir"
# Copy then rename, so updating works even while RustMD is running.
cp "$built" "$installed.new"
chmod 755 "$installed.new"
mv -f "$installed.new" "$installed"

# Points "Open with" and the launcher at the installed copy rather than the build folder.
"$installed" --register

echo "Installed RustMD to $installed"
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) echo "Note: $bin_dir isn't on your PATH, so to run 'rustmd' from a terminal, add it." ;;
esac
