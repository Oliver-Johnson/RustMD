# RustMD

A small, fast Markdown viewer for Windows and Linux, written in Rust.

![RustMD showing a folder of Markdown files](docs/screenshot.png)

RustMD opens in about a fifth of a second and is a single file with nothing else to install:
a 13.6 MB exe on Windows, where it uses around 50 MB of memory, or a 19.5 MB program on Linux,
where it uses around 105 MB (most of that is the graphics driver, shared with other apps).
It only shows Markdown; editing is up to your editor, and RustMD updates as you save.

## Features

- GitHub-flavoured Markdown: tables, task lists, footnotes, alerts, images (including SVG)
- Tables wrap their text to fit the window, without squeezing any column below a few words
  (a table that still doesn't fit scrolls sideways); Alt+Z or the ↵ button keeps each cell
  on one line instead
- A sidebar with every Markdown file in a folder, and a filter box (Ctrl+P)
- Find in page (Ctrl+F), including inside code blocks, with match case, whole words and
  regular expressions
- Links to other Markdown files open in RustMD, with Back and Forward like a browser;
  links to headings jump to them, using the same anchors as GitHub
- Live reload: the page and the file list update when files change on disk
- Syntax colouring for about 200 languages (via [two-face](https://crates.io/crates/two-face)),
  plus a built-in colourer for PowerShell
- LaTeX maths: `$inline$`, `$$display$$` and ```` ```math ```` blocks
  (via [latex-rust](https://crates.io/crates/latex-rust))
- Light and dark themes (or follow the system's setting), zoom, and it remembers the window,
  theme, zoom, table wrapping and the last file you had open
- "Open with" for `.md` files, for the current user only (no admin or root rights)

Links to web pages open in your browser. Links to other local files are shown in File
Explorer (or your file manager, on Linux) rather than opened, so a document can't start a
program with one click.

## Download

Download RustMD from the [latest release](https://github.com/Oliver-Johnson/RustMD/releases/latest),
or build it yourself ([Windows](#building-and-installing-on-windows),
[Linux](#building-and-installing-on-linux)). Each download has a `.sha256` file next to it on the
release page, if you'd like to check it.

### On Windows

1. Download `rustmd-windows-x64.zip`. Before extracting it, right-click it, choose
   **Properties**, tick **Unblock** and click OK. RustMD isn't signed, so without this, Windows
   SmartScreen warns that it's from an unknown publisher when it first starts. (If you see that
   warning, choose **More info**, then **Run anyway**.)
2. Extract it, then in the extracted folder right-click `install.ps1` and choose
   **Run with PowerShell** (on Windows 11 it may be under **Show more options**).

That copies RustMD to `%LOCALAPPDATA%\Programs\RustMD` and adds it to the Start menu and to
"Open with" for `.md` files, with no admin rights needed. A message box confirms it. To update,
close RustMD and do the same with the newer download. You can also skip `install.ps1` and run
`rustmd.exe` from wherever you like.

To remove RustMD, close it and open the extracted folder in File Explorer (extract the
download again if you've deleted it). Click the address bar, type `powershell` and press
Enter, then run:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1 -Uninstall
```

Windows doesn't let PowerShell run scripts by default, so `.\install.ps1 -Uninstall` on its own
fails. `-ExecutionPolicy Bypass` allows it for this one command, the same way **Run with
PowerShell** does. Your settings in `%APPDATA%\RustMD` are kept; delete that folder to remove
them too.

### On Linux

Download `rustmd-linux-x64.tar.gz`, then:

```sh
tar -xzf rustmd-linux-x64.tar.gz
cd rustmd-linux-x64
./install.sh     # copies it to ~/.local/bin/rustmd, adds it to the app launcher and "Open with"
```

`./install.sh --uninstall` removes it. The download runs on x86-64 systems with glibc 2.35 or
newer: Ubuntu 22.04, Debian 12, Fedora 36 or later, and current Arch. On ARM, build it
yourself. What RustMD needs at run time is listed [below](#building-and-installing-on-linux);
a desktop install already has it.

## Using it

Start it from the Start menu or your app launcher, open a `.md` file with it, or run it from
a terminal (using its full path, or with its folder on your PATH):

```sh
rustmd notes.md        # one file (Ctrl+B shows the other files in its folder)
rustmd .               # a folder, starting with its README if it has one
rustmd                 # carry on where you left off
```

You can also drag a file or folder onto the window, or use Ctrl+O.

| Keys | Does |
|------|------|
| Ctrl+O / Ctrl+Shift+O | Open a file / a folder |
| Ctrl+F | Find in page; Enter / Shift+Enter (or F3 / Shift+F3) for the next / previous match, Esc to close |
| Alt+← / Alt+→ | Back / Forward (the mouse's side buttons too) |
| Alt+Z | Wrap tables to fit the window, or keep each cell on one line |
| Ctrl+B | Show or hide the file list |
| Ctrl+P | Filter the file list; Enter opens the first match |
| F5 | Reload the page and the file list |
| Ctrl+Plus / Ctrl+Minus / Ctrl+0, or Ctrl+wheel | Zoom |
| ↑ ↓, Page Up/Down, Space, Home/End | Scroll |

## Building and installing on Windows

RustMD builds with the GNU Rust toolchain (`stable-x86_64-pc-windows-gnu`) and needs MinGW-w64
for its assembler and resource compiler:

```powershell
winget install --id BrechtSanders.WinLibs.POSIX.UCRT -e
```

Then, from this folder:

```powershell
.\install.ps1
```

That builds `dist\rustmd.exe` (about 4 minutes from scratch), copies it to
`%LOCALAPPDATA%\Programs\RustMD` and adds it to the Start menu and "Open with". Run it again
after changing or pulling the code to rebuild and update the installed copy, or run
`.\install.ps1 -Uninstall` to remove it. Settings are kept in `%APPDATA%\RustMD`.

To build without installing, run `.\build.ps1`. `.\install.ps1 -NoBuild` installs what's
already in `dist\` without building again.

RustMD draws with OpenGL by default. On a machine without a working OpenGL driver (some
virtual machines and remote sessions), install with `.\install.ps1 -Backend wgpu` instead,
which uses Direct3D 12 and is larger and slower to start.

## Building and installing on Linux

These steps are for Arch Linux; other distributions need the same things under their own
package names. You need Rust (through rustup):

```sh
sudo pacman -S --needed rustup
rustup default stable
```

Then, from this folder:

```sh
./install.sh
```

That builds `dist/rustmd` (about 5½ minutes from scratch), copies it to `~/.local/bin/rustmd`
and adds it to the app launcher and "Open with". Run it again after changing or pulling the
code to rebuild and update the installed copy, or run `./install.sh --uninstall` to remove it.
Settings are kept in `~/.local/share/rustmd`.

To build without installing, run `./build.sh`. `./install.sh --no-build` installs what's
already in `dist/` without building again.

`install.sh` runs `rustmd --register`, which writes `~/.local/share/applications/rustmd.desktop`
and RustMD's icon; `rustmd --unregister` removes them. Neither changes which app opens `.md`
files by default. To make RustMD the default:

```sh
xdg-mime default rustmd.desktop text/markdown
```

RustMD runs on Wayland (Hyprland, GNOME, KDE and others) and on X11. A desktop install already
has everything it uses at run time:

- OpenGL (Mesa) for drawing. Without a working OpenGL driver, install with
  `./install.sh --backend wgpu` instead, which uses Vulkan.
- `xdg-desktop-portal` with a file chooser back end (such as `xdg-desktop-portal-gtk` or
  `-kde`) for the Ctrl+O dialogs.
- A file manager that supports the `org.freedesktop.FileManager1` D-Bus interface (Nautilus,
  Dolphin, Nemo, Thunar and Omarchy's Folio do) to show linked files with them selected. Without
  one, RustMD opens the file's folder with `xdg-open`.
- Fontconfig and the system fonts, for scripts egui's built-in fonts don't cover. The toolbar's
  symbols are built in.

Live reload watches the open folder and the folders in its file list, skipping hidden folders
and ones like `target` and `node_modules`, as the file list does. Linux limits how many folders one user
can watch (`fs.inotify.max_user_watches`). In a very large folder tree RustMD may show "Live
reload isn't available for …" in the toolbar; F5 still reloads the page and the file list.

## How it's made

- [eframe/egui](https://github.com/emilk/egui) for the window, and
  [egui_commonmark](https://github.com/lampsitter/egui_commonmark) (pulldown-cmark) for the Markdown.
  `vendor/egui_commonmark` is a copy of it with tables that wrap; `PATCHED.md` there lists the
  changes
- [notify](https://crates.io/crates/notify) for live reload (ReadDirectoryChangesW on Windows,
  inotify on Linux)
- [rfd](https://crates.io/crates/rfd) for the Open dialogs (the desktop's file chooser portal on
  Linux)
- Code colouring and maths each run on a background thread and keep their results, so pages
  with lots of code or formulas don't slow down scrolling
- The code is the same on both systems except where they differ: `src/register.rs` (Windows
  registry) and `src/register_linux.rs` (desktop entry) for "Open with", and `#[cfg(windows)]`
  sections for paths, which ignore letter case on Windows and not on Linux
- GitHub Actions (`.github/workflows/ci.yml`) tests, builds and starts RustMD on Windows and
  Linux for every push, and packages the downloads. Pushing a version tag (`git tag v0.1.0`,
  `git push origin v0.1.0`) publishes them as a release; the tag has to match the version in
  `Cargo.toml`
- `bench\bench.ps1` times RustMD against Notepad on Windows (with Notepad closed first)
- `samples\` has test pages for every feature

## Licence

RustMD is licensed under either of

- the MIT licence ([LICENSE-MIT](LICENSE-MIT))
- the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option. Unless you say otherwise, any contribution you submit for inclusion in RustMD,
as defined in the Apache License 2.0, is licensed the same way, with no other terms or
conditions.

The downloads also include `THIRD-PARTY-NOTICES.md`, with the licences of the Rust crates,
fonts and syntax definitions built into RustMD. `packaging/notices.sh` writes it.

## Third-party assets

The program includes the STIX Two Math font (SIL Open Font License 1.1, via latex-rust) and
syntax definitions collected by the `bat` project (various open-source licences, via two-face).
The icon uses the Markdown mark, which is in the public domain. `vendor/egui_commonmark` is
egui_commonmark by Erlend Walstad (MIT or Apache-2.0, licence files included there).
