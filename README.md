# VtTuiRss

Fast, keyboard-first terminal RSS reader in Rust with **Smart Reader Mode** rendered directly inside `terminal-browser` — automatically detecting whether a page is a readable article (clean themed Reader Mode) or an interactive app, WebGL canvas, chart, PDF, or bot-protected site (opens live automatically).

Structured as a clean Cargo workspace (`vt-rss-core` + `vt-rss-tui`) so a native **GPUI** desktop frontend can be added later reusing the entire core engine.

## Quick Start

```bash
cargo run --release -p vt-rss-tui
```

### CLI Import / Export

```bash
cargo run --release -p vt-rss-tui -- import feeds.toml
cargo run --release -p vt-rss-tui -- import subscriptions.opml
cargo run --release -p vt-rss-tui -- export feeds.toml --format toml
cargo run --release -p vt-rss-tui -- export subscriptions.opml --format opml
```

## Keybindings

| Key | Action |
| :--- | :--- |
| `h` / `l` / `Tab` | Switch pane (`Feeds` \| `Articles`) |
| `j` / `k` / `Ctrl+d` / `Ctrl+u` | Move selection (or clear text inside modals) |
| `g` / `G` | Jump to top / bottom |
| `Enter` / `t` / `p` / `w` | Open article (default mode) in split / new browser tab / floating Rex popup / new Rex window |
| `M` | **Default Open Mode** (`Smart Reader` / `Always Live` — persisted to SQLite) |
| `b` / `B` / `P` | Force live webpage in split / new browser tab / floating Rex popup |
| `T` | **Theme Picker** (`Midnight`, `Catppuccin Mocha`, `Gruvbox Dark`, `Tokyo Night`, `Sepia Paper`, `Clean Light` — syncs TUI + Reader Mode) |
| `o` | Open current URL in default OS browser |
| `a` / `d` | Add feed modal (supports homepage auto-discovery) / delete selected feed |
| `r` / `R` / `Ctrl+r` | Refresh selected feed / refresh all feeds / force-reload article bypassing cache |
| `m` / `A` / `s` | Toggle read / mark feed read / star article |
| `/` / `e` | Full-text search (SQLite FTS5) / export `feeds.toml` |
| `?` / `q` / `Esc` | Help / Quit / Dismiss modal or floating popup |

## Verification

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```
