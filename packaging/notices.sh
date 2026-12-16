#!/usr/bin/env bash
# Writes THIRD-PARTY-NOTICES.md for the release downloads: the licences of everything that
# others wrote and RustMD builds in. CI runs it before packaging. To run it yourself you need
# cargo-about (cargo install cargo-about --features cli) and Python 3.
#
#   packaging/notices.sh              writes dist/THIRD-PARTY-NOTICES.md
#   packaging/notices.sh <file>       writes <file>
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-dist/THIRD-PARTY-NOTICES.md}"
mkdir -p "$(dirname "$out")"

# latex-rust's folder has the STIX Two Math font's licence and a NOTICE file that has to go
# with copies of its colour table. Neither is in the crate's own licence list.
latex_rust=$(cargo metadata --format-version 1 --locked | "${PYTHON:-python3}" -c '
import json, os, sys
packages = json.load(sys.stdin)["packages"]
print(next(os.path.dirname(p["manifest_path"]) for p in packages if p["name"] == "latex-rust"))
')

# A file's text in a code block. Four backticks, so a ``` fence in the text can't end it early.
fenced() {
    printf '````text\n'
    cat "$1"
    [[ -z $(tail -c1 "$1") ]] || echo
    printf '````\n\n'
}

{
    cat <<'EOF'
# Third-party notices

RustMD is licensed under the MIT licence or the Apache License 2.0, at your option (see
LICENSE-MIT and LICENSE-APACHE). It includes work by others, under the licences below:

- [Rust crates](#rust-crates), including the fonts that come with egui
- [STIX Two Math and the dvips colour names](#stix-two-math-and-the-dvips-colour-names),
  through latex-rust
- [Syntax definitions and colour themes](#syntax-definitions-and-colour-themes), through
  two-face

The icon uses the Markdown mark, which is in the public domain.

EOF
    cargo about generate --locked -c packaging/about.toml packaging/about.hbs

    cat <<'EOF'
## STIX Two Math and the dvips colour names

latex-rust draws maths with the STIX Two Math font and names colours with a table taken from
LaTeX. This is latex-rust's NOTICE file, followed by the font's licence.

EOF
    fenced "$latex_rust/NOTICE"
    printf '### SIL Open Font License 1.1 (STIX Two Math)\n\n'
    fenced "$latex_rust/fonts/stix-two-math/OFL.txt"

    cat <<'EOF'
## Syntax definitions and colour themes

two-face provides the language definitions and themes for code colouring. Most of them were
collected by the [bat](https://github.com/sharkdp/bat) project.

EOF
    cargo run --quiet --locked --example syntax_licences
} > "$out"

echo "Wrote $out ($(wc -c < "$out") bytes)"
