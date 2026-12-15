//! `rustmd --register` adds RustMD to the "Open with" menu for Markdown files, for the current
//! user only, so it needs no admin rights. `rustmd --unregister` takes it out again.
//!
//! Neither changes which app opens .md files on a double-click: Windows only lets the user
//! pick that, through "Open with > Choose another app".

use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_NONE, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
    RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteTreeW, RegSetValueExW,
};
use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW};

const CLASSES: &str = r"Software\Classes";
const PROG_ID: &str = "RustMD.Markdown";
const EXTENSIONS: &[&str] = &[".md", ".markdown"];

/// Handles `--register` and `--unregister`. Returns false for any other argument.
pub fn run(arg: &std::ffi::OsStr) -> bool {
    let result = match arg.to_str() {
        Some("--register") => register(),
        Some("--unregister") => unregister(),
        _ => return false,
    };
    match result {
        Ok(message) => report(&message, false),
        Err(message) => report(&message, true),
    }
    true
}

fn register() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Couldn't find rustmd.exe's own path: {e}"))?;
    let exe_name = exe_name(&exe);
    let command = format!("\"{}\" \"%1\"", exe.display());

    // A file type ("ProgID") that Explorer can offer for .md files...
    let prog_id = format!(r"{CLASSES}\{PROG_ID}");
    set(&prog_id, None, "Markdown document")?;
    set(&format!(r"{prog_id}\shell\open"), Some("FriendlyAppName"), "RustMD")?;
    set(&format!(r"{prog_id}\shell\open\command"), None, &command)?;

    // ...the app itself, so it has a proper name in "Choose another app"...
    let app = format!(r"{CLASSES}\Applications\{exe_name}");
    set(&app, Some("FriendlyAppName"), "RustMD")?;
    set(&format!(r"{app}\shell\open\command"), None, &command)?;

    // ...and a link from each extension to it, which is what puts it in "Open with".
    for ext in EXTENSIONS {
        set(&format!(r"{app}\SupportedTypes"), Some(ext), "")?;
        set_empty(&format!(r"{CLASSES}\{ext}\OpenWithProgids"), PROG_ID)?;
    }
    tell_explorer();

    Ok(format!(
        "RustMD is now in the \"Open with\" menu for .md and .markdown files.\n\n\
         It opens: {}\n\n\
         If you move rustmd.exe, run it with --register again from the new place.",
        exe.display()
    ))
}

fn unregister() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Couldn't find rustmd.exe's own path: {e}"))?;
    delete_tree(&format!(r"{CLASSES}\{PROG_ID}"))?;
    delete_tree(&format!(r"{CLASSES}\Applications\{}", exe_name(&exe)))?;
    for ext in EXTENSIONS {
        delete_value(&format!(r"{CLASSES}\{ext}\OpenWithProgids"), PROG_ID)?;
    }
    tell_explorer();
    Ok("RustMD has been taken out of the \"Open with\" menu.".to_owned())
}

fn exe_name(exe: &Path) -> String {
    exe.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "rustmd.exe".to_owned())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set(key: &str, name: Option<&str>, value: &str) -> Result<(), String> {
    let data = wide(value);
    let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };
    write_value(key, name, REG_SZ, bytes)
}

/// An empty value of type REG_NONE, which is what OpenWithProgids entries are.
fn set_empty(key: &str, name: &str) -> Result<(), String> {
    write_value(key, Some(name), REG_NONE, &[])
}

fn write_value(key: &str, name: Option<&str>, kind: REG_VALUE_TYPE, bytes: &[u8]) -> Result<(), String> {
    let key_w = wide(key);
    let name_w = name.map(wide);
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if status != ERROR_SUCCESS {
            return Err(format!("Couldn't create HKCU\\{key} (error {status})"));
        }
        let name_ptr = name_w.as_ref().map_or(std::ptr::null(), |n| n.as_ptr());
        let status = RegSetValueExW(hkey, name_ptr, 0, kind, bytes.as_ptr(), bytes.len() as u32);
        RegCloseKey(hkey);
        if status != ERROR_SUCCESS {
            return Err(format!("Couldn't write to HKCU\\{key} (error {status})"));
        }
    }
    Ok(())
}

fn delete_tree(key: &str) -> Result<(), String> {
    let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) };
    match status {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        _ => Err(format!("Couldn't remove HKCU\\{key} (error {status})")),
    }
}

fn delete_value(key: &str, name: &str) -> Result<(), String> {
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr()) };
    match status {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        _ => Err(format!("Couldn't remove {name} from HKCU\\{key} (error {status})")),
    }
}

/// Lets Explorer know file associations changed, so the menu updates without signing out.
fn tell_explorer() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
}

/// Shows the result in a message box. Release builds are windowed apps, and Windows doesn't
/// connect their output to the terminal that started them, so printing would show nothing.
/// Debug builds are console apps and print instead.
fn report(message: &str, is_error: bool) {
    if cfg!(debug_assertions) {
        println!("{message}");
    } else {
        let icon = if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };
        unsafe { MessageBoxW(std::ptr::null_mut(), wide(message).as_ptr(), wide("RustMD").as_ptr(), MB_OK | icon) };
    }
    if is_error {
        std::process::exit(1);
    }
}
