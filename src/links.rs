//! Working out where a clicked link should go, plus the path and anchor helpers that needs.

use std::path::{Component, Path, PathBuf};

/// File extensions RustMD opens itself.
const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd", "mkdn", "mdwn"];

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| MARKDOWN_EXTENSIONS.iter().any(|m| e.eq_ignore_ascii_case(m)))
}

#[derive(Debug, PartialEq)]
pub enum LinkTarget {
    /// A web or mail link, for the default browser or mail app.
    External,
    /// A file or folder on disk, with the `#fragment` if there was one.
    Local { path: PathBuf, fragment: Option<String> },
    /// Any other scheme (`javascript:`, `ms-settings:`, custom app protocols ...). Not opened,
    /// because a document shouldn't be able to start other programs.
    Blocked,
}

/// Classifies a link from a document in `doc_dir`. A link starting with `/` is taken as
/// relative to `root` (the folder open in the sidebar), the way GitHub treats repo-root links.
pub fn classify_link(url: &str, doc_dir: &Path, root: &Path) -> LinkTarget {
    let url = url.trim();
    match scheme(url) {
        Some(s) if s.eq_ignore_ascii_case("http")
            || s.eq_ignore_ascii_case("https")
            || s.eq_ignore_ascii_case("mailto") =>
        {
            LinkTarget::External
        }
        Some(s) if s.eq_ignore_ascii_case("file") => {
            let (rest, fragment) = split_fragment(&url[5..]);
            match file_uri_path(rest) {
                Some(path) => LinkTarget::Local { path: normalize(&path), fragment },
                None => LinkTarget::Blocked,
            }
        }
        Some(_) => LinkTarget::Blocked,
        None => {
            let (rest, fragment) = split_fragment(url);
            let path = resolve_local_path(rest, doc_dir, root);
            LinkTarget::Local { path: normalize(&path), fragment }
        }
    }
}

#[cfg(windows)]
fn file_uri_path(rest: &str) -> Option<PathBuf> {
    let trimmed = rest.trim_start_matches('/');
    let path = if rest.starts_with("///") || is_drive_path(trimmed) {
        PathBuf::from(percent_decode(trimmed)) // file:///C:/docs/a.md
    } else {
        // file://server/share/a.md
        PathBuf::from(format!(r"\\{}", percent_decode(trimmed).replace('/', r"\")))
    };
    Some(path)
}

#[cfg(not(windows))]
fn file_uri_path(rest: &str) -> Option<PathBuf> {
    let path = if let Some(after_slashes) = rest.strip_prefix("//") {
        // `file:///abs` has an empty host and `file://localhost/abs` names this machine;
        // any other host is remote and not opened.
        let slash = after_slashes.find('/')?;
        let host = &after_slashes[..slash];
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            return None;
        }
        &after_slashes[slash..]
    } else if rest.starts_with('/') {
        rest
    } else {
        return None;
    };
    Some(PathBuf::from(percent_decode(path)))
}

#[cfg(windows)]
fn resolve_local_path(rest: &str, doc_dir: &Path, root: &Path) -> PathBuf {
    let rest = percent_decode(rest).replace('/', r"\");
    if is_drive_path(&rest) || rest.starts_with(r"\\") {
        PathBuf::from(rest)
    } else if let Some(from_root) = rest.strip_prefix('\\') {
        root.join(from_root)
    } else {
        doc_dir.join(rest)
    }
}

#[cfg(not(windows))]
fn resolve_local_path(rest: &str, doc_dir: &Path, root: &Path) -> PathBuf {
    let rest = percent_decode(rest);
    if rest.starts_with('/') {
        // Trim all leading slashes so `//etc/passwd` can't escape `root` via `Path::join`.
        root.join(rest.trim_start_matches('/'))
    } else {
        doc_dir.join(rest)
    }
}

/// The URL scheme, such as `https`. A single letter is a Windows drive (`C:`), not a scheme.
fn scheme(url: &str) -> Option<&str> {
    let end = url.find(':')?;
    let s = &url[..end];
    let valid = s.len() > 1
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some(s)
}

#[cfg(windows)]
fn is_drive_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Splits off `#fragment` and drops any `?query`.
fn split_fragment(url: &str) -> (&str, Option<String>) {
    let (rest, fragment) = match url.split_once('#') {
        Some((rest, f)) if !f.is_empty() => (rest, Some(percent_decode(f))),
        Some((rest, _)) => (rest, None),
        None => (url, None),
    };
    (rest.split('?').next().unwrap_or(rest), fragment)
}

/// Decodes `%XX` escapes. Invalid escapes are kept as they are.
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Removes `.` and `..` without touching the disk (so no `\\?\` prefixes from canonicalize).
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Turns a folder path into a `file://` URI prefix ending in `/`, for resolving image paths.
#[cfg(windows)]
pub fn file_uri_for_dir(dir: &Path) -> String {
    let s = dir.to_string_lossy().replace('\\', "/");
    let s = s.trim_end_matches('/');
    if let Some(unc) = s.strip_prefix("//") {
        format!("file://{unc}/") // \\server\share -> file://server/share/
    } else if s.starts_with('/') {
        format!("file://{s}/")
    } else {
        format!("file:///{s}/") // C:/docs -> file:///C:/docs/
    }
}

/// Turns a folder path into a `file://` URI prefix ending in `/`, for resolving image paths.
#[cfg(not(windows))]
pub fn file_uri_for_dir(dir: &Path) -> String {
    let s = dir.to_string_lossy();
    let s = s.trim_end_matches('/');
    if s.is_empty() {
        "file:///".to_owned() // `/` itself
    } else if s.starts_with('/') {
        format!("file://{s}/")
    } else {
        format!("file:///{s}/")
    }
}

/// GitHub-style anchor for a heading: lower case, punctuation dropped, spaces become `-`.
pub fn slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Gives every heading without an explicit `{#id}` the anchor GitHub would give it, by adding
/// `{#slug}` to the source. egui_commonmark can only jump to headings that have one, and most
/// documents link to headings by their GitHub anchors (`[Install](#install)`).
pub fn add_heading_anchors(src: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

    // The same options egui_commonmark parses with when jumping to headings and maths are on.
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_MATH;

    // (replace from, replace to, new text)
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut seen = std::collections::HashMap::<String, usize>::new();
    // (start of the heading, whether it already has an id, its text, end of its last inline)
    let mut current: Option<(usize, bool, String, usize)> = None;

    for (event, range) in Parser::new_ext(src, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { id, .. }) => {
                if let Some(id) = &id {
                    seen.insert(id.to_string(), 1);
                }
                current = Some((range.start, id.is_some(), String::new(), range.start));
            }
            Event::End(TagEnd::Heading(_)) => {
                let Some((start, has_id, text, inline_end)) = current.take() else { continue };
                let base = slug(&text);
                if has_id || base.is_empty() {
                    continue;
                }
                let n = seen.entry(base.clone()).or_insert(0);
                let anchor = if *n == 0 { base } else { format!("{base}-{n}") };
                *n += 1;
                let (from, to) = if src[start..].trim_start().starts_with('#') {
                    atx_tail(src, start, range.end)
                } else {
                    (inline_end, inline_end) // underlined (setext) heading: after its text
                };
                edits.push((from, to, format!(" {{#{anchor}}}")));
            }
            // GitHub's anchors include the source of inline maths: "Energy $E=mc^2$" is #energy-emc2.
            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) => {
                if let Some((_, _, text, end)) = &mut current {
                    text.push_str(&t);
                    *end = (*end).max(range.end);
                }
            }
            _ => {
                if let Some((_, _, _, end)) = &mut current {
                    *end = (*end).max(range.end);
                }
            }
        }
    }

    if edits.is_empty() {
        return src.to_owned();
    }
    let mut out = String::with_capacity(src.len() + edits.len() * 16);
    let mut last = 0;
    for (from, to, text) in edits {
        out.push_str(&src[last..from]);
        out.push_str(&text);
        last = to;
    }
    out.push_str(&src[last..]);
    out
}

/// The part of an ATX heading line after its text: trailing spaces and any closing `#`s.
/// The anchor replaces it, because pulldown-cmark only reads `{#id}` at the very end of
/// the line and the closing `#`s are only decoration.
fn atx_tail(src: &str, start: usize, end: usize) -> (usize, usize) {
    let line_end = src[start..end].find(['\r', '\n']).map_or(end, |i| start + i);
    let line = src[start..line_end].trim_end();
    let without_closing = line.trim_end_matches('#');
    let text = if without_closing.ends_with([' ', '\t']) { without_closing.trim_end() } else { line };
    (start + text.len(), start + line.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(path: &str, fragment: Option<&str>) -> LinkTarget {
        LinkTarget::Local { path: PathBuf::from(path), fragment: fragment.map(str::to_owned) }
    }

    #[cfg(windows)]
    #[test]
    fn classifies_links() {
        let doc = Path::new(r"C:\notes\guide");
        let root = Path::new(r"C:\notes");
        assert_eq!(classify_link("https://example.com", doc, root), LinkTarget::External);
        assert_eq!(classify_link("MAILTO:a@b.c", doc, root), LinkTarget::External);
        assert_eq!(classify_link("javascript:alert(1)", doc, root), LinkTarget::Blocked);
        assert_eq!(classify_link("ms-settings:privacy", doc, root), LinkTarget::Blocked);
        assert_eq!(classify_link("setup.md", doc, root), local(r"C:\notes\guide\setup.md", None));
        assert_eq!(
            classify_link("./sub/My%20Notes.md#first-steps", doc, root),
            local(r"C:\notes\guide\sub\My Notes.md", Some("first-steps"))
        );
        assert_eq!(classify_link("../README.md?plain=1", doc, root), local(r"C:\notes\README.md", None));
        assert_eq!(classify_link("/docs/a.md", doc, root), local(r"C:\notes\docs\a.md", None));
        assert_eq!(classify_link(r"D:\x\y.md", doc, root), local(r"D:\x\y.md", None));
        assert_eq!(classify_link("file:///D:/x/y%20z.md", doc, root), local(r"D:\x\y z.md", None));
        assert_eq!(classify_link("file://server/share/a.md", doc, root), local(r"\\server\share\a.md", None));
    }

    #[cfg(not(windows))]
    #[test]
    fn classifies_links() {
        let doc = Path::new("/home/me/notes/guide");
        let root = Path::new("/home/me/notes");
        assert_eq!(classify_link("https://example.com", doc, root), LinkTarget::External);
        assert_eq!(classify_link("MAILTO:a@b.c", doc, root), LinkTarget::External);
        assert_eq!(classify_link("javascript:alert(1)", doc, root), LinkTarget::Blocked);
        assert_eq!(classify_link("ms-settings:privacy", doc, root), LinkTarget::Blocked);
        assert_eq!(classify_link("setup.md", doc, root), local("/home/me/notes/guide/setup.md", None));
        assert_eq!(
            classify_link("./sub/My%20Notes.md#first-steps", doc, root),
            local("/home/me/notes/guide/sub/My Notes.md", Some("first-steps"))
        );
        assert_eq!(classify_link("../README.md?plain=1", doc, root), local("/home/me/notes/README.md", None));
        assert_eq!(classify_link("/docs/a.md", doc, root), local("/home/me/notes/docs/a.md", None));
        assert_eq!(classify_link("//etc/passwd", doc, root), local("/home/me/notes/etc/passwd", None));
        assert_eq!(
            classify_link("file:///opt/docs/a%20b.md#heading", doc, root),
            local("/opt/docs/a b.md", Some("heading"))
        );
        assert_eq!(classify_link("file://localhost/opt/docs/a.md", doc, root), local("/opt/docs/a.md", None));
        assert_eq!(classify_link("file://LOCALHOST/opt/docs/a.md", doc, root), local("/opt/docs/a.md", None));
        assert_eq!(classify_link("file://otherhost/share/a.md", doc, root), LinkTarget::Blocked);
        assert_eq!(classify_link("file://localhost.example/a.md", doc, root), LinkTarget::Blocked);
        assert_eq!(classify_link("file:///", doc, root), local("/", None));
    }

    #[cfg(windows)]
    #[test]
    fn makes_file_uri_for_dir() {
        assert_eq!(file_uri_for_dir(Path::new(r"C:\notes")), "file:///C:/notes/");
        assert_eq!(file_uri_for_dir(Path::new(r"\\server\share")), "file://server/share/");
    }

    #[cfg(not(windows))]
    #[test]
    fn makes_file_uri_for_dir() {
        assert_eq!(file_uri_for_dir(Path::new("/")), "file:///");
        assert_eq!(file_uri_for_dir(Path::new("/home/me/notes")), "file:///home/me/notes/");
        assert_eq!(file_uri_for_dir(Path::new("/home/me/notes/")), "file:///home/me/notes/");
        assert_eq!(file_uri_for_dir(Path::new("/home/me/my notes")), "file:///home/me/my notes/");
    }

    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("na%C3%AFve"), "naïve");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%2"), "%zz%2");
    }

    #[test]
    fn makes_github_slugs() {
        assert_eq!(slug("Getting Started"), "getting-started");
        assert_eq!(slug("What's new in v2.0?"), "whats-new-in-v20");
        assert_eq!(slug("snake_case & kebab-case"), "snake_case--kebab-case");
        assert_eq!(slug("Ünïcödé"), "ünïcödé");
    }

    fn heading_ids(src: &str) -> Vec<(String, String)> {
        use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
        let mut out = Vec::new();
        let mut cur: Option<(String, String)> = None;
        for e in Parser::new_ext(src, Options::ENABLE_HEADING_ATTRIBUTES) {
            match e {
                Event::Start(Tag::Heading { id, .. }) => {
                    cur = Some((id.map(|i| i.to_string()).unwrap_or_default(), String::new()))
                }
                Event::Text(t) | Event::Code(t) => {
                    if let Some((_, text)) = &mut cur {
                        text.push_str(&t)
                    }
                }
                Event::End(TagEnd::Heading(_)) => out.extend(cur.take()),
                _ => {}
            }
        }
        out
    }

    #[test]
    fn heading_anchors_include_maths() {
        assert!(add_heading_anchors("## Energy $E=mc^2$\n").contains("{#energy-emc2}"));
    }

    #[test]
    fn adds_heading_anchors() {
        let src = "# Intro\n\n## Set *up* ##\n\nText\n\n## Intro\n\nUnder line\n---\n\n### Kept {#mine}\n\n\
                   ```\n# not a heading\n```\n\n# C#\r\n\r\n> ## Quoted ##\n";
        let ids = heading_ids(&add_heading_anchors(src));
        let pairs = |v: &[(&str, &str)]| -> Vec<(String, String)> {
            v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
        };
        assert_eq!(
            ids,
            pairs(&[
                ("intro", "Intro"),
                ("set-up", "Set up"),
                ("intro-1", "Intro"),
                ("under-line", "Under line"),
                ("mine", "Kept"),
                ("c", "C#"),
                ("quoted", "Quoted"),
            ])
        );
    }
}
