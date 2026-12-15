#!/usr/bin/env bash
# Builds an optimised rustmd into ./dist (the Linux counterpart of build.ps1).
#
#   ./build.sh                  OpenGL (glow), the default: smaller and lighter
#   ./build.sh --backend wgpu   Vulkan, for machines without a working OpenGL driver
set -euo pipefail
cd "$(dirname "$0")"

backend=glow
case "${1:-}" in
    "") ;;
    --backend) backend="${2:?--backend needs glow or wgpu}" ;;
    *) echo "Usage: ./build.sh [--backend glow|wgpu]" >&2; exit 2 ;;
esac
case "$backend" in
    glow) features=() out=dist/rustmd ;;
    wgpu) features=(--no-default-features --features wgpu) out=dist/rustmd-wgpu ;;
    *) echo "Unknown backend: $backend (use glow or wgpu)" >&2; exit 2 ;;
esac

command -v cargo >/dev/null || { echo "cargo not found. On Arch: sudo pacman -S rustup && rustup default stable" >&2; exit 1; }

cargo build --release "${features[@]}"

target_dir="${CARGO_TARGET_DIR:-target}"
mkdir -p dist
cp "$target_dir/release/rustmd" "$out"
awk -v f="$out" -v b="$(stat -c %s "$out")" 'BEGIN { printf "Built %s (%.1f MB)\n", f, b / 1048576 }'
