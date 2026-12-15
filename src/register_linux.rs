//! `rustmd --register` adds RustMD to the "Open with" menu for Markdown files on Linux, for the
//! current user only, so it needs no root. `rustmd --unregister` takes it out again.
//!
//! Desktops build their app lists and "Open with" menus from `.desktop` files, so registering
//! writes `~/.local/share/applications/rustmd.desktop` (and RustMD's icon next to the other
//! user icons). Like the Windows version, neither changes which app opens .md files on a
//! double-click; `xdg-mime default rustmd.desktop text/markdown` does that, if the user wants.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Also the Wayland app id main.rs gives the window, so the desktop matches the two up and
/// shows RustMD's name and icon for it.
pub const APP_ID: &str = "rustmd";
const MIME_TYPES: &str = "text/markdown;text/x-markdown;";

/// Handles `--register` and `--unregister`. Returns false for any other argument.
pub fn run(arg: &std::ffi::OsStr) -> bool {
    let result = match arg.to_str() {
        Some("--register") => register(),
        Some("--unregister") => unregister(),
        _ => return false,
    };
    // A Linux app keeps its terminal output, so unlike on Windows there's no message box.
    match result {
        Ok(message) => println!("{message}"),
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(1);
        }
    }
    true
}

fn register() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Couldn't find rustmd's own path: {e}"))?;
    let data = data_home()?;

    let icon = icon_path(&data);
    write(&icon, include_bytes!("../assets/icon-64.png"))?;

    let entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=RustMD\n\
         GenericName=Markdown Viewer\n\
         Comment=A small, fast Markdown viewer\n\
         Exec={} %f\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         Categories=Utility;TextTools;\n\
         MimeType={MIME_TYPES}\n\
         StartupWMClass={APP_ID}\n",
        exec_arg(&exe)
    );
    let desktop = desktop_path(&data);
    write(&desktop, entry.as_bytes())?;
    refresh(&data);

    Ok(format!(
        "RustMD is now in the \"Open with\" menu for Markdown files, and in the app launcher.\n\
         It opens: {}\n\
         Desktop entry: {}\n\
         If you move rustmd, run it with --register again from the new place.",
        exe.display(),
        desktop.display()
    ))
}

fn unregister() -> Result<String, String> {
    let data = data_home()?;
    for path in [desktop_path(&data), icon_path(&data)] {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Couldn't remove {}: {e}", path.display())),
        }
    }
    refresh(&data);
    Ok("RustMD has been taken out of the \"Open with\" menu and the app launcher.".to_owned())
}

/// `$XDG_DATA_HOME`, or `~/.local/share` when it isn't set (or isn't an absolute path, which
/// the spec says to ignore).
fn data_home() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|d| d.is_absolute()) {
        return Ok(dir);
    }
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".local/share"))
        .ok_or_else(|| "Couldn't find your home folder ($HOME isn't set)".to_owned())
}

fn desktop_path(data: &Path) -> PathBuf {
    data.join("applications").join(format!("{APP_ID}.desktop"))
}

fn icon_path(data: &Path) -> PathBuf {
    data.join("icons/hicolor/64x64/apps").join(format!("{APP_ID}.png"))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("Couldn't write {}: {e}", path.display()))
}

/// The exe's path as one argument of a desktop entry's Exec key: quoted when it needs to be,
/// with the characters the spec reserves inside quotes escaped, and `%` doubled.
fn exec_arg(exe: &Path) -> String {
    let path = exe.to_string_lossy().replace('%', "%%");
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if path.chars().all(plain) {
        return path;
    }
    let mut quoted = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    // Desktop entry values are themselves escaped: each backslash is written twice, and
    // line breaks and tabs (legal in a folder name) as \n, \r and \t, so they can't end the line.
    quoted.replace('\\', r"\\").replace('\n', r"\n").replace('\r', r"\r").replace('\t', r"\t")
}

/// Updates the desktop's caches so the menu and icon change without logging out. Both tools
/// are optional: without them, desktops still pick the change up, just a little later.
fn refresh(data: &Path) {
    let _ = Command::new("update-desktop-database").arg(data.join("applications")).output();
    let _ = Command::new("gtk-update-icon-cache")
        .args(["--quiet", "--ignore-theme-index"])
        .arg(data.join("icons/hicolor"))
        .output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_exec_paths_only_when_needed() {
        assert_eq!(exec_arg(Path::new("/home/me/.local/bin/rustmd")), "/home/me/.local/bin/rustmd");
        assert_eq!(exec_arg(Path::new("/opt/My Apps/rustmd")), "\"/opt/My Apps/rustmd\"");
        assert_eq!(exec_arg(Path::new("/opt/100%/rustmd")), "\"/opt/100%%/rustmd\"");
        // `$` must be escaped inside quotes, and that backslash escaped again for the file.
        assert_eq!(exec_arg(Path::new("/opt/a$b/rustmd")), r#""/opt/a\\$b/rustmd""#);
        // A line break must not end the Exec line (it could add keys of its own).
        assert_eq!(exec_arg(Path::new("/opt/a\nName=x/rustmd")), r#""/opt/a\nName=x/rustmd""#);
    }
}
