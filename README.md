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
.\build.ps1      # builds dist\rustmd.exe (about 4 minutes from scratch)
.\install.ps1    # copies it to %LOCALAPPDATA%\Programs\RustMD, adds it to the Start menu and "Open with"
```

Run `.\install.ps1` again after rebuilding to update the installed copy, or
`.\install.ps1 -Uninstall` to remove it. Settings are kept in `%APPDATA%\RustMD`.

RustMD draws with OpenGL by default. On a machine without a working OpenGL driver (some
virtual machines and remote sessions), build with `.\build.ps1 -Backend wgpu` instead, which
uses Direct3D 12 and is larger and slower to start.

## Building and installing on Linux

These steps are for Arch Linux; other distributions need the same things under their own
package names. You need Rust (through rustup):

```sh
sudo pacman -S --needed rustup
rustup default stable
```

Then, from this folder:

```sh
./build.sh       # builds dist/rustmd (about 5½ minutes from scratch)
./install.sh     # copies it to ~/.local/bin/rustmd, adds it to the app launcher and "Open with"
```

Run `./install.sh` again after rebuilding to update the installed copy, or
`./install.sh --uninstall` to remove it. Settings are kept in `~/.local/share/rustmd`.

`install.sh` runs `rustmd --register`, which writes `~/.local/share/applications/rustmd.desktop`
and RustMD's icon; `rustmd --unregister` removes them. Neither changes which app opens `.md`
files by default. To make RustMD the default:

```sh
xdg-mime default rustmd.desktop text/markdown
```

RustMD runs on Wayland (Hyprland, GNOME, KDE and others) and on X11. A desktop install already
has everything it uses at run time:

- OpenGL (Mesa) for drawing. Without a working OpenGL driver, build with
  `./build.sh --backend wgpu` instead, which uses Vulkan.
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
  Linux for every push
- `bench\bench.ps1` times RustMD against Notepad on Windows (with Notepad closed first)
- `samples\` has test pages for every feature

## Third-party assets

The program includes the STIX Two Math font (SIL Open Font License 1.1, via latex-rust) and
syntax definitions collected by the `bat` project (various open-source licences, via two-face).
The icon uses the Markdown mark, which is in the public domain. `vendor/egui_commonmark` is
egui_commonmark by Erlend Walstad (MIT or Apache-2.0, licence files included there).
