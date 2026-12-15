# RustMD

A small, fast Markdown viewer for Windows, written in Rust.

![RustMD showing a folder of Markdown files](docs/screenshot.png)

RustMD opens in about a fifth of a second, uses around 60 MB of memory and is a single
13 MB exe with nothing else to install. It only shows Markdown; editing is up to your
editor, and RustMD updates as you save.

## Features

- GitHub-flavoured Markdown: tables, task lists, footnotes, alerts, images (including SVG)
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
- Light and dark themes (or follow Windows), zoom, and it remembers the window, theme, zoom
  and the last file you had open
- "Open with" for `.md` files, for the current user only (no admin rights)

Links to web pages open in your browser. Links to other local files are shown in File
Explorer rather than opened, so a document can't start a program with one click.

## Using it

Start it from the Start menu, open a `.md` file with it, or run it from a terminal (using its
full path, or with its folder on your PATH):

```powershell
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
| Ctrl+B | Show or hide the file list |
| Ctrl+P | Filter the file list; Enter opens the first match |
| F5 | Reload the page and the file list |
| Ctrl+Plus / Ctrl+Minus / Ctrl+0, or Ctrl+wheel | Zoom |
| ↑ ↓, Page Up/Down, Space, Home/End | Scroll |

## Building and installing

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

## How it's made

- [eframe/egui](https://github.com/emilk/egui) for the window, and
  [egui_commonmark](https://github.com/lampsitter/egui_commonmark) (pulldown-cmark) for the Markdown
- [notify](https://crates.io/crates/notify) for live reload
- Code colouring and maths each run on a background thread and keep their results, so pages
  with lots of code or formulas don't slow down scrolling
- `bench\bench.ps1` times RustMD against Notepad (with Notepad closed first)
- `samples\` has test pages for every feature

## Third-party assets

The exe includes the STIX Two Math font (SIL Open Font License 1.1, via latex-rust) and syntax
definitions collected by the `bat` project (various open-source licences, via two-face). The
icon uses the Markdown mark, which is in the public domain.
