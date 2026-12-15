//! The folder sidebar: finding Markdown files under a folder and showing them as a tree.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use eframe::egui;

use crate::links::is_markdown;

/// Scanning stops after this many Markdown files or folders, so opening a huge folder (a whole
/// drive, say) can't use lots of memory or keep the disk busy for minutes.
const MAX_FILES: usize = 5_000;
pub const MAX_DIRS: usize = 20_000;
pub const MAX_DEPTH: usize = 16;
/// Folders that can be huge and never hold documents worth browsing.
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "__pycache__",
    "$RECYCLE.BIN",
    "System Volume Information",
];
/// The filter list stops here; typing more narrows it down.
const MAX_MATCHES: usize = 300;

struct Node {
    name: String,
    path: PathBuf,
    /// `None` for a file; the contents for a folder.
    children: Option<Vec<Node>>,
}

struct FileEntry {
    path: PathBuf,
    name: String,
    /// The folder it's in, relative to the root ("" at the top level).
    dir: String,
    name_lower: String,
    dir_lower: String,
}

struct Scan {
    nodes: Vec<Node>,
    files: Vec<FileEntry>,
    truncated: bool,
}

pub struct Folder {
    pub root: PathBuf,
    scan: Option<Scan>,
    pending: Option<Receiver<Scan>>,
    filter: String,
    /// Set when the open file changes, so the tree opens its folders and scrolls to it once.
    pub reveal: bool,
}

impl Folder {
    pub fn new(root: PathBuf) -> Self {
        Self { root, scan: None, pending: None, filter: String::new(), reveal: true }
    }

    pub fn contains(&self, path: &Path) -> bool {
        path_starts_with(path, &self.root)
    }

    /// Looks through the folder again. The old tree stays on screen until the new one is ready.
    pub fn rescan(&mut self, ctx: &egui::Context) {
        self.start_scan(ctx);
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let root = self.root.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(scan(&root));
            ctx.request_repaint();
        });
        self.pending = Some(rx);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if self.scan.is_none() && self.pending.is_none() {
            self.start_scan(ctx);
        }
        if let Some(scan) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            // Show the open file once the tree first appears, but not after a rescan:
            // that would undo the user scrolling or folding the tree.
            self.reveal |= self.scan.is_none();
            self.scan = Some(scan);
            self.pending = None;
        }
    }

    /// Whether the folder has been looked through yet (it is when the sidebar is first shown).
    pub fn has_scan(&self) -> bool {
        self.scan.is_some()
    }

    /// Draws the sidebar. Returns the file the user picked, if any.
    pub fn ui(&mut self, ui: &mut egui::Ui, current: Option<&Path>, filter_id: egui::Id) -> Option<PathBuf> {
        self.poll(ui.ctx());
        let mut picked = None;

        ui.add_space(6.0);
        let root_name = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.root.display().to_string());
        ui.strong(root_name).on_hover_text(self.root.display().to_string());
        ui.add_space(2.0);

        let filter = ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .id(filter_id)
                .hint_text("Filter  (Ctrl+P)")
                .desired_width(f32::INFINITY),
        );
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if filter.lost_focus() && escape {
            self.filter.clear();
        }
        ui.add_space(4.0);

        let query = self.filter.trim().to_lowercase();
        let reveal = self.reveal;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let Some(scan) = &self.scan else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Looking for Markdown files");
                });
                return;
            };
            if scan.files.is_empty() {
                ui.weak("No Markdown files here.");
            } else if query.is_empty() {
                tree_ui(ui, &scan.nodes, current, reveal, &mut picked);
            } else {
                let matches = matching(&scan.files, &query);
                if matches.is_empty() {
                    ui.weak("No matches.");
                }
                if filter.lost_focus() && enter {
                    picked = matches.first().map(|f| f.path.clone());
                }
                for f in matches {
                    let selected = current.is_some_and(|c| same_path(c, &f.path));
                    let label = (
                        egui::RichText::new(&f.name),
                        egui::RichText::new(format!("  {}", f.dir)).weak().small(),
                    );
                    if ui.selectable_label(selected, label).clicked() {
                        picked = Some(f.path.clone());
                    }
                }
            }
            if scan.truncated {
                ui.add_space(6.0);
                ui.weak("This folder is very large, so only part of it is listed.");
            }
        });
        if self.scan.is_some() {
            self.reveal = false;
        }
        picked
    }
}

fn tree_ui(ui: &mut egui::Ui, nodes: &[Node], current: Option<&Path>, reveal: bool, picked: &mut Option<PathBuf>) {
    for node in nodes {
        match &node.children {
            Some(children) => {
                let holds_current = reveal && current.is_some_and(|c| path_starts_with(c, &node.path));
                egui::CollapsingHeader::new(&node.name)
                    .id_salt(&node.path)
                    .open(holds_current.then_some(true))
                    .show(ui, |ui| tree_ui(ui, children, current, reveal, picked));
            }
            None => {
                let selected = current.is_some_and(|c| same_path(c, &node.path));
                let response = ui.selectable_label(selected, &node.name);
                if selected && reveal {
                    response.scroll_to_me(Some(egui::Align::Center));
                }
                if response.clicked() {
                    *picked = Some(node.path.clone());
                }
            }
        }
    }
}

/// Files whose name contains the query come first, then those that match on their folder.
fn matching<'a>(files: &'a [FileEntry], query: &str) -> Vec<&'a FileEntry> {
    let by_name = files.iter().filter(|f| f.name_lower.contains(query));
    let by_dir = files.iter().filter(|f| !f.name_lower.contains(query) && f.dir_lower.contains(query));
    by_name.chain(by_dir).take(MAX_MATCHES).collect()
}

#[derive(Default)]
struct Budget {
    files: usize,
    dirs: usize,
    truncated: bool,
}

fn scan(root: &Path) -> Scan {
    let mut budget = Budget::default();
    let mut files = Vec::new();
    let nodes = scan_dir(root, root, 0, &mut budget, &mut files);
    files.sort_by(|a, b| natural_cmp(&a.dir_lower, &b.dir_lower).then_with(|| natural_cmp(&a.name_lower, &b.name_lower)));
    Scan { nodes, files, truncated: budget.truncated }
}

fn scan_dir(dir: &Path, root: &Path, depth: usize, budget: &mut Budget, files: &mut Vec<FileEntry>) -> Vec<Node> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs = Vec::new();
    let mut docs = Vec::new();
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        // Symlinks and junctions are skipped: they can point back up the tree and loop forever.
        if kind.is_symlink() || name.starts_with('.') || is_hidden(&entry) {
            continue;
        }
        if kind.is_dir() {
            if depth < MAX_DEPTH && !is_skipped_dir(&name) {
                dirs.push((name, entry.path()));
            }
        } else if is_markdown(Path::new(&name)) {
            docs.push((name, entry.path()));
        }
    }
    dirs.sort_by(|a, b| natural_cmp(&a.0.to_lowercase(), &b.0.to_lowercase()));
    docs.sort_by(|a, b| natural_cmp(&a.0.to_lowercase(), &b.0.to_lowercase()));

    let mut nodes = Vec::new();
    for (name, path) in dirs {
        if budget.dirs >= MAX_DIRS || budget.files >= MAX_FILES {
            budget.truncated = true;
            break;
        }
        budget.dirs += 1;
        let children = scan_dir(&path, root, depth + 1, budget, files);
        if !children.is_empty() {
            nodes.push(Node { name, path, children: Some(children) });
        }
    }
    for (name, path) in docs {
        if budget.files >= MAX_FILES {
            budget.truncated = true;
            break;
        }
        budget.files += 1;
        let dir = path
            .parent()
            .and_then(|p| p.strip_prefix(root).ok())
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        files.push(FileEntry {
            path: path.clone(),
            name_lower: name.to_lowercase(),
            dir_lower: dir.to_lowercase(),
            name: name.clone(),
            dir,
        });
        nodes.push(Node { name, path, children: None });
    }
    nodes
}

/// Folders the sidebar leaves out: hidden ones (`.git`) and ones that can be huge.
pub fn is_skipped_dir(name: &str) -> bool {
    name.starts_with('.') || SKIP_DIRS.iter().any(|s| name.eq_ignore_ascii_case(s))
}

#[cfg(windows)]
fn is_hidden(entry: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    entry.metadata().is_ok_and(|m| m.file_attributes() & (HIDDEN | SYSTEM) != 0)
}

#[cfg(not(windows))]
fn is_hidden(_entry: &std::fs::DirEntry) -> bool {
    false
}

/// Compares names so that "part 2" sorts before "part 10".
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        match (a.chars().next(), b.chars().next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let a_len = a.find(|c: char| !c.is_ascii_digit()).unwrap_or(a.len());
                let b_len = b.find(|c: char| !c.is_ascii_digit()).unwrap_or(b.len());
                let (na, nb) = (a[..a_len].trim_start_matches('0'), b[..b_len].trim_start_matches('0'));
                let order = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
                if order != Ordering::Equal {
                    return order;
                }
                (a, b) = (&a[a_len..], &b[b_len..]);
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]);
            }
        }
    }
}

/// Windows paths ignore letter case, so `readme.md` and `README.md` are the same file.
#[cfg(windows)]
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// Unix paths are case-sensitive, so `readme.md` and `README.md` are different files.
#[cfg(not(windows))]
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b
}

#[cfg(windows)]
pub fn path_starts_with(path: &Path, base: &Path) -> bool {
    let mut path = path.components();
    base.components()
        .all(|b| path.next().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(b.as_os_str())))
}

#[cfg(not(windows))]
pub fn path_starts_with(path: &Path, base: &Path) -> bool {
    path.starts_with(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_numbers_naturally() {
        let mut v = vec!["part 10", "part 2", "intro", "part 1", "part 02b"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["intro", "part 1", "part 2", "part 02b", "part 10"]);
    }

    #[cfg(windows)]
    #[test]
    fn compares_paths_ignoring_case() {
        assert!(same_path(Path::new(r"C:\Docs\README.md"), Path::new(r"c:\docs\readme.md")));
        assert!(path_starts_with(Path::new(r"C:\Docs\a\b.md"), Path::new(r"c:\docs")));
        assert!(!path_starts_with(Path::new(r"C:\Docs2\b.md"), Path::new(r"C:\Docs")));
    }

    #[cfg(not(windows))]
    #[test]
    fn compares_paths_matching_case() {
        assert!(same_path(Path::new("/docs/README.md"), Path::new("/docs/README.md")));
        assert!(!same_path(Path::new("/docs/README.md"), Path::new("/docs/readme.md")));
        assert!(path_starts_with(Path::new("/docs/a/b.md"), Path::new("/docs")));
        assert!(!path_starts_with(Path::new("/docs/a/b.md"), Path::new("/Docs")));
        assert!(!path_starts_with(Path::new("/docs2/b.md"), Path::new("/docs")));
    }
}
