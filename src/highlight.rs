//! Syntax colouring for fenced code blocks.
//!
//! egui_commonmark can colour code itself, but it would load every language definition at
//! startup and colour each block again on every frame. RustMD does it differently:
//! - the language definitions load on a background thread, so startup isn't slowed;
//! - each block is coloured once, on that thread, and the result is kept;
//! - until then the block shows as plain text, typically for a few milliseconds;
//! - the definitions are dropped again once there's nothing left to colour, because the
//!   compiled patterns of some languages take tens of megabytes.
//!
//! Languages come from two-face (the set the `bat` tool uses). Its pure-Rust build leaves out
//! PowerShell, so that has a small colourer of its own here.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};

use eframe::egui;
use two_face::re_exports::syntect;
use two_face::theme::EmbeddedThemeName;

use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Theme};
use syntect::parsing::{Scope, SyntaxSet};
use syntect::util::LinesWithEndings;

/// Bigger blocks (a pasted log, minified JSON) stay plain rather than tie up the colourer.
const MAX_CODE_BYTES: usize = 256 * 1024;
/// The language definitions are dropped after this long with nothing to colour, and loaded
/// again (in about 50 ms) when another page needs them. Finished colours are kept.
const UNLOAD_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

/// The code block hook type egui_commonmark takes.
/// A code block's find-in-page matches (byte ranges, and whether each is the current one), and
/// the current match's range when the view should scroll to it.
type SearchHits = (Vec<(Range<usize>, bool)>, Option<Range<usize>>);

pub type CodeBlockFn = Box<egui_commonmark_backend::RenderCodeBlockFn>;

pub struct Highlighter {
    ctx: egui::Context,
    /// Handed to the background thread, which must not keep the highlighter alive.
    me: Weak<Highlighter>,
    state: Mutex<State>,
    /// The background thread, started by the first code block that needs colouring (so a
    /// document without code never loads the language definitions at all).
    jobs: OnceLock<mpsc::Sender<Job>>,
    search: Mutex<CodeSearch>,
}

/// Find-in-page for RustMD's code blocks. egui_commonmark finds matches in the document's
/// source and highlights them in what it draws itself; these blocks are drawn here, so this
/// maps the matches onto them.
#[derive(Default)]
struct CodeSearch {
    /// Every code block in the document, with where its text came from.
    blocks: Vec<BlockSource>,
    /// Which blocks have been drawn this frame (blocks with the same text are drawn in order).
    drawn: Vec<bool>,
    /// This frame's matches and the current one, as byte ranges in the document.
    ranges: Vec<Range<usize>>,
    active: Option<Range<usize>>,
    /// Set for one frame after moving to a match, so the block holding it scrolls into view.
    scroll_to_active: bool,
}

#[derive(Default, Debug, PartialEq)]
struct BlockSource {
    content: String,
    /// (range in `content`, range in the document) for each piece of the block's text.
    chunks: Vec<(Range<usize>, Range<usize>)>,
}

#[derive(Default)]
struct State {
    /// Finished blocks. `None` means "show as plain text" (unknown language, or too big).
    done: HashMap<u64, Option<Arc<Vec<Span>>>>,
    /// Layout jobs built from `done` for the current font, so frames don't rebuild them.
    built: HashMap<u64, egui::text::LayoutJob>,
    queued: HashSet<u64>,
    /// Bumped when a new document opens; results for older documents are dropped.
    generation: u64,
}

struct Span {
    range: Range<usize>,
    color: egui::Color32,
    italics: bool,
}

struct Job {
    key: u64,
    generation: u64,
    lang: String,
    code: String,
    dark: bool,
}

impl Highlighter {
    pub fn new(ctx: egui::Context) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            ctx,
            me: me.clone(),
            state: Mutex::default(),
            jobs: OnceLock::new(),
            search: Mutex::default(),
        })
    }

    /// Notes where each code block's text sits in the document (the text the viewer is
    /// given), so search matches can be shown in the blocks.
    pub fn set_document(&self, markdown: &str) {
        self.search.lock().unwrap().blocks = code_blocks(markdown);
    }

    /// Passes this frame's search matches (byte ranges in the document) to the code blocks.
    pub fn begin_frame(&self, ranges: &[Range<usize>], active: Option<Range<usize>>, scroll_to_active: bool) {
        let mut search = self.search.lock().unwrap();
        let count = search.blocks.len();
        search.drawn.clear();
        search.drawn.resize(count, false);
        search.ranges.clear();
        search.ranges.extend_from_slice(ranges);
        search.active = active;
        search.scroll_to_active = scroll_to_active;
    }

    /// The matches inside the code block with this text (local byte ranges, and whether each
    /// is the current match), and the current match's range if the view should go to it.
    fn search_hits(&self, code: &str) -> SearchHits {
        let mut search = self.search.lock().unwrap();
        if search.ranges.is_empty() {
            return (Vec::new(), None);
        }
        let Some(index) = (0..search.blocks.len()).find(|&i| !search.drawn[i] && search.blocks[i].content == code)
        else {
            return (Vec::new(), None);
        };
        search.drawn[index] = true;
        // The code box drops one trailing newline, so nothing may reach past what it shows.
        let shown = code.strip_suffix('\n').unwrap_or(code).len();
        let hits: Vec<_> = egui_commonmark_backend::search::chunked_search_intervals(
            &search.blocks[index].chunks,
            &search.ranges,
            search.active.as_ref(),
        )
        .into_iter()
        .map(|(r, active)| (r.start.min(shown)..r.end.min(shown), active))
        .filter(|(r, _)| !r.is_empty())
        .collect();
        let go_to = if search.scroll_to_active { hits.iter().find(|(_, a)| *a).map(|(r, _)| r.clone()) } else { None };
        if go_to.is_some() {
            search.scroll_to_active = false;
        }
        (hits, go_to)
    }

    fn send(&self, job: Job) {
        let jobs = self.jobs.get_or_init(|| {
            let (jobs, rx) = mpsc::channel();
            let owner = self.me.clone();
            let _ = std::thread::Builder::new()
                .name("highlighter".into())
                .spawn(move || worker(&rx, &owner));
            jobs
        });
        let _ = jobs.send(job);
    }

    /// Forgets the coloured blocks of the previous document.
    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap();
        state.done.clear();
        state.built.clear();
        state.queued.clear();
        state.generation += 1;
    }

    /// Hooks for egui_commonmark, one per distinct fence info string (`rust`, `ts`, ...).
    pub fn code_block_fns(self: &Arc<Self>, infos: &[String]) -> Vec<(String, CodeBlockFn)> {
        infos
            .iter()
            .map(|info| {
                let (this, lang) = (Arc::clone(self), info.clone());
                let show: CodeBlockFn = Box::new(move |ui: &mut egui::Ui, code: String| this.show(ui, &lang, &code));
                (info.clone(), show)
            })
            .collect()
    }

    /// Draws a code block the way egui_commonmark does (frame, selectable text, copy
    /// button, search matches), but with cached colours.
    fn show(&self, ui: &mut egui::Ui, lang: &str, code: &str) {
        let max_width = ui.available_width();
        let (hits, go_to) = self.search_hits(code);
        let (match_bg, active_bg) = (
            egui_commonmark_backend::search::default_match_bg(ui.visuals()),
            egui_commonmark_backend::search::default_active_match_bg(ui.visuals()),
        );
        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
            let mut job = self.layout_job(ui, lang, text.as_str());
            egui_commonmark_backend::search::apply_search_highlights(&mut job, &hits, match_bg, active_bg);
            job.wrap.max_width = wrap_width;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        egui_commonmark_backend::elements::code_block(ui, max_width, code, &mut layouter, go_to);
    }

    fn layout_job(&self, ui: &egui::Ui, lang: &str, code: &str) -> egui::text::LayoutJob {
        let dark = ui.visuals().dark_mode;
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let key = hash((lang, code, dark));
        let built_key = hash((key, font.size.to_bits(), &font.family));

        let mut state = self.state.lock().unwrap();
        if let Some(job) = state.built.get(&built_key) {
            return job.clone();
        }
        let spans = match state.done.get(&key) {
            Some(spans) => spans.clone(),
            None => {
                if state.queued.insert(key) {
                    self.send(Job { key, generation: state.generation, lang: lang.into(), code: code.into(), dark });
                }
                // Plain for now; not kept, so the coloured version replaces it.
                return plain_job(ui, code, font);
            }
        };
        let job = match spans {
            Some(spans) => {
                let mut job = egui::text::LayoutJob::default();
                for span in spans.iter() {
                    let format = egui::TextFormat {
                        font_id: font.clone(),
                        color: span.color,
                        italics: span.italics,
                        ..Default::default()
                    };
                    job.append(&code[span.range.clone()], 0.0, format);
                }
                job
            }
            None => plain_job(ui, code, font),
        };
        state.built.insert(built_key, job.clone());
        job
    }
}

fn plain_job(ui: &egui::Ui, code: &str, font: egui::FontId) -> egui::text::LayoutJob {
    egui::text::LayoutJob::single_section(code.to_owned(), egui::TextFormat::simple(font, ui.visuals().text_color()))
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// The language definitions and colour themes, loaded on the background thread.
struct Sets {
    syntaxes: SyntaxSet,
    light: Theme,
    dark: Theme,
}

impl Sets {
    fn load() -> Self {
        let themes = two_face::theme::extra();
        Self {
            syntaxes: two_face::syntax::extra_newlines(),
            // GitHub's colours in light mode; One Half Dark reads well on egui's dark grey.
            light: themes.get(EmbeddedThemeName::Github).clone(),
            dark: themes.get(EmbeddedThemeName::OneHalfDark).clone(),
        }
    }
}

fn worker(jobs: &mpsc::Receiver<Job>, owner: &Weak<Highlighter>) {
    let mut sets: Option<Sets> = None;
    loop {
        let job = if sets.is_some() {
            match jobs.recv_timeout(UNLOAD_AFTER) {
                Ok(job) => job,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // Nothing left to colour. The compiled patterns of a big language
                    // (TypeScript's are ~40 MB) would otherwise sit in memory for good.
                    sets = None;
                    return_freed_memory();
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match jobs.recv() {
                Ok(job) => job,
                Err(_) => return,
            }
        };
        let sets = sets.get_or_insert_with(Sets::load);
        let theme = if job.dark { &sets.dark } else { &sets.light };
        let spans = colour(&sets.syntaxes, theme, &job.lang, &job.code);
        let Some(owner) = owner.upgrade() else { return };
        {
            let mut state = owner.state.lock().unwrap();
            state.queued.remove(&job.key);
            if state.generation == job.generation {
                state.done.insert(job.key, spans.map(Arc::new));
            }
        }
        owner.ctx.request_repaint();
    }
}

/// Hands memory that has been freed back to the system. glibc keeps freed memory for reuse by
/// the thread that freed it, and this thread lives as long as RustMD, so without this the
/// dropped language definitions (~50 MB for TypeScript) would stay in RustMD's memory use.
fn return_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free memory; it takes no pointers.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Colours `code` written in the fence language `info`. `None` means leave it plain.
fn colour(syntaxes: &SyntaxSet, theme: &Theme, info: &str, code: &str) -> Option<Vec<Span>> {
    if code.len() > MAX_CODE_BYTES {
        return None;
    }
    let token = language(info)?;
    if token == "powershell" {
        return Some(powershell_spans(code, theme));
    }
    let syntax = syntaxes.find_syntax_by_token(&token)?;
    let mut lines = HighlightLines::new(syntax, theme);
    let mut spans = Spans::default();
    let mut offset = 0;
    for line in LinesWithEndings::from(code) {
        for (style, text) in lines.highlight_line(line, syntaxes).ok()? {
            let color = egui::Color32::from_rgb(style.foreground.r, style.foreground.g, style.foreground.b);
            spans.push(offset..offset + text.len(), color, style.font_style.contains(FontStyle::ITALIC));
            offset += text.len();
        }
    }
    Some(spans.0)
}

/// Turns a fence info string (`rust`, `Rust ignore`, `ts,linenums`, `{.python}`) into a name
/// syntect knows, or `None` for plain text.
fn language(info: &str) -> Option<String> {
    let token = info
        .trim()
        .trim_start_matches(['{', '.'])
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '{' | '}'))
        .next()?
        .to_ascii_lowercase();
    let name = match token.as_str() {
        "" | "text" | "txt" | "plain" | "plaintext" | "output" | "math" => return None,
        "golang" => "go",
        "console" | "shell" | "shell-session" | "sh" | "zsh" | "terminal" => "bash",
        "yml" => "yaml",
        "jsonc" | "json5" => "json",
        "csharp" | "c#" => "cs",
        "c++" => "cpp",
        "docker" => "dockerfile",
        "make" => "makefile",
        "batch" | "cmd" | "dos" | "bat" => "bat",
        "ps" | "ps1" | "psm1" | "pwsh" | "powershell" => "powershell",
        _ => return Some(token),
    };
    Some(name.to_owned())
}

/// The Markdown options egui_commonmark parses with (with heading anchors and maths on).
fn parser_options() -> pulldown_cmark::Options {
    use pulldown_cmark::Options;
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_MATH
}

/// Each code block's text, pieced together the way egui_commonmark does it, with where each
/// piece came from in the document.
fn code_blocks(markdown: &str) -> Vec<BlockSource> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut blocks = Vec::new();
    let mut current: Option<BlockSource> = None;
    for (event, range) in Parser::new_ext(markdown, parser_options()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => current = Some(BlockSource::default()),
            Event::End(TagEnd::CodeBlock) => blocks.extend(current.take()),
            Event::Text(text) => {
                if let Some(block) = &mut current {
                    let start = block.content.len();
                    block.content.push_str(&text);
                    block.chunks.push((start..block.content.len(), range));
                }
            }
            _ => {}
        }
    }
    blocks
}

/// The distinct info strings of a document's fenced code blocks, exactly as egui_commonmark
/// will see them (it looks hooks up by the whole string, such as `rust ignore`).
pub fn code_fence_infos(markdown: &str) -> Vec<String> {
    use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
    let mut infos: Vec<String> = Parser::new_ext(markdown, parser_options())
        .filter_map(|event| match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if language(&info).is_some() => {
                Some(info.to_string())
            }
            _ => None,
        })
        .collect();
    infos.sort();
    infos.dedup();
    infos
}

#[derive(Default)]
struct Spans(Vec<Span>);

impl Spans {
    /// Adds a span, merging it into the last one when they look the same.
    fn push(&mut self, range: Range<usize>, color: egui::Color32, italics: bool) {
        if range.is_empty() {
            return;
        }
        if let Some(last) = self.0.last_mut()
            && last.range.end == range.start
            && last.color == color
            && last.italics == italics
        {
            last.range.end = range.end;
            return;
        }
        self.0.push(Span { range, color, italics });
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ps {
    Plain,
    Comment,
    String,
    Variable,
    Keyword,
    Command,
    Parameter,
    Number,
}

/// Colours PowerShell with the theme's usual colours for each kind of token.
fn powershell_spans(code: &str, theme: &Theme) -> Vec<Span> {
    let highlighter = syntect::highlighting::Highlighter::new(theme);
    let style = |scope: &str| {
        let s = highlighter.style_for_stack(&[Scope::new(scope).unwrap()]);
        (egui::Color32::from_rgb(s.foreground.r, s.foreground.g, s.foreground.b), s.font_style.contains(FontStyle::ITALIC))
    };
    let styles = [
        (Ps::Plain, style("source.powershell")),
        (Ps::Comment, style("comment.line")),
        (Ps::String, style("string.quoted")),
        (Ps::Variable, style("variable.other")),
        (Ps::Keyword, style("keyword.control")),
        // Function names, so commands stand apart from variables and -Parameters.
        (Ps::Command, style("entity.name.function")),
        (Ps::Parameter, style("variable.parameter")),
        (Ps::Number, style("constant.numeric")),
    ];
    let mut spans = Spans::default();
    for (range, kind) in powershell_tokens(code) {
        let (color, italics) = styles.iter().find(|(k, _)| *k == kind).map_or(styles[0].1, |(_, s)| *s);
        spans.push(range, color, italics);
    }
    spans.0
}

const PS_KEYWORDS: &[&str] = &[
    "begin", "break", "catch", "class", "continue", "data", "default", "do", "dynamicparam", "else",
    "elseif", "end", "enum", "exit", "filter", "finally", "for", "foreach", "function", "if", "in",
    "param", "process", "return", "switch", "throw", "trap", "try", "until", "using", "while",
];

/// A small PowerShell tokenizer: comments, strings (including here-strings), variables,
/// keywords, Verb-Noun commands, -Parameters and numbers. Good enough for documentation.
fn powershell_tokens(code: &str) -> Vec<(Range<usize>, Ps)> {
    let b = code.as_bytes();
    let n = b.len();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let find = |from: usize, pat: &str| code.get(from..).and_then(|s| s.find(pat)).map(|i| from + i);
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < n {
        let start = i;
        let kind = match b[i] {
            b'<' if b.get(i + 1) == Some(&b'#') => {
                i = find(i + 2, "#>").map_or(n, |e| e + 2);
                Ps::Comment
            }
            b'#' => {
                i = find(i, "\n").unwrap_or(n);
                Ps::Comment
            }
            b'@' if matches!(b.get(i + 1), Some(b'"' | b'\'')) && matches!(b.get(i + 2), Some(b'\n' | b'\r')) => {
                let close = if b[i + 1] == b'"' { "\n\"@" } else { "\n'@" };
                i = find(i + 2, close).map_or(n, |e| e + 3);
                Ps::String
            }
            b'\'' => {
                i += 1;
                while i < n {
                    if b[i] == b'\'' {
                        if b.get(i + 1) == Some(&b'\'') {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                Ps::String
            }
            b'"' => {
                i += 1;
                while i < n {
                    match b[i] {
                        b'`' => i += 2,
                        b'"' if b.get(i + 1) == Some(&b'"') => i += 2,
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
                i = i.min(n);
                Ps::String
            }
            b'$' => {
                i += 1;
                if b.get(i) == Some(&b'{') {
                    i = find(i, "}").map_or(n, |e| e + 1);
                } else {
                    while i < n && (word(b[i]) || b[i] == b':' || b[i] == b'?' && i == start + 1) {
                        i += 1;
                    }
                }
                Ps::Variable
            }
            b'-' if (i == 0 || matches!(b[i - 1], b' ' | b'\t' | b'\n' | b'(' | b'{'))
                && b.get(i + 1).is_some_and(u8::is_ascii_alphabetic) =>
            {
                i += 1;
                while i < n && (word(b[i]) || b[i] == b'-') {
                    i += 1;
                }
                Ps::Parameter
            }
            c if c.is_ascii_digit() && (i == 0 || !word(b[i - 1])) => {
                while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                    i += 1;
                }
                Ps::Number
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                while i < n && (word(b[i]) || b[i] == b'-' && b.get(i + 1).is_some_and(u8::is_ascii_alphabetic)) {
                    i += 1;
                }
                let w = &code[start..i];
                if PS_KEYWORDS.iter().any(|k| w.eq_ignore_ascii_case(k)) {
                    Ps::Keyword
                } else if w.contains('-') {
                    Ps::Command
                } else {
                    Ps::Plain
                }
            }
            _ => {
                i += code[i..].chars().next().map_or(1, char::len_utf8);
                Ps::Plain
            }
        };
        tokens.push((start..i, kind));
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(code: &str) -> Vec<(&str, Ps)> {
        powershell_tokens(code)
            .into_iter()
            .filter(|(_, k)| *k != Ps::Plain)
            .map(|(r, k)| (&code[r], k))
            .collect()
    }

    #[test]
    fn tokenizes_powershell() {
        let code = "# list\nGet-ChildItem -Path $env:TEMP | ForEach-Object { if ($_.Length -gt 10MB) { 'big' } }\n";
        assert_eq!(
            kinds(code),
            [
                ("# list", Ps::Comment),
                ("Get-ChildItem", Ps::Command),
                ("-Path", Ps::Parameter),
                ("$env:TEMP", Ps::Variable),
                ("ForEach-Object", Ps::Command),
                ("if", Ps::Keyword),
                ("$_", Ps::Variable),
                ("-gt", Ps::Parameter),
                ("10MB", Ps::Number),
                ("'big'", Ps::String),
            ]
        );
    }

    #[test]
    fn tokenizes_powershell_strings_and_comments() {
        let code = "<# block\ncomment #>\n$s = @\"\nhere \"string\"\n\"@\nWrite-Host \"a `\"quoted`\" word\" 'it''s'";
        assert_eq!(
            kinds(code),
            [
                ("<# block\ncomment #>", Ps::Comment),
                ("$s", Ps::Variable),
                ("@\"\nhere \"string\"\n\"@", Ps::String),
                ("Write-Host", Ps::Command),
                ("\"a `\"quoted`\" word\"", Ps::String),
                ("'it''s'", Ps::String),
            ]
        );
    }

    #[test]
    fn maps_fence_languages() {
        let lang = |s| language(s);
        assert_eq!(lang("rust").as_deref(), Some("rust"));
        assert_eq!(lang("Rust ignore").as_deref(), Some("rust"));
        assert_eq!(lang("ts,linenums").as_deref(), Some("ts"));
        assert_eq!(lang("{.python}").as_deref(), Some("python"));
        assert_eq!(lang("pwsh").as_deref(), Some("powershell"));
        assert_eq!(lang("console").as_deref(), Some("bash"));
        assert_eq!(lang("text"), None);
        assert_eq!(lang(""), None);
    }

    #[test]
    fn maps_code_block_text_to_the_document() {
        let md = "Intro\n\n```rust\nfn a() {}\nlet b = 1;\n```\n\n> ```\n> quoted\n> ```\n";
        let blocks = code_blocks(md);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].content, "fn a() {}\nlet b = 1;\n");
        assert_eq!(blocks[1].content, "quoted\n");
        for block in &blocks {
            for (local, src) in &block.chunks {
                assert_eq!(&block.content[local.clone()], &md[src.clone()]);
            }
        }
    }

    #[test]
    fn shows_search_hits_in_code_blocks() {
        let ctx = egui::Context::default();
        let highlighter = Highlighter::new(ctx);
        let md = "```rust\nlet x = 1;\n```\n\ntext\n\n```rust\nlet y = 2;\n```\n";
        highlighter.set_document(md);
        let lets: Vec<_> = md.match_indices("let").map(|(i, s)| i..i + s.len()).collect();
        highlighter.begin_frame(&lets, Some(lets[1].clone()), true);
        // The first block has a passive match; the second has the current one, and the view
        // should go to it (once).
        assert_eq!(highlighter.search_hits("let x = 1;\n"), (vec![(0..3, false)], None));
        assert_eq!(highlighter.search_hits("let y = 2;\n"), (vec![(0..3, true)], Some(0..3)));
        assert_eq!(highlighter.search_hits("let y = 2;\n"), (vec![], None), "each block is drawn once a frame");
        highlighter.begin_frame(&[], None, false);
        assert_eq!(highlighter.search_hits("let x = 1;\n"), (vec![], None));
    }

    #[test]
    fn finds_code_fence_infos() {
        let md = "```rust\na\n```\n\n```rust\nb\n```\n\n~~~ts linenums\nc\n~~~\n\n```\nplain\n```\n\n    indented\n\n```text\nx\n```\n";
        assert_eq!(code_fence_infos(md), ["rust", "ts linenums"]);
    }

    #[test]
    fn colours_common_languages() {
        let syntaxes = two_face::syntax::extra_newlines();
        let theme = two_face::theme::extra().get(EmbeddedThemeName::Github).clone();
        for (lang, code) in [
            ("rust", "fn main() { let x = 1; }"),
            ("ts", "const x: number = 1;"),
            ("toml", "[package]\nname = \"x\""),
            ("py", "def f():\n    return 1"),
            ("bash", "echo \"hi\" # note"),
            ("json", "{\"a\": [1, true]}"),
            ("powershell", "Get-Item -Path $x"),
            ("cmd", "@echo off\nset X=1"),
            ("dockerfile", "FROM rust:1\nRUN cargo build"),
        ] {
            let spans = colour(&syntaxes, &theme, lang, code).unwrap_or_else(|| panic!("{lang} not coloured"));
            let colours: HashSet<_> = spans.iter().map(|s| s.color).collect();
            assert!(colours.len() >= 2, "{lang} has only {} colour(s)", colours.len());
            assert_eq!(spans.last().unwrap().range.end, code.len(), "{lang} spans cover the code");
        }
        assert!(colour(&syntaxes, &theme, "no-such-language", "x").is_none());
    }
}
