# Code samples

Code blocks in a few common languages, for checking the colours in light and dark mode.

## Rust

```rust
use std::collections::HashMap;

/// Counts how often each word appears.
fn word_counts(text: &str) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for word in text.split_whitespace() {
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}
```

## TypeScript

```ts
interface User {
  id: number;
  name: string;
}

export async function loadUser(id: number): Promise<User> {
  const response = await fetch(`/api/users/${id}`);
  if (!response.ok) throw new Error("Not found");
  return response.json();
}
```

## Python

```python
from pathlib import Path

def largest_files(folder: str, count: int = 5) -> list[Path]:
    """Returns the biggest files under a folder."""
    files = (p for p in Path(folder).rglob("*") if p.is_file())
    return sorted(files, key=lambda p: p.stat().st_size, reverse=True)[:count]
```

## PowerShell

```powershell
# Find Markdown files changed in the last week
$since = (Get-Date).AddDays(-7)
Get-ChildItem -Path . -Filter *.md -Recurse |
    Where-Object { $_.LastWriteTime -gt $since } |
    ForEach-Object { Write-Host "Changed: $($_.Name)" }
```

## Shell

```bash
#!/usr/bin/env bash
set -euo pipefail
for f in docs/*.md; do
  echo "Checking $f"
  grep -q "TODO" "$f" && echo "  has TODOs"
done
```

## TOML and JSON

```toml
[package]
name = "rustmd"
version = "0.1.0"

[dependencies]
eframe = { version = "0.38", default-features = false }
```

```json
{
  "name": "example",
  "private": true,
  "scripts": { "build": "tsc", "test": "vitest" }
}
```

## No language

```
Plain text stays plain.
```
