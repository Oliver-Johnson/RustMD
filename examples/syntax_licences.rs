//! Prints, as Markdown, the licences of the syntax definitions and colour themes that RustMD
//! builds in through two-face. packaging/notices.sh adds them to THIRD-PARTY-NOTICES.md for the
//! release downloads:
//!
//!     cargo run --example syntax_licences
//!
//! It's an example rather than part of RustMD, so the licence texts stay out of the program.

fn main() {
    let listing = two_face::acknowledgement::listing();
    let mut md = String::new();
    for (heading, licences) in [
        ("Syntax definitions", listing.for_syntaxes()),
        ("Colour themes", listing.for_themes()),
    ] {
        md.push_str(&format!("### {heading}\n\n"));
        for licence in licences {
            // Four backticks, so a licence text with a ``` fence in it can't end the block early.
            md.push_str(&format!(
                "#### {}\n\n````text\n{}\n````\n\n",
                licence.rel_path.display(),
                licence.text.trim_end()
            ));
        }
    }
    print!("{md}");
}
