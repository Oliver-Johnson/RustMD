//! Puts the icon and version details into rustmd.exe on Windows, so File Explorer, the
//! taskbar, Task Manager and the "Open with" menu show RustMD's name and icon.
//!
//! Uses MinGW's `windres` (build.ps1 puts it on PATH; set WINDRES to use another). Without
//! it the build still works, just with a plain exe icon.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/rustmd.ico");
    println!("cargo:rerun-if-changed=assets/rustmd.exe.manifest");
    println!("cargo:rerun-if-env-changed=WINDRES");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" {
        return;
    }
    if target_env != "gnu" {
        println!("cargo:warning=The icon is only embedded with the GNU toolchain (windres)");
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let icon = manifest_dir.join("assets").join("rustmd.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut numbers: Vec<u16> = version.split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect();
    numbers.resize(4, 0);
    let numeric = numbers.iter().map(u16::to_string).collect::<Vec<_>>().join(",");

    let rc = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "RustMD"
      VALUE "ProductName", "RustMD"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "InternalName", "rustmd"
      VALUE "OriginalFilename", "rustmd.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "/"),
    );
    // The application manifest (resource type 24) asks Windows for its segment heap, which hands
    // freed memory back to the system sooner than the default heap.
    let manifest = manifest_dir.join("assets").join("rustmd.exe.manifest");
    let rc = if manifest.exists() {
        format!("{rc}1 24 \"{}\"\n", manifest.display().to_string().replace('\\', "/"))
    } else {
        rc
    };
    let rc_path = out_dir.join("rustmd.rc");
    std::fs::write(&rc_path, rc).expect("write rustmd.rc");

    let object = out_dir.join("rustmd-resources.o");
    let windres = std::env::var("WINDRES").unwrap_or_else(|_| "windres".to_owned());
    let status = Command::new(&windres)
        .arg("--input")
        .arg(&rc_path)
        .arg("--output-format=coff")
        .arg("--output")
        .arg(&object)
        .status();
    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", object.display()),
        Ok(s) => println!("cargo:warning=windres failed ({s}); building without the icon"),
        Err(e) => println!("cargo:warning=windres not found ({e}); building without the icon"),
    }
}
