// Release builds are a GUI app with no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod folder;
mod highlight;
mod images;
mod links;
mod math;
mod memory;
#[cfg(windows)]
mod register;
#[cfg(target_os = "linux")]
#[path = "register_linux.rs"]
mod register;
mod tables;
mod watch;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use egui_commonmark_backend::SearchOptions;

use folder::{Folder, path_starts_with, same_path};
use links::LinkTarget;

/// The text column never gets wider than this (in points): long lines are hard to read.
const MAX_READING_WIDTH: f32 = 860.0;
/// How long a message in the toolbar stays up, in seconds.
const STATUS_SECONDS: f64 = 5.0;
/// How many times to retry reading a changed file that's missing or locked (an editor may be
/// part-way through saving it) before saying so. Retries are about 0.12 s apart.
const RELOAD_RETRIES: u8 = 8;

fn main() -> eframe::Result {
    let first_arg = std::env::args_os().nth(1);
    // `rustmd --register` / `--unregister`: add to or remove from the "Open with" menu.
    #[cfg(any(windows, target_os = "linux"))]
    if first_arg.as_deref().is_some_and(register::run) {
        return Ok(());
    }
    let initial = first_arg.map(PathBuf::from);
    // For benchmarking startup: draw one frame, then quit (without saving anything).
    let exit_after_first_frame = std::env::var_os("RUSTMD_EXIT_AFTER_FIRST_FRAME").is_some();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RustMD")
        .with_inner_size([900.0, 640.0])
        .with_min_inner_size([360.0, 240.0])
        .with_drag_and_drop(true);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    // On Wayland the desktop finds the window's name and icon through its app id, which
    // matches the desktop entry `--register` writes.
    #[cfg(target_os = "linux")]
    {
        viewport = viewport.with_app_id(register::APP_ID);
    }
    // The first time, size and centre the window inside the work area (the screen minus the
    // taskbar). After that eframe puts it back where it was.
    #[cfg_attr(not(windows), allow(unused_mut))] // only Windows moves the window itself
    let mut centered = true;
    #[cfg(windows)]
    if let Some((position, size)) = first_window_rect() {
        viewport = viewport.with_position(position).with_inner_size(size);
        centered = false;
    }

    let options = eframe::NativeOptions {
        viewport,
        centered,
        persist_window: !exit_after_first_frame,
        ..Default::default()
    };

    eframe::run_native(
        "RustMD",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, initial, exit_after_first_frame)))),
    )
}

struct Doc {
    path: PathBuf,
    text: String,
    /// `file:///` URI of the file's folder, so relative image paths resolve against it.
    image_base: String,
    id: egui::Id,
    /// RustMD's own renderer for each code block language in the document.
    code_fns: Vec<(String, highlight::CodeBlockFn)>,
}

enum View {
    Welcome,
    Doc(Doc),
    /// `path` is kept so Back and Forward still work from here.
    Error { path: Option<PathBuf>, message: String },
}

/// A page in the Back/Forward history, with where it was scrolled to.
struct Visit {
    path: PathBuf,
    scroll: f32,
}

enum Action {
    Back,
    Forward,
    ToggleSidebar,
    FocusFilter,
    Reload,
    Open(PathBuf),
    ChooseFile,
    ChooseFolder,
    OpenFind,
    CloseFind,
    FindNext,
    FindPrevious,
    ToggleTableWrap,
}

/// The find bar (Ctrl+F). egui_commonmark does the searching and highlighting.
#[derive(Default)]
struct Find {
    open: bool,
    query: String,
    options: SearchOptions,
    /// Give the find box the keyboard focus (with its text selected) on the next frame.
    focus: bool,
    /// What the current matches were found for: query, options, document, document version.
    searched: Option<(String, SearchOptions, egui::Id, u64)>,
    /// Bring the current match into view on the next frame.
    scroll: bool,
}

/// What RustMD remembers between runs, besides what eframe and egui keep themselves (window
/// position and size, theme, zoom, sidebar width).
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    last_file: Option<PathBuf>,
    last_folder: Option<PathBuf>,
    show_sidebar: bool,
    wrap_tables: bool,
}

impl Default for Saved {
    fn default() -> Self {
        Self { last_file: None, last_folder: None, show_sidebar: false, wrap_tables: true }
    }
}

struct App {
    view: View,
    cache: CommonMarkCache,
    folder: Option<Folder>,
    show_sidebar: bool,
    back: Vec<Visit>,
    forward: Vec<Visit>,
    /// The open document's scroll position as of the last frame.
    scroll_y: f32,
    /// A scroll position to restore on the next frame (after Back or Forward).
    pending_scroll: Option<f32>,
    status: Option<(String, f64)>,
    highlighter: Arc<highlight::Highlighter>,
    math: Arc<math::MathRenderer>,
    math_fn: math::MathFn,
    watcher: watch::Watcher,
    reload_retries: u8,
    /// The zoom as of the last frame, to notice changes and show the new level.
    last_zoom: f32,
    find: Find,
    /// Goes up whenever the open document's text changes, so a search is run again.
    doc_version: u64,
    /// Wrap the text in tables so they fit the window (Alt+Z), rather than keeping each cell
    /// on one line and scrolling wide tables sideways.
    wrap_tables: bool,
    exit_after_first_frame: bool,
    frames: u32,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>, exit_after_first_frame: bool) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        // Tried first, for PNG, JPEG, GIF and WebP: keeps only the GPU's copy of each image.
        images::RasterLoader::install(&cc.egui_ctx);
        #[cfg(windows)]
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);

        let saved: Saved = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default();
        let math = math::MathRenderer::new(cc.egui_ctx.clone());
        let mut app = Self {
            math_fn: math.math_fn(),
            math,
            view: View::Welcome,
            cache: CommonMarkCache::default(),
            folder: None,
            show_sidebar: false,
            back: Vec::new(),
            forward: Vec::new(),
            scroll_y: 0.0,
            pending_scroll: None,
            status: None,
            highlighter: highlight::Highlighter::new(cc.egui_ctx.clone()),
            watcher: watch::Watcher::new(cc.egui_ctx.clone()),
            reload_retries: 0,
            last_zoom: cc.egui_ctx.zoom_factor(),
            find: Find::default(),
            doc_version: 0,
            wrap_tables: saved.wrap_tables,
            exit_after_first_frame,
            frames: 0,
        };
        match initial {
            Some(path) => app.open_from_outside(&cc.egui_ctx, &path),
            // Started without a file (from the Start menu, say): carry on where it left off.
            None => app.restore(&cc.egui_ctx, saved),
        }
        app
    }

    fn restore(&mut self, ctx: &egui::Context, saved: Saved) {
        let file = saved.last_file.filter(|f| f.is_file());
        match saved.last_folder.filter(|d| d.is_dir()) {
            Some(dir) => {
                self.folder = Some(Folder::new(dir.clone()));
                self.show_sidebar = saved.show_sidebar;
                match file.filter(|f| path_starts_with(f, &dir)).or_else(|| find_readme(&dir)) {
                    Some(file) => self.navigate(ctx, file, None),
                    None => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} - RustMD", display_name(&dir))));
                    }
                }
            }
            None => {
                if let Some(file) = file {
                    self.open_from_outside(ctx, &file);
                    self.show_sidebar = saved.show_sidebar;
                }
            }
        }
    }

    fn current_path(&self) -> Option<&Path> {
        match &self.view {
            View::Doc(doc) => Some(&doc.path),
            View::Error { path, .. } => path.as_deref(),
            View::Welcome => None,
        }
    }

    /// Opens a file or folder from the command line or a drag and drop.
    fn open_from_outside(&mut self, ctx: &egui::Context, path: &Path) {
        let path = links::normalize(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()));
        if path.is_dir() {
            self.folder = Some(Folder::new(path.clone()));
            self.show_sidebar = true;
            match find_readme(&path) {
                Some(readme) => self.navigate(ctx, readme, None),
                None => {
                    self.remember_current();
                    self.view = View::Welcome;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} - RustMD", display_name(&path))));
                }
            }
        } else {
            if !self.folder.as_ref().is_some_and(|f| f.contains(&path)) {
                self.folder = path.parent().map(|dir| Folder::new(dir.to_path_buf()));
            }
            self.navigate(ctx, path, None);
        }
    }

    /// Opens a document as a new step in the history, like following a link in a browser.
    fn navigate(&mut self, ctx: &egui::Context, path: PathBuf, fragment: Option<String>) {
        self.remember_current();
        self.load(ctx, path, 0.0, fragment);
    }

    fn remember_current(&mut self) {
        if let Some(path) = self.current_path() {
            let visit = Visit { path: path.to_path_buf(), scroll: self.scroll_y };
            self.back.push(visit);
            self.forward.clear();
        }
    }

    fn go_back(&mut self, ctx: &egui::Context) {
        if let Some(visit) = self.back.pop() {
            if let Some(path) = self.current_path() {
                self.forward.push(Visit { path: path.to_path_buf(), scroll: self.scroll_y });
            }
            self.load(ctx, visit.path, visit.scroll, None);
        }
    }

    fn go_forward(&mut self, ctx: &egui::Context) {
        if let Some(visit) = self.forward.pop() {
            if let Some(path) = self.current_path() {
                self.back.push(Visit { path: path.to_path_buf(), scroll: self.scroll_y });
            }
            self.load(ctx, visit.path, visit.scroll, None);
        }
    }

    /// Reads a document and shows it, scrolled to `scroll` or to the heading `fragment`.
    fn load(&mut self, ctx: &egui::Context, path: PathBuf, scroll: f32, fragment: Option<String>) {
        // Drop what the previous document had cached, so browsing many files doesn't add up.
        if let View::Doc(old) = &self.view {
            self.cache.clear_viewer(&old.id);
        }
        ctx.forget_all_images();
        self.highlighter.clear();
        self.math.clear();

        self.doc_version += 1;
        self.view = match read_markdown(&path) {
            Ok(text) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} - RustMD", display_name(&path))));
                let id = egui::Id::unique(("doc", &path));
                self.pending_scroll = Some(scroll);
                if let Some(fragment) = fragment {
                    self.cache.scroll_to_heading(&id, Some(fragment));
                }
                View::Doc(Doc {
                    code_fns: code_hooks(&self.highlighter, &self.math, &text),
                    text,
                    image_base: links::file_uri_for_dir(path.parent().unwrap_or(Path::new("."))),
                    id,
                    path,
                })
            }
            Err(e) => {
                let message = format!("Couldn't open {}: {e}", path.display());
                View::Error { path: Some(path), message }
            }
        };
        self.scroll_y = scroll;
        self.reload_retries = 0;
        if let Some(folder) = &mut self.folder {
            folder.reveal = true;
        }
    }

    /// Watches the folder in the sidebar while it's showing, and the open file's folder.
    fn sync_watches(&mut self, ctx: &egui::Context) {
        let tree = self.folder.as_ref().filter(|_| self.show_sidebar).map(|f| f.root.clone());
        let doc_dir = self
            .current_path()
            .and_then(Path::parent)
            .filter(|dir| !tree.as_ref().is_some_and(|t| path_starts_with(dir, t)))
            .map(Path::to_path_buf);
        let (tree_started, error) = self.watcher.set(tree.as_deref(), doc_dir.as_deref());
        // Files may have come and gone while the sidebar was hidden.
        if tree_started && let Some(folder) = self.folder.as_mut().filter(|f| f.has_scan()) {
            folder.rescan(ctx);
        }
        if let Some(error) = error {
            self.set_status(ctx, error);
        }
    }

    /// Acts on files that changed on disk.
    fn apply_changes(&mut self, ctx: &egui::Context, changes: watch::Changes) {
        let everything = changes.everything;
        let touches = |test: &dyn Fn(&watch::Change) -> bool| everything || changes.paths.iter().any(test);

        if touches(&|c| watch::is_image(&c.path)) {
            ctx.forget_all_images(); // they reload from disk on the next frame
        }
        if let Some(current) = self.current_path()
            && touches(&|c| same_path(&c.path, current))
        {
            self.refresh_doc(ctx);
        }
        if touches(&|c| c.added_or_removed && !watch::is_image(&c.path))
            && let Some(folder) = self.folder.as_mut().filter(|f| f.has_scan())
        {
            folder.rescan(ctx);
        }
    }

    /// Re-reads the open document after it changed on disk, keeping the scroll position.
    fn refresh_doc(&mut self, ctx: &egui::Context) {
        let path = match &mut self.view {
            View::Doc(doc) => match read_markdown(&doc.path) {
                Ok(text) => {
                    self.reload_retries = 0;
                    if text != doc.text {
                        // Unchanged code blocks keep their colours; changed ones are redone.
                        doc.code_fns = code_hooks(&self.highlighter, &self.math, &text);
                        doc.text = text;
                        self.cache.clear_viewer(&doc.id);
                        self.doc_version += 1;
                    }
                    return;
                }
                Err(e) => {
                    if self.reload_retries < RELOAD_RETRIES {
                        // Probably mid-save: some editors delete and recreate the file, or
                        // lock it while writing. Keep showing the old text and look again.
                        self.reload_retries += 1;
                        self.watcher.retry(doc.path.clone());
                        return;
                    }
                    self.reload_retries = 0;
                    let name = display_name(&doc.path);
                    let message = if e.kind() == std::io::ErrorKind::NotFound {
                        format!("{name} was deleted or renamed")
                    } else {
                        format!("Couldn't reload {name}: {e}")
                    };
                    self.set_status(ctx, message);
                    return;
                }
            },
            // The file couldn't be opened before; it may be there now.
            View::Error { path: Some(path), .. } => path.clone(),
            _ => return,
        };
        self.load(ctx, path, 0.0, None);
    }

    fn reload(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.current_path().map(Path::to_path_buf) {
            self.load(ctx, path, self.scroll_y, None);
        }
        if let Some(folder) = &mut self.folder {
            folder.rescan(ctx);
        }
    }

    fn set_status(&mut self, ctx: &egui::Context, message: String) {
        self.status = Some((message, ctx.input(|i| i.time)));
    }

    /// Handles a clicked link: Markdown files open here, web links in the browser.
    fn follow_link(&mut self, ctx: &egui::Context, url: &str) {
        let Some(doc_dir) = self.current_path().and_then(Path::parent).map(Path::to_path_buf) else { return };
        let root = self.folder.as_ref().map_or_else(|| doc_dir.clone(), |f| f.root.clone());

        match links::classify_link(url, &doc_dir, &root) {
            LinkTarget::External => ctx.open_url(egui::OpenUrl::new_tab(url)),
            LinkTarget::Blocked => {
                self.set_status(ctx, format!("Not opened: {url} (only web, mail and file links are followed)"))
            }
            LinkTarget::Local { path, fragment } => {
                let this_doc = match &self.view {
                    View::Doc(doc) if same_path(&doc.path, &path) => Some(doc.id),
                    _ => None,
                };
                if path.is_dir() {
                    match find_readme(&path) {
                        Some(readme) => self.navigate(ctx, readme, None),
                        None => show_in_explorer(&path),
                    }
                } else if !path.exists() {
                    self.set_status(ctx, format!("Not found: {}", path.display()));
                } else if !links::is_markdown(&path) {
                    show_in_explorer(&path);
                } else if let Some(id) = this_doc {
                    // A link to a heading in this same document: just scroll there.
                    if fragment.is_some() {
                        self.cache.scroll_to_heading(&id, fragment);
                    }
                } else {
                    self.navigate(ctx, path, fragment);
                }
            }
        }
    }

    /// Shows the system's Open dialog for a Markdown file or a folder, and opens what's picked.
    fn choose(&mut self, ctx: &egui::Context, frame: &eframe::Frame, folder: bool) {
        let start = self
            .current_path()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| self.folder.as_ref().map(|f| f.root.clone()));
        let mut dialog = rfd::FileDialog::new().set_parent(frame);
        if let Some(dir) = start {
            dialog = dialog.set_directory(dir);
        }
        let picked = if folder {
            dialog.set_title("Open a folder").pick_folder()
        } else {
            dialog
                .set_title("Open a Markdown file")
                .add_filter("Markdown", &["md", "markdown", "mdown", "mkd", "mkdn", "mdwn"])
                .add_filter("All files", &["*"])
                .pick_file()
        };
        if let Some(path) = picked {
            self.open_from_outside(ctx, &path);
        }
    }

    fn apply(&mut self, ctx: &egui::Context, frame: &eframe::Frame, action: Action) {
        match action {
            Action::ChooseFile => self.choose(ctx, frame, false),
            Action::ChooseFolder => self.choose(ctx, frame, true),
            Action::OpenFind => {
                self.find.open = true;
                self.find.focus = true;
            }
            Action::CloseFind => self.find.open = false,
            Action::FindNext | Action::FindPrevious => {
                if !self.find.open || self.find.query.is_empty() {
                    self.find.open = true;
                    self.find.focus = true;
                } else if let View::Doc(doc) = &self.view {
                    let step = if matches!(action, Action::FindNext) { 1 } else { -1 };
                    self.cache.go_to_match(&doc.id, step);
                    self.find.scroll = true;
                }
            }
            Action::Back => self.go_back(ctx),
            Action::Forward => self.go_forward(ctx),
            Action::ToggleSidebar => self.show_sidebar = !self.show_sidebar,
            Action::ToggleTableWrap => {
                self.wrap_tables = !self.wrap_tables;
                let message = if self.wrap_tables { "Tables wrap to fit the window" } else { "Tables keep each cell on one line" };
                self.set_status(ctx, format!("{message}   (Alt+Z)"));
            }
            Action::FocusFilter => {
                self.show_sidebar = true;
                ctx.memory_mut(|m| m.request_focus(filter_id()));
            }
            Action::Reload => self.reload(ctx),
            Action::Open(path) => {
                let already_open = self.current_path().is_some_and(|c| same_path(c, &path));
                if !already_open {
                    self.navigate(ctx, path, None);
                }
            }
        }
    }

    /// Runs the search again when the query, its options or the document have changed, and
    /// clears it when the find bar closes.
    fn update_search(&mut self) {
        let View::Doc(doc) = &self.view else { return };
        let id = doc.id;
        if self.find.open && !self.find.query.is_empty() {
            let wanted = (self.find.query.clone(), self.find.options, id, self.doc_version);
            if self.find.searched.as_ref() != Some(&wanted) {
                *self.cache.search_query_mut(&id) = self.find.query.clone();
                *self.cache.search_options_mut(&id) = self.find.options;
                // Finds the matches and makes the first one at or after the view current.
                self.cache.update_search_matches(&id, &doc.text);
                self.find.searched = Some(wanted);
                self.find.scroll = true;
            }
        } else if self.find.searched.take().is_some() {
            self.cache.search_query_mut(&id).clear();
            self.cache.update_search_matches(&id, &doc.text);
        }
    }

    /// The find bar's count ("3 of 12"), or the problem with a regular expression.
    fn find_status(&mut self) -> Result<String, String> {
        let View::Doc(doc) = &self.view else { return Ok(String::new()) };
        if self.find.query.is_empty() {
            return Ok(String::new());
        }
        if let Some(error) = self.cache.search_regex_error(&doc.id) {
            return Err(error);
        }
        let total = self.cache.search_ranges(&doc.id).len();
        Ok(match (total, self.cache.active_match(&doc.id)) {
            (0, _) => "No results".to_owned(),
            (n, Some(i)) => format!("{} of {n}", i + 1),
            (n, None) => format!("{n} found"),
        })
    }

    fn find_bar(&mut self, ui: &mut egui::Ui, status: Result<String, String>, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.find.query)
                    .id(find_id())
                    .hint_text("Find in page")
                    .desired_width(260.0),
            );
            if self.find.focus {
                self.find.focus = false;
                response.request_focus();
                // Select what's there, so typing replaces the last search.
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), find_id()) {
                    let all = egui::text_selection::CCursorRange::select_all_str(&self.find.query);
                    state.cursor.set_char_range(Some(all));
                    state.store(ui.ctx(), find_id());
                }
            }
            // Enter goes to the next match (Shift+Enter, the previous) and keeps the box focused.
            let (enter, shift) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.shift));
            if response.lost_focus() && enter {
                actions.push(if shift { Action::FindPrevious } else { Action::FindNext });
                response.request_focus();
            }

            let mut toggle = |ui: &mut egui::Ui, flag: SearchOptions, label: &str, tip: &str| {
                let on = self.find.options.contains(flag);
                if ui.add(egui::Button::selectable(on, label)).on_hover_text(tip).clicked() {
                    self.find.options.toggle(flag);
                }
            };
            toggle(ui, SearchOptions::CASE_SENSITIVE, "Aa", "Match case");
            toggle(ui, SearchOptions::WHOLE_WORD, "ab", "Whole words only");
            toggle(ui, SearchOptions::REGEX, ".*", "Regular expression");

            let has_matches = matches!(&status, Ok(s) if !s.is_empty() && s != "No results");
            match &status {
                Ok(count) => {
                    ui.label(count.as_str());
                }
                Err(error) => {
                    ui.add(egui::Label::new(egui::RichText::new(error).color(ui.visuals().error_fg_color)).truncate());
                }
            }
            let previous = ui.add_enabled(has_matches, egui::Button::new("↑")).on_hover_text("Previous (Shift+Enter, Shift+F3)");
            if previous.clicked() {
                actions.push(Action::FindPrevious);
            }
            let next = ui.add_enabled(has_matches, egui::Button::new("↓")).on_hover_text("Next (Enter, F3)");
            if next.clicked() {
                actions.push(Action::FindNext);
            }
            if ui.button(CLOSE_ICON).on_hover_text("Close (Esc)").clicked() {
                actions.push(Action::CloseFind);
            }
        });
    }

    fn toolbar(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            ui.menu_button("🗁", |ui| {
                if ui.add(egui::Button::new("Open a file…").shortcut_text("Ctrl+O")).clicked() {
                    actions.push(Action::ChooseFile);
                    ui.close();
                }
                if ui.add(egui::Button::new("Open a folder…").shortcut_text("Ctrl+Shift+O")).clicked() {
                    actions.push(Action::ChooseFolder);
                    ui.close();
                }
            })
            .response
            .on_hover_text("Open");

            let sidebar = ui
                .add_enabled(self.folder.is_some(), egui::Button::selectable(self.show_sidebar, "☰"))
                .on_hover_text("Files (Ctrl+B)");
            if sidebar.clicked() {
                actions.push(Action::ToggleSidebar);
            }
            let back = ui.add_enabled(!self.back.is_empty(), egui::Button::new("←")).on_hover_text("Back (Alt+←)");
            if back.clicked() {
                actions.push(Action::Back);
            }
            let fwd = ui
                .add_enabled(!self.forward.is_empty(), egui::Button::new("→"))
                .on_hover_text("Forward (Alt+→)");
            if fwd.clicked() {
                actions.push(Action::Forward);
            }
            let find = ui
                .add_enabled(matches!(self.view, View::Doc(_)), egui::Button::selectable(self.find.open, "🔍"))
                .on_hover_text("Find in page (Ctrl+F)");
            if find.clicked() {
                actions.push(if self.find.open { Action::CloseFind } else { Action::OpenFind });
            }
            let tip = if self.wrap_tables {
                "Tables wrap to fit the window (Alt+Z to keep cells on one line)"
            } else {
                "Tables keep each cell on one line (Alt+Z to wrap them)"
            };
            if ui.add(egui::Button::selectable(self.wrap_tables, "↵")).on_hover_text(tip).clicked() {
                actions.push(Action::ToggleTableWrap);
            }

            // Theme: follow the system -> light -> dark -> follow the system.
            use egui::ThemePreference::{Dark, Light, System};
            let (icon, next, tip) = match ui.ctx().options(|o| o.theme_preference) {
                System => ("◐", Light, concat!("Theme: same as ", system_name!(), " (click for light)")),
                Light => ("☀", Dark, "Theme: light (click for dark)"),
                Dark => (MOON_ICON, System, concat!("Theme: dark (click to follow ", system_name!(), ")")),
            };
            if ui.button(icon).on_hover_text(tip).clicked() {
                ui.ctx().set_theme(next);
            }

            ui.add_space(6.0);
            // A message (such as a link that couldn't be opened) briefly takes the path's place.
            if let Some((message, _)) = &self.status {
                ui.add(egui::Label::new(message.as_str()).truncate());
            } else if let Some(path) = self.current_path() {
                let shown = self
                    .folder
                    .as_ref()
                    .and_then(|f| path.strip_prefix(&f.root).ok())
                    .unwrap_or(path);
                ui.add(egui::Label::new(egui::RichText::new(shown.display().to_string()).weak()).truncate())
                    .on_hover_text(path.display().to_string());
            }
        });
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.exit_after_first_frame {
            return;
        }
        let saved = Saved {
            last_file: self.current_path().map(Path::to_path_buf),
            last_folder: self.folder.as_ref().map(|f| f.root.clone()),
            show_sidebar: self.show_sidebar,
            wrap_tables: self.wrap_tables,
        };
        eframe::set_value(storage, eframe::APP_KEY, &saved);
    }

    /// Benchmark runs leave the user's saved theme, zoom and so on alone.
    fn persist_egui_memory(&self) -> bool {
        !self.exit_after_first_frame
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();

        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            self.open_from_outside(&ctx, &path);
        }

        ctx.input_mut(|i| {
            use egui::{Key, Modifiers, PointerButton};
            if i.consume_key(Modifiers::ALT, Key::ArrowLeft) || i.pointer.button_pressed(PointerButton::Extra1) {
                actions.push(Action::Back);
            }
            if i.consume_key(Modifiers::ALT, Key::ArrowRight) || i.pointer.button_pressed(PointerButton::Extra2) {
                actions.push(Action::Forward);
            }
            if i.consume_key(Modifiers::COMMAND, Key::B) {
                actions.push(Action::ToggleSidebar);
            }
            if i.consume_key(Modifiers::COMMAND, Key::P) {
                actions.push(Action::FocusFilter);
            }
            if i.consume_key(Modifiers::NONE, Key::F5) {
                actions.push(Action::Reload);
            }
            // Shift first: Ctrl+O on its own would also match Ctrl+Shift+O.
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::O) {
                actions.push(Action::ChooseFolder);
            } else if i.consume_key(Modifiers::COMMAND, Key::O) {
                actions.push(Action::ChooseFile);
            }
            if i.consume_key(Modifiers::COMMAND, Key::F) {
                actions.push(Action::OpenFind);
            }
            // As in VS Code, Alt+Z turns wrapping on and off.
            if i.consume_key(Modifiers::ALT, Key::Z) {
                actions.push(Action::ToggleTableWrap);
            }
            if i.consume_key(Modifiers::SHIFT, Key::F3) {
                actions.push(Action::FindPrevious);
            } else if i.consume_key(Modifiers::NONE, Key::F3) {
                actions.push(Action::FindNext);
            }
        });
        // Escape closes the find bar (unless it's clearing the sidebar's filter box).
        let filter_focused = ctx.memory(|m| m.has_focus(filter_id()));
        if self.find.open && !filter_focused && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            actions.push(Action::CloseFind);
        }

        // Zoom: Ctrl+mouse wheel here; egui itself handles Ctrl+Plus, Ctrl+Minus and Ctrl+0.
        let wheel_zoom = ctx.input(|i| i.zoom_delta());
        if wheel_zoom != 1.0 {
            ctx.set_zoom_factor((ctx.zoom_factor() * wheel_zoom).clamp(0.5, 3.0));
        }
        let zoom = ctx.zoom_factor();
        if (zoom - self.last_zoom).abs() > 0.001 {
            self.last_zoom = zoom;
            self.set_status(&ctx, format!("Zoom {:.0}%   (Ctrl+0 resets it)", zoom * 100.0));
        }

        self.sync_watches(&ctx);
        if let Some(changes) = self.watcher.take() {
            self.apply_changes(&ctx, changes);
        }

        if let Some((_, shown_at)) = &self.status {
            let left = STATUS_SECONDS - (ctx.input(|i| i.time) - shown_at);
            if left <= 0.0 {
                self.status = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            }
        }

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui, &mut actions));

        self.update_search();
        if self.find.open && matches!(self.view, View::Doc(_)) {
            let status = self.find_status();
            egui::Panel::top("find").show(ui, |ui| self.find_bar(ui, status, &mut actions));
        }
        // Tell RustMD's code blocks about this frame's matches.
        if let View::Doc(doc) = &self.view {
            let active = self.cache.search_cache_mut(&doc.id).active_search_range().cloned();
            self.highlighter.begin_frame(self.cache.search_ranges(&doc.id), active, self.find.scroll);
        }
        self.find.scroll = false;
        let user_scrolled = ctx.input(egui::InputState::is_scrolling);

        if self.show_sidebar {
            let current = self.current_path().map(Path::to_path_buf);
            if let Some(folder) = &mut self.folder {
                egui::Panel::left("sidebar")
                    .resizable(true)
                    .default_size(250.0)
                    .min_size(150.0)
                    .show(ui, |ui| {
                        if let Some(path) = folder.ui(ui, current.as_deref(), filter_id()) {
                            actions.push(Action::Open(path));
                        }
                    });
            }
        }

        let scroll_delta = if ctx.egui_wants_keyboard_input() { 0.0 } else { keyboard_scroll(&ctx) };
        let Self { view, cache, pending_scroll, scroll_y, folder, math_fn, wrap_tables, .. } = self;
        egui::CentralPanel::default().show(ui, |ui| match view {
            View::Welcome => match folder {
                Some(folder) => centered_message(ui, "Pick a file on the left", &folder.root.display().to_string()),
                None => centered_message(
                    ui,
                    "Drop a Markdown file or folder here",
                    "or run: rustmd README.md   or   rustmd .",
                ),
            },
            View::Error { message, .. } => centered_message(ui, "Couldn't show that", message),
            View::Doc(doc) => {
                let mut area = egui::ScrollArea::vertical().id_salt(doc.id).auto_shrink(false);
                if let Some(y) = pending_scroll.take() {
                    area = area.vertical_scroll_offset(y);
                }
                let output = area.show(ui, |ui| {
                    if scroll_delta != 0.0 {
                        ui.scroll_with_delta(egui::vec2(0.0, scroll_delta));
                    }
                    let available = ui.available_width();
                    let width = available.min(MAX_READING_WIDTH);
                    let side = ((available - width) / 2.0).max(0.0);
                    ui.horizontal_top(|ui| {
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            let mut viewer = CommonMarkViewer::new()
                                .default_implicit_uri_scheme(doc.image_base.as_str())
                                .max_image_width(Some(width as usize))
                                .enable_scroll_to_heading(true)
                                .render_math_fn(Some(math_fn.as_ref()))
                                .wrap_tables(wrap_tables.then(|| tables::min_column_width(ui)));
                            for (info, show) in &doc.code_fns {
                                viewer = viewer.render_codeblock_fn(info.as_str(), Some(show.as_ref()));
                            }
                            viewer.show_with_id(doc.id, ui, cache, &doc.text);
                            // After scrolling by hand, Next continues from what's on screen.
                            cache.sync_active_match(&doc.id, user_scrolled || scroll_delta != 0.0);
                            ui.add_space(24.0);
                        });
                    });
                });
                *scroll_y = output.state.clamped_offset().y;
            }
        });

        // Links clicked this frame. Take them back from egui, so Markdown files open here
        // instead of in whatever app the system has for .md files.
        let clicked: Vec<String> = ctx.output_mut(|o| {
            let mut urls = Vec::new();
            o.commands.retain(|c| match c {
                egui::OutputCommand::OpenUrl(open) => {
                    urls.push(open.url.clone());
                    false
                }
                _ => true,
            });
            urls
        });
        for url in clicked {
            self.follow_link(&ctx, &url);
        }
        for action in actions {
            self.apply(&ctx, frame, action);
        }

        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let painter =
                ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop_overlay")));
            let rect = ctx.content_rect();
            painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha(170));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drop to open",
                egui::FontId::proportional(26.0),
                egui::Color32::WHITE,
            );
        }

        if self.exit_after_first_frame {
            self.frames += 1;
            if self.frames >= 2 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
    }
}

/// Two toolbar symbols differ by platform. Windows draws them all from Segoe UI Symbol. On
/// Linux every toolbar symbol comes from the fonts built into RustMD, because the first symbol
/// none of them has makes egui search the system's fonts, which costs about 0.1 s at start-up;
/// those fonts have no ☾ or ✕, so Linux uses 🌙 and × instead.
#[cfg(windows)]
const MOON_ICON: &str = "☾";
#[cfg(not(windows))]
const MOON_ICON: &str = "🌙";
#[cfg(windows)]
const CLOSE_ICON: &str = "✕";
#[cfg(not(windows))]
const CLOSE_ICON: &str = "×";

/// What the theme button calls the system's own light/dark setting.
#[cfg(windows)]
macro_rules! system_name {
    () => {
        "Windows"
    };
}
#[cfg(not(windows))]
macro_rules! system_name {
    () => {
        "the system"
    };
}
use system_name;

fn filter_id() -> egui::Id {
    egui::Id::unique("sidebar_filter")
}

fn find_id() -> egui::Id {
    egui::Id::unique("find_box")
}

/// The title bar and taskbar icon (the exe's own icon is embedded by build.rs).
fn window_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../assets/icon-64.png")).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData { rgba: image.into_raw(), width, height })
}

/// Where the window goes the very first time: 900 x 640 points (or smaller, on a small
/// screen), centred in the work area, so it doesn't end up partly behind the taskbar.
#[cfg(windows)]
fn first_window_rect() -> Option<(egui::Pos2, egui::Vec2)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};

    /// Roughly the height of the title bar and borders, in points.
    const FRAME: f32 = 40.0;
    let mut work = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: SPI_GETWORKAREA writes one RECT to the pointer it's given.
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0) };
    if ok == 0 {
        return None;
    }
    // SAFETY: no arguments; returns the system DPI.
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let (left, top) = (work.left as f32 / scale, work.top as f32 / scale);
    let (width, height) = ((work.right - work.left) as f32 / scale, (work.bottom - work.top) as f32 / scale);
    let size = egui::vec2(900f32.min(width - 32.0), 640f32.min(height - FRAME - 32.0)).max(egui::vec2(360.0, 240.0));
    let position = egui::pos2(left + (width - size.x) / 2.0, top + (height - size.y - FRAME) / 2.0);
    Some((position, size))
}

/// Arrow keys, Page Up/Down, Space and Home/End scroll the document.
fn keyboard_scroll(ctx: &egui::Context) -> f32 {
    use egui::Key;
    let page = (ctx.content_rect().height() - 80.0).max(40.0);
    ctx.input(|i| {
        if i.key_pressed(Key::Home) {
            f32::MAX / 2.0
        } else if i.key_pressed(Key::End) {
            -f32::MAX / 2.0
        } else if i.key_pressed(Key::PageUp) || (i.modifiers.shift && i.key_pressed(Key::Space)) {
            page
        } else if i.key_pressed(Key::PageDown) || i.key_pressed(Key::Space) {
            -page
        } else if i.key_pressed(Key::ArrowUp) {
            48.0
        } else if i.key_pressed(Key::ArrowDown) {
            -48.0
        } else {
            0.0
        }
    })
}

fn centered_message(ui: &mut egui::Ui, title: &str, detail: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.35);
        ui.heading(title);
        ui.add_space(8.0);
        ui.weak(detail);
    });
}

/// RustMD's own renderers for a document's code blocks: coloured code for each language it
/// uses, and maths for ```` ```math ```` fences.
fn code_hooks(
    highlighter: &Arc<highlight::Highlighter>,
    math: &Arc<math::MathRenderer>,
    text: &str,
) -> Vec<(String, highlight::CodeBlockFn)> {
    highlighter.set_document(text);
    let mut hooks = highlighter.code_block_fns(&highlight::code_fence_infos(text));
    hooks.push(("math".to_owned(), math.math_block_fn()));
    hooks
}

/// Reads a Markdown file as text (invalid UTF-8 is replaced, a BOM dropped) and gives its
/// headings anchors.
fn read_markdown(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    Ok(links::add_heading_anchors(text))
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Looks for a README.md (any letter case) directly inside `dir`.
fn find_readme(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("readme.md"))
        })
}

/// Shows a file (selected) or folder in File Explorer, or the file manager on Linux. Other files
/// linked from a document are shown rather than opened, so a document can't start a program
/// with a single click.
fn show_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("explorer.exe");
        // Windows paths can't contain quotes, so quoting the path here is safe.
        let arg = if path.is_dir() {
            format!("\"{}\"", path.display())
        } else {
            format!("/select,\"{}\"", path.display())
        };
        let _ = std::process::Command::new(explorer).raw_arg(arg).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        // Ask the file manager to show the item selected (the FileManager1 D-Bus interface,
        // which Nautilus, Dolphin, Nemo, Thunar and others provide). If nothing answers, open
        // the folder with xdg-open instead. Only ever a folder: opening the file itself could
        // run it.
        // file:// URIs and the fallback both need an absolute path.
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        std::thread::spawn(move || {
            let uri = links_file_uri(&path);
            let (method, folder) = if path.is_dir() {
                ("org.freedesktop.FileManager1.ShowFolders", path.clone())
            } else {
                ("org.freedesktop.FileManager1.ShowItems", path.parent().map_or_else(|| path.clone(), Path::to_path_buf))
            };
            let shown = std::process::Command::new("gdbus")
                .args(["call", "--session", "--dest", "org.freedesktop.FileManager1"])
                .args(["--object-path", "/org/freedesktop/FileManager1", "--method", method])
                .arg(format!("['{uri}']"))
                .arg("")
                .output()
                .is_ok_and(|o| o.status.success());
            if !shown {
                let _ = std::process::Command::new("xdg-open").arg(folder).spawn();
            }
        });
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = path;
}

/// A `file://` URI for `path`, with everything but unreserved characters and `/`
/// percent-encoded (which also keeps quotes out of the D-Bus argument above).
#[cfg(target_os = "linux")]
fn links_file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// Uses Windows' own UI and code fonts when they exist. egui's built-in fonts stay
/// as fallbacks for any glyphs these don't have. Other platforms keep egui's fonts as they are.
#[cfg(windows)]
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let font_dir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");

    // `first: true` puts the font ahead of egui's own; `false` makes it a last-resort fallback.
    let mut add = |name: &str, files: &[&str], family: egui::FontFamily, first: bool| {
        for file in files {
            let path = font_dir.join(file);
            // Shared with Windows when it can be mapped, otherwise copied.
            let data = match map_font(&path) {
                Some(bytes) => Some(egui::FontData::from_static(bytes)),
                None => std::fs::read(&path).ok().map(egui::FontData::from_owned),
            };
            if let Some(data) = data {
                fonts.font_data.insert(name.to_owned(), Arc::new(data));
                let list = fonts.families.entry(family).or_default();
                if first {
                    list.insert(0, name.to_owned());
                } else {
                    list.push(name.to_owned());
                }
                return;
            }
        }
    };
    add("ui", &["segoeui.ttf"], egui::FontFamily::Proportional, true);
    add("code", &["CascadiaMono.ttf", "consola.ttf"], egui::FontFamily::Monospace, true);
    // Arrows, dingbats, maths and other symbols that neither Segoe UI nor egui's fonts have.
    add("symbols", &["seguisym.ttf"], egui::FontFamily::Proportional, false);

    ctx.set_fonts(fonts);
}

/// Maps a font file into memory, read-only, for the rest of the run, rather than reading it
/// into RustMD's own memory. The pages are the same ones Windows already has for the font, so
/// they don't add to RustMD's private memory (about 3.8 MB for Segoe UI, Consolas and Segoe UI
/// Symbol), and nothing is copied at start-up.
///
/// The file stays open, shared for reading only, so nothing can change it while it's mapped.
/// (Deleting or replacing it, as an update does, is still allowed; the mapping keeps the old
/// contents.)
#[cfg(windows)]
fn map_font(path: &Path) -> Option<&'static [u8]> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, GetFileSizeEx, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: plain Win32 calls with valid arguments. The view is never unmapped and the file
    // handle is never closed (both last for the process), and no writer can open the file while
    // that handle is open, so the returned slice stays valid and unchanged.
    unsafe {
        let file = CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if file == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut size = 0i64;
        let size = match GetFileSizeEx(file, &mut size) {
            0 => None,
            _ => usize::try_from(size).ok().filter(|&s| s > 0),
        };
        let Some(size) = size else {
            CloseHandle(file);
            return None;
        };
        let mapping = CreateFileMappingW(file, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
        if mapping.is_null() {
            CloseHandle(file);
            return None;
        }
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        // The view keeps the mapping alive; the file handle stays open on purpose (see above).
        CloseHandle(mapping);
        if view.Value.is_null() {
            CloseHandle(file);
            return None;
        }
        Some(std::slice::from_raw_parts(view.Value.cast::<u8>(), size))
    }
}

fn setup_style(ctx: &egui::Context) {
    use egui::FontFamily::{Monospace, Proportional};
    use egui::{FontId, TextStyle};

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(28.0, Proportional)),
            (TextStyle::Body, FontId::new(15.0, Proportional)),
            (TextStyle::Monospace, FontId::new(13.5, Monospace)),
            (TextStyle::Button, FontId::new(14.0, Proportional)),
            (TextStyle::Small, FontId::new(11.0, Proportional)),
        ]
        .into();
        style.url_in_tooltip = true;
    });
}
