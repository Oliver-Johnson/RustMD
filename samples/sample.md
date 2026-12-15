# RustMD sample

A short page that uses most of GitHub-flavoured Markdown, for checking the renderer.
Here is **bold**, *italic*, ~~struck out~~, `inline code` and a [link to the Rust site](https://www.rust-lang.org).

## Lists

- First item
- Second item with a nested list:
  1. one
  2. two
- [x] A finished task
- [ ] An open task

## Table

| Backend | Draws with | Notes |
|---------|-----------|-------|
| wgpu    | Direct3D 12 | eframe's default |
| glow    | OpenGL    | Often lighter |

## Code

```rust
fn main() {
    println!("Hello from a fenced code block");
}
```

## Quote and alert

> Markdown is meant to be readable as plain text, too.

> [!NOTE]
> GitHub-style alerts render as callouts.

## Image

A local SVG, loaded relative to this file:

![A small diagram](diagram.svg)

## Footnote

Footnotes work like this.[^1]

[^1]: This is the footnote text.

---

The end.
