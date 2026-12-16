# egui_commonmark, patched for RustMD

This is [egui_commonmark](https://github.com/lampsitter/egui_commonmark) 0.27.0 as published on
crates.io (MIT or Apache-2.0, see the licence files here), with one change: tables can wrap the
text in their cells to fit the window. Upstream keeps each cell on one line and scrolls a wide
table sideways.

RustMD's `Cargo.toml` uses this copy through `[patch.crates-io]`. Every changed place is marked
with a `RustMD:` comment:

- `src/lib.rs`: `CommonMarkViewer::wrap_tables(min_column_width)` turns wrapping on, and
  `fit_table_columns` is exported so RustMD's tests can check it.
- `src/parsers/pulldown.rs`: `fit_table_columns` and `cell_text_width` work out the column
  widths, and `table_cell` draws a cell at its column's width. When tables wrap, `table()` lays
  the rows out itself instead of with egui's `Grid`, which centres each cell in the row's height
  from the frame before and so misplaces cells whose height changes on resizing. Tables that
  don't wrap still use the `Grid`, as upstream does.

The manifest also leaves out the dev-dependencies, as the crate's tests aren't published.

To move to a newer egui_commonmark, copy the new release here and make the same changes again
(or drop this copy if upstream has gained wrapping tables).
