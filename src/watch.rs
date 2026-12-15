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
    /// Failure from Linux's background tree watcher, picked up on the next `set`.
    #[cfg(target_os = "linux")]
    error: Option<String>,
}

struct Watch {
    dir: PathBuf,
    /// `None` if watching this folder failed; kept so it isn't retried every frame.
    _watcher: Option<notify::RecommendedWatcher>,
}

pub struct Watcher {
    ctx: egui::Context,
    pending: Arc<Mutex<Pending>>,
    #[cfg(target_os = "linux")]
    tree: Option<linux::TreeWatch>,
    #[cfg(not(target_os = "linux"))]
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
        #[cfg(target_os = "linux")]
        let tree_started = linux::update_tree(&mut self.tree, tree, pending, ctx);
        #[cfg(not(target_os = "linux"))]
        let tree_started = update(&mut self.tree, tree, RecursiveMode::Recursive, pending, ctx, &mut error);
        update(&mut self.doc, doc_dir, RecursiveMode::NonRecursive, pending, ctx, &mut error);
        #[cfg(target_os = "linux")]
        if let Some(tree_error) = pending.lock().unwrap().error.take() {
            error.get_or_insert(tree_error);
        }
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
        handle_event(&root, result, &pending, &ctx);
    })?;
    watcher.watch(dir, mode)?;
    Ok(watcher)
}

fn handle_event(root: &Path, result: notify::Result<notify::Event>, pending: &Mutex<Pending>, ctx: &egui::Context) {
    let event = match result {
        Ok(event) => event,
        Err(_) => return push(pending, ctx, None, true),
    };
    if event.need_rescan() {
        return push(pending, ctx, None, true);
    }
    let added_or_removed = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    );
    if matches!(event.kind, EventKind::Access(_)) {
        return;
    }
    for path in event.paths {
        if is_relevant(root, &path) {
            push(pending, ctx, Some(Change { path, added_or_removed }), false);
        }
    }
}

/// On Linux, notify's recursive mode walks the whole tree synchronously and adds an inotify watch
/// to every folder — including `.git`, `target` and `node_modules`. Instead we walk on a background
/// thread, watch each shown folder non-recursively, and pick up new folders as they appear.
#[cfg(target_os = "linux")]
mod linux {
    use std::collections::VecDeque;
    use std::ops::ControlFlow;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};

    use eframe::egui;
    use notify::event::{CreateKind, ModifyKind, RenameMode};
    use notify::{ErrorKind, EventKind, RecursiveMode, Watcher as _};

    use super::{Pending, handle_event};
    use crate::folder::is_skipped_dir;

    // The sidebar's own limits, so the watcher never goes deeper or wider than it shows.
    use crate::folder::{MAX_DEPTH, MAX_DIRS};

    enum TreeMsg {
        Add(PathBuf),
        Stop,
    }

    pub(super) struct TreeWatch {
        dir: PathBuf,
        cancel: Arc<AtomicBool>,
        tx: mpsc::Sender<TreeMsg>,
    }

    impl Drop for TreeWatch {
        fn drop(&mut self) {
            self.cancel.store(true, Ordering::Release);
            let _ = self.tx.send(TreeMsg::Stop);
        }
    }

    /// Brings the Linux tree watch in line with `wanted` without blocking the UI thread.
    pub(super) fn update_tree(
        slot: &mut Option<TreeWatch>,
        wanted: Option<&Path>,
        pending: &Arc<Mutex<Pending>>,
        ctx: &egui::Context,
    ) -> bool {
        match (slot.as_ref(), wanted) {
            (Some(watch), Some(dir)) if watch.dir == dir => false,
            (None, None) => false,
            (_, None) => {
                *slot = None;
                pending.lock().unwrap().error = None;
                false
            }
            (_, Some(dir)) => {
                // Drop the old watch first so its cancel flag is set before clearing any error.
                *slot = None;
                pending.lock().unwrap().error = None;
                *slot = Some(start_tree(dir, pending, ctx));
                true
            }
        }
    }

    fn start_tree(dir: &Path, pending: &Arc<Mutex<Pending>>, ctx: &egui::Context) -> TreeWatch {
        let root = dir.to_path_buf();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();

        let worker_root = root.clone();
        let worker_cancel = Arc::clone(&cancel);
        let worker_tx = tx.clone();
        let pending = Arc::clone(pending);
        let ctx = ctx.clone();
        std::thread::spawn(move || run_tree(worker_root, worker_cancel, worker_tx, rx, pending, ctx));

        TreeWatch { dir: root, cancel, tx }
    }

    fn run_tree(
        root: PathBuf,
        cancel: Arc<AtomicBool>,
        dir_tx: mpsc::Sender<TreeMsg>,
        dir_rx: mpsc::Receiver<TreeMsg>,
        pending: Arc<Mutex<Pending>>,
        ctx: egui::Context,
    ) {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let cb_root = root.clone();
        let cb_cancel = Arc::clone(&cancel);
        let cb_pending = Arc::clone(&pending);
        let cb_ctx = ctx.clone();
        let mut watcher = match notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
            if cb_cancel.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(event) = &result
                && is_new_dir_event(&event.kind)
            {
                // Queue new folders on the worker thread; calling `watch` from inside notify's
                // callback would deadlock its inotify event loop.
                for path in &event.paths {
                    if dir_depth(&cb_root, path).is_some() {
                        let _ = dir_tx.send(TreeMsg::Add(path.clone()));
                    }
                }
            }
            handle_event(&cb_root, result, &cb_pending, &cb_ctx);
        }) {
            Ok(w) => w,
            Err(e) => {
                report_error(&pending, &ctx, &cancel, &root, &e);
                return;
            }
        };

        let mut root_failed = false;
        let mut reported_limit = false;
        walk_dirs(&root, 0, &cancel, |dir| {
            let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive) else {
                return ControlFlow::Continue(());
            };
            if dir == root {
                report_error(&pending, &ctx, &cancel, &root, &e);
                root_failed = true;
                return ControlFlow::Break(());
            }
            if matches!(e.kind, ErrorKind::MaxFilesWatch) {
                if !reported_limit {
                    report_error(&pending, &ctx, &cancel, &root, &e);
                    reported_limit = true;
                }
                return ControlFlow::Break(());
            }
            // A subfolder may have vanished or be unreadable; carry on with the rest.
            ControlFlow::Continue(())
        });
        if root_failed || cancel.load(Ordering::Relaxed) {
            return;
        }

        // Keep `watcher` alive and register newly created or moved-in folders until stopped.
        while let Ok(TreeMsg::Add(path)) = dir_rx.recv() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Some(depth) = dir_depth(&root, &path) else {
                continue;
            };
            // `symlink_metadata` skips files (from rename events) and symlinks to folders.
            if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            walk_dirs(&path, depth, &cancel, |dir| {
                if let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive)
                    && matches!(e.kind, ErrorKind::MaxFilesWatch)
                {
                    if !reported_limit {
                        report_error(&pending, &ctx, &cancel, &root, &e);
                        reported_limit = true;
                    }
                    return ControlFlow::Break(());
                }
                ControlFlow::Continue(())
            });
        }
    }

    /// Walks `start` and its non-skipped subfolders (matching `folder.rs`), calling `visit` on
    /// each folder before reading it so a watch is in place before its children are listed.
    pub(super) fn walk_dirs(
        start: &Path,
        start_depth: usize,
        cancel: &AtomicBool,
        mut visit: impl FnMut(&Path) -> ControlFlow<()>,
    ) {
        let mut queue = VecDeque::from([(start.to_path_buf(), start_depth)]);
        let mut dirs = 0usize;
        while let Some((dir, depth)) = queue.pop_front() {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            if visit(&dir).is_break() {
                return;
            }
            if depth >= MAX_DEPTH || dirs >= MAX_DIRS {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_symlink() || !kind.is_dir() {
                    continue;
                }
                if is_skipped_dir(&entry.file_name().to_string_lossy()) {
                    continue;
                }
                if dirs >= MAX_DIRS {
                    break;
                }
                dirs += 1;
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }

    /// Depth of `path` beneath `root`, or `None` if it's outside `root`, too deep, or under a
    /// skipped folder. Only components below `root` count, so a root inside `.config` works.
    fn dir_depth(root: &Path, path: &Path) -> Option<usize> {
        let rel = path.strip_prefix(root).ok()?;
        let mut depth = 0usize;
        for component in rel.components() {
            if is_skipped_dir(&component.as_os_str().to_string_lossy()) {
                return None;
            }
            depth += 1;
            if depth > MAX_DEPTH {
                return None;
            }
        }
        Some(depth)
    }

    fn is_new_dir_event(kind: &EventKind) -> bool {
        matches!(
            kind,
            EventKind::Create(CreateKind::Folder | CreateKind::Any)
                | EventKind::Modify(ModifyKind::Name(RenameMode::To | RenameMode::Any))
        )
    }

    fn report_error(
        pending: &Mutex<Pending>,
        ctx: &egui::Context,
        cancel: &AtomicBool,
        root: &Path,
        err: &notify::Error,
    ) {
        {
            let mut p = pending.lock().unwrap();
            if cancel.load(Ordering::Acquire) {
                return;
            }
            p.error = Some(format!("Live reload isn't available for {}: {err}", root.display()));
        }
        ctx.request_repaint();
    }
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

    #[cfg(target_os = "linux")]
    mod linux_tests {
        use std::collections::HashSet;
        use std::ops::ControlFlow;
        use std::os::unix::fs::symlink;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        use super::*;

        struct TempDir(PathBuf);

        impl TempDir {
            fn new(label: &str) -> Self {
                static NEXT: AtomicUsize = AtomicUsize::new(0);
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!("rustmd-watch-{label}-{}-{n}", std::process::id()));
                let _ = std::fs::remove_dir_all(&path);
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }

            fn path(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        fn wait_for_path(watcher: &Watcher, target: &Path, timeout: Duration) -> Option<Vec<PathBuf>> {
            let deadline = Instant::now() + timeout;
            let mut seen = Vec::new();
            while Instant::now() < deadline {
                if let Some(changes) = watcher.take() {
                    seen.extend(changes.paths.into_iter().map(|c| c.path));
                    if seen.iter().any(|p| p == target) {
                        return Some(seen);
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            None
        }

        /// Writes a probe file until the background watch reports it, confirming `root` is watched.
        fn wait_until_active(watcher: &Watcher, root: &Path) {
            let probe = root.join("probe.md");
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut last_write = Instant::now() - Duration::from_secs(1);
            let mut n = 0usize;
            while Instant::now() < deadline {
                if let Some(changes) = watcher.take()
                    && changes.paths.iter().any(|c| c.path == probe)
                {
                    return;
                }
                // Re-write slightly slower than `QUIET` so an already-delivered event can flush.
                if last_write.elapsed() >= Duration::from_millis(160) {
                    n += 1;
                    std::fs::write(&probe, format!("probe {n}")).unwrap();
                    last_write = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("watch on {} never became active", root.display());
        }

        #[test]
        fn walk_skips_hidden_and_ignored_dirs() {
            let temp = TempDir::new("walk");
            let root = temp.path();

            for dir in [
                "docs/sub",
                "notes",
                ".git/objects",
                ".hidden/inside",
                "node_modules/pkg",
                "target/debug",
                "Target/release",
                "__pycache__/sub",
            ] {
                std::fs::create_dir_all(root.join(dir)).unwrap();
            }
            std::fs::write(root.join("README.md"), "# hi").unwrap();
            symlink(root.join("notes"), root.join("docs/link_to_notes")).unwrap();

            let cancel = AtomicBool::new(false);
            let mut visited = HashSet::new();
            linux::walk_dirs(root, 0, &cancel, |dir| {
                visited.insert(dir.to_path_buf());
                ControlFlow::Continue(())
            });

            let expected: HashSet<PathBuf> = [
                root.to_path_buf(),
                root.join("docs"),
                root.join("docs/sub"),
                root.join("notes"),
            ]
            .into_iter()
            .collect();
            assert_eq!(visited, expected);

            // Setting the cancel flag stops the walk before visiting anything.
            cancel.store(true, Ordering::Relaxed);
            let mut after_cancel = Vec::new();
            linux::walk_dirs(root, 0, &cancel, |dir| {
                after_cancel.push(dir.to_path_buf());
                ControlFlow::Continue(())
            });
            assert!(after_cancel.is_empty());
        }

        #[test]
        fn walk_allows_root_inside_hidden_dir() {
            let temp = TempDir::new("hidden-root");
            let root = temp.path().join(".config/notes");
            std::fs::create_dir_all(root.join("sub")).unwrap();
            std::fs::create_dir_all(root.join(".git")).unwrap();

            let cancel = AtomicBool::new(false);
            let mut visited = HashSet::new();
            linux::walk_dirs(&root, 0, &cancel, |dir| {
                visited.insert(dir.to_path_buf());
                ControlFlow::Continue(())
            });

            let expected: HashSet<PathBuf> = [root.clone(), root.join("sub")].into_iter().collect();
            assert_eq!(visited, expected);
        }

        #[test]
        fn watches_directory_created_after_start() {
            let temp = TempDir::new("created-dir");
            let root = temp.path();

            let mut watcher = Watcher::new(egui::Context::default());
            let (started, error) = watcher.set(Some(root), None);
            assert!(started);
            assert!(error.is_none());
            wait_until_active(&watcher, root);

            let fresh = root.join("fresh");
            std::fs::create_dir(&fresh).unwrap();
            assert!(
                wait_for_path(&watcher, &fresh, Duration::from_secs(3)).is_some(),
                "new folder should be reported"
            );

            let note = fresh.join("note.md");
            std::fs::write(&note, "# created").unwrap();
            assert!(
                wait_for_path(&watcher, &note, Duration::from_secs(3)).is_some(),
                "Markdown file inside newly created folder should be reported"
            );
        }

        #[test]
        fn watches_directory_moved_in_with_subdirectories() {
            let temp = TempDir::new("moved-dir");
            let root = temp.path().join("root");
            let staged = temp.path().join("staged");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::create_dir_all(staged.join("nested")).unwrap();

            let mut watcher = Watcher::new(egui::Context::default());
            watcher.set(Some(&root), None);
            wait_until_active(&watcher, &root);

            let moved = root.join("moved");
            std::fs::rename(&staged, &moved).unwrap();
            assert!(
                wait_for_path(&watcher, &moved, Duration::from_secs(3)).is_some(),
                "moved-in folder should be reported"
            );

            let doc = moved.join("nested/doc.md");
            std::fs::write(&doc, "# moved").unwrap();
            assert!(
                wait_for_path(&watcher, &doc, Duration::from_secs(3)).is_some(),
                "Markdown file inside moved-in subfolder should be reported"
            );
        }

        #[test]
        fn replacing_tree_discards_old_watch() {
            let temp = TempDir::new("replace");
            let dir_a = temp.path().join("a");
            let dir_b = temp.path().join("b");
            std::fs::create_dir_all(&dir_a).unwrap();
            std::fs::create_dir_all(&dir_b).unwrap();

            let mut watcher = Watcher::new(egui::Context::default());
            watcher.set(Some(&dir_a), None);
            wait_until_active(&watcher, &dir_a);

            let (started, error) = watcher.set(Some(&dir_b), None);
            assert!(started);
            assert!(error.is_none());
            wait_until_active(&watcher, &dir_b);

            let old_file = dir_a.join("after_switch.md");
            let new_file = dir_b.join("live.md");
            std::fs::write(&old_file, "# old").unwrap();
            std::fs::write(&new_file, "# new").unwrap();

            let seen = wait_for_path(&watcher, &new_file, Duration::from_secs(3))
                .expect("new tree should report changes");
            assert!(!seen.contains(&old_file), "old tree should no longer report changes");
        }

        #[test]
        fn reports_error_when_root_cannot_be_watched() {
            let temp = TempDir::new("missing");
            let missing = temp.path().join("does-not-exist");

            let mut watcher = Watcher::new(egui::Context::default());
            // The background walk may fail fast enough for the very first call to report it.
            let (started, mut reported) = watcher.set(Some(&missing), None);
            assert!(started);

            let deadline = Instant::now() + Duration::from_secs(3);
            while reported.is_none() && Instant::now() < deadline {
                let (again, err) = watcher.set(Some(&missing), None);
                assert!(!again);
                if err.is_some() {
                    reported = err;
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(reported.is_some(), "missing root should report an error on a later set");
            // Reported once; later frames don't repeat it.
            assert_eq!(watcher.set(Some(&missing), None), (false, None));
        }
    }
}
