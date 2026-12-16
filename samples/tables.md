# Tables

Tables wrap their text to fit the window (Alt+Z keeps each cell on one line instead). Resize
the window to see the columns share the room: no column gets narrower than about four words,
and a table that can't fit even then scrolls sideways.

A small table that already fits keeps its widths:

| Key | Does |
|-----|------|
| Ctrl+F | Find in page |
| Alt+Z | Wrap tables, or not |

Long text, with short columns that keep their width and long ones that share the rest:

| # | Question | Answer | Where |
|---|---|---|---|
| 1 | Which file tells someone else how to understand and reuse a dataset without asking the person who made it? | A **README** that says what each file holds, how it was made and what the columns mean, kept next to the data | Chapter 5 |
| 2 | What is the difference between anonymised and pseudonymised data? | Anonymised data can't be traced back to a person, so data protection law *no longer applies* to it. Pseudonymised data swaps names for codes, but whoever holds the key can reverse it, so the law **still applies** | Chapter 6, sections 2 and 3 |
| 3 | Why plan for keeping data at the start of a project? | Consent forms have to cover keeping and sharing the data, file formats can go out of date, and notes are easier to write as you go than afterwards | Chapter 8 |

Cells with `inline code`, links and emphasis wrap like any other text:

| Setting | Default | What it does |
|---|---|---|
| `wrap_tables` | `true` | Wraps the text in table cells so the whole table fits the window; see [the README](README.md) for the other settings and *keyboard shortcuts* |
| `show_sidebar` | `false` | Shows the folder's other files on the left |

Too many columns to fit even when squeezed, so this one scrolls sideways:

| One | Two | Three | Four | Five | Six | Seven | Eight | Nine |
|---|---|---|---|---|---|---|---|---|
| A cell with quite a few words in it | Another cell with quite a few words | A third cell with some more words | A fourth cell | A fifth cell with a lot of words in it too | Six | A seventh cell, fairly long | Eight | The ninth and last cell |
