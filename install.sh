#!/usr/bin/env bash
# Installs RustMD for the current user, with no root needed (the Linux counterpart of
# install.ps1):
#   - in a copy of the source code, builds it first with build.sh
#   - copies rustmd to ~/.local/bin/rustmd, from this folder in a download, or from dist/ in
#     the source code
#   - adds RustMD to the app launcher and the "Open with" menu for Markdown files
#     (rustmd --register writes ~/.local/share/applications/rustmd.desktop and its icon)
#
#   ./install.sh                  install, or update the installed copy (building it first in
#                                 the source code)
#   ./install.sh --backend wgpu   build and install the Vulkan version (source code only)
#   ./install.sh --no-build       install what's already in dist/, without building
#   ./install.sh --uninstall
set -euo pipefail
cd "$(dirname "$0")"

bin_dir="$HOME/.local/bin"
installed="$bin_dir/rustmd"
settings="${XDG_DATA_HOME:-$HOME/.local/share}/rustmd"

uninstall=false build=true backend=glow
while [[ $# -gt 0 ]]; do
    case "$1" in
        --uninstall) uninstall=true ;;
        --no-build) build=false ;;
        --backend) backend="${2:?--backend needs glow or wgpu}"; shift ;;
        *) echo "Usage: ./install.sh [--backend glow|wgpu] [--no-build] | --uninstall" >&2; exit 2 ;;
    esac
    shift
done

if $uninstall; then
    if [[ -x "$installed" ]]; then
        "$installed" --unregister
    fi
    rm -f "$installed"
    echo "RustMD is uninstalled. (Settings stay in $settings; delete that folder to remove them too.)"
    exit 0
fi

# build.sh names its output after the backend: rustmd or rustmd-wgpu.
case "$backend" in
    glow) name=rustmd ;;
    wgpu) name=rustmd-wgpu ;;
    *) echo "Unknown backend: $backend (use glow or wgpu)" >&2; exit 2 ;;
esac

# The source code has Cargo.toml beside this script; a download has rustmd instead.
if [[ -f Cargo.toml ]]; then
    built="dist/$name"
    if $build; then
        ./build.sh --backend "$backend"
    fi
    if [[ ! -f "$built" ]]; then
        echo "There's no $built. Run ./install.sh without --no-build to build it." >&2
        exit 1
    fi
else
    built="$name"
    if [[ ! -f "$built" ]]; then
        hint=""
        [[ "$backend" == glow ]] || hint=" The download has only the OpenGL version; for wgpu, build RustMD from its source code."
        echo "There's no $name in this folder.$hint" >&2
        exit 1
    fi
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
