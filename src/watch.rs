//! Live reload: watches the open folder (and the open file's folder) for changes on disk.
//!
//! Change notifications arrive on the watcher's own thread. They're filtered there, so files
//! RustMD doesn't show (build output, `.git`, ...) never wake the window, and the rest are
//! gathered up until things have been quiet for a moment. An editor saving a file often
//! causes several events in a row, and this turns them into a single reload.

use std::mem;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use notify::event::ModifyKind;
use notify::{EventKind, RecursiveMode, Watcher as _};

use crate::folder::is_skipped_dir;
use crate::links::is_markdown;

/// How long to wait after the last change before reloading.
const QUIET: Duration = Duration::from_millis(120);
/// Reload anyway after this long, even if changes keep coming.
const MAX_WAIT: Duration = Duration::from_millis(1000);

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico"];

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.iter().any(|i| e.eq_ignore_ascii_case(i)))
}

/// A changed path, and whether files appeared, went or were renamed (rather than edited).
pub struct Change {
    pub path: PathBuf,
    pub added_or_removed: bool,
}

#[derive(Default)]
pub struct Changes {
    pub paths: Vec<Change>,
    /// Too much changed to list (the system's change buffer overflowed): reload everything.
    pub everything: bool,
}

#[derive(Default)]
struct Pending {
    changes: Changes,
    first: Option<Instant>,
    last: Option<Instant>,
}

struct Watch {
    dir: PathBuf,
    /// `None` if watching this folder failed; kept so it isn't retried every frame.
    _watcher: Option<notify::RecommendedWatcher>,
}

pub struct Watcher {
    ctx: egui::Context,
    pending: Arc<Mutex<Pending>>,
    tree: Option<Watch>,
    doc: Option<Watch>,
}

impl Watcher {
    pub fn new(ctx: egui::Context) -> Self {
        Self { ctx, pending: Arc::default(), tree: None, doc: None }
    }

    /// Watches `tree` with everything under it, and `doc_dir` on its own. `None` stops that
    /// watch. Does nothing for a watch that's already right, so it's fine to call every frame.
    /// Returns whether a new tree watch started, and an error message if a watch failed.
    pub fn set(&mut self, tree: Option<&Path>, doc_dir: Option<&Path>) -> (bool, Option<String>) {
        let mut error = None;
        let (pending, ctx) = (&self.pending, &self.ctx);
        let tree_started = update(&mut self.tree, tree, RecursiveMode::Recursive, pending, ctx, &mut error);
        update(&mut self.doc, doc_dir, RecursiveMode::NonRecursive, pending, ctx, &mut error);
        (tree_started, error)
    }

    /// The changes gathered so far, once things have been quiet for a moment.
    pub fn take(&self) -> Option<Changes> {
        let mut pending = self.pending.lock().unwrap();
        let (first, last) = (pending.first?, pending.last?);
        let due = (last + QUIET).min(first + MAX_WAIT);
        let now = Instant::now();
        if now < due {
            self.ctx.request_repaint_after(due - now);
            return None;
        }
        pending.first = None;
        pending.last = None;
        Some(mem::take(&mut pending.changes))
    }

    /// Asks for `path` to be looked at again shortly, e.g. when an editor still had it locked.
    pub fn retry(&self, path: PathBuf) {
        push(&self.pending, &self.ctx, Some(Change { path, added_or_removed: false }), false);
    }
}

/// Brings one watch in line with what's wanted. Returns true if it started a new watch.
fn update(
    slot: &mut Option<Watch>,
    wanted: Option<&Path>,
    mode: RecursiveMode,
    pending: &Arc<Mutex<Pending>>,
    ctx: &egui::Context,
    error: &mut Option<String>,
) -> bool {
    match (slot.as_ref(), wanted) {
        (Some(watch), Some(dir)) if watch.dir == dir => false,
        (None, None) => false,
        (_, None) => {
            *slot = None;
            false
        }
        (_, Some(dir)) => {
            let watcher = start(dir, mode, pending, ctx);
            if let Err(e) = &watcher {
                *error = Some(format!("Live reload isn't available for {}: {e}", dir.display()));
            }
            *slot = Some(Watch { dir: dir.to_path_buf(), _watcher: watcher.ok() });
            true
        }
    }
}

fn start(
    dir: &Path,
    mode: RecursiveMode,
    pending: &Arc<Mutex<Pending>>,
    ctx: &egui::Context,
) -> notify::Result<notify::RecommendedWatcher> {
    let root = dir.to_path_buf();
    let pending = Arc::clone(pending);
    let ctx = ctx.clone();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        let event = match result {
            Ok(event) => event,
            Err(_) => return push(&pending, &ctx, None, true),
        };
        if event.need_rescan() {
            return push(&pending, &ctx, None, true);
        }
        let added_or_removed = matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        );
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        for path in event.paths {
            if is_relevant(&root, &path) {
                push(&pending, &ctx, Some(Change { path, added_or_removed }), false);
            }
        }
    })?;
    watcher.watch(dir, mode)?;
    Ok(watcher)
}

fn push(pending: &Mutex<Pending>, ctx: &egui::Context, change: Option<Change>, everything: bool) {
    let now = Instant::now();
    {
        let mut p = pending.lock().unwrap();
        p.changes.paths.extend(change);
        p.changes.everything |= everything;
        p.first.get_or_insert(now);
        p.last = Some(now);
    }
    ctx.request_repaint_after(QUIET);
}

/// Whether a change to `path` could matter: Markdown files, images, and anything that may be a
/// folder, but nothing inside folders the sidebar skips (`.git`, `node_modules`, `target` ...).
fn is_relevant(root: &Path, path: &Path) -> bool {
    let inside = path.strip_prefix(root).unwrap_or(path);
    // Only the folders between the root and the file count, so a root inside ".config" works.
    let in_skipped_dir = inside
        .parent()
        .is_some_and(|dirs| dirs.components().any(|c| is_skipped_dir(&c.as_os_str().to_string_lossy())));
    if in_skipped_dir {
        return false;
    }
    if is_markdown(path) || is_image(path) {
        return true;
    }
    // Anything else only matters if it's a folder the sidebar would show.
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    !is_skipped_dir(&name) && (path.extension().is_none() || path.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn ignores_files_it_never_shows() {
        let root = Path::new(r"C:\notes");
        assert!(is_relevant(root, Path::new(r"C:\notes\a.md")));
        assert!(is_relevant(root, Path::new(r"C:\notes\img\pic.PNG")));
        assert!(is_relevant(root, Path::new(r"C:\notes\new folder")));
        assert!(!is_relevant(root, Path::new(r"C:\notes\build.log")));
        assert!(!is_relevant(root, Path::new(r"C:\notes\.git\index")));
        assert!(!is_relevant(root, Path::new(r"C:\notes\.git\README.md")));
        assert!(!is_relevant(root, Path::new(r"C:\notes\node_modules\pkg\README.md")));
        assert!(!is_relevant(root, Path::new(r"C:\notes\target\doc\x.md")));
        assert!(!is_relevant(root, Path::new(r"C:\notes\.git")), "the folder itself");
        // A hidden file isn't in the sidebar, but it can still be the open document.
        assert!(is_relevant(root, Path::new(r"C:\notes\.scratch.md")));
        // Only folders below the root count, so a root inside ".config" still works.
        assert!(is_relevant(Path::new(r"C:\me\.config\notes"), Path::new(r"C:\me\.config\notes\a.md")));
    }

    #[cfg(not(windows))]
    #[test]
    fn ignores_files_it_never_shows() {
        let root = Path::new("/home/me/notes");
        assert!(is_relevant(root, Path::new("/home/me/notes/a.md")));
        assert!(is_relevant(root, Path::new("/home/me/notes/img/pic.PNG")));
        assert!(is_relevant(root, Path::new("/home/me/notes/new folder")));
        assert!(!is_relevant(root, Path::new("/home/me/notes/build.log")));
        assert!(!is_relevant(root, Path::new("/home/me/notes/.git/index")));
        assert!(!is_relevant(root, Path::new("/home/me/notes/.git/README.md")));
        assert!(!is_relevant(root, Path::new("/home/me/notes/node_modules/pkg/README.md")));
        assert!(!is_relevant(root, Path::new("/home/me/notes/target/doc/x.md")));
        assert!(!is_relevant(root, Path::new("/home/me/notes/.git")), "the folder itself");
        // A hidden file isn't in the sidebar, but it can still be the open document.
        assert!(is_relevant(root, Path::new("/home/me/notes/.scratch.md")));
        // Only folders below the root count, so a root inside ".config" still works.
        assert!(is_relevant(Path::new("/home/me/.config/notes"), Path::new("/home/me/.config/notes/a.md")));
    }

    #[test]
    fn recognises_images() {
        assert!(is_image(Path::new("a.SVG")));
        assert!(!is_image(Path::new("a.md")));
    }
}
