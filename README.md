# VtTuiRss

Fast, keyboard-first terminal RSS reader in Rust with a built-in **browser-like Reader Mode** (full-page Mozilla Readability extraction, numbered link following with Back/Forward history, syntax-highlighted code blocks, and inline Kitty/Sixel/iTerm2 images).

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
| `h` / `l` / `Tab` | Switch pane (`Feeds` \| `Articles` \| `Reader`) |
| `j` / `k` / `Ctrl+d` / `Ctrl+u` | Move selection / scroll Reader Mode |
| `Enter` / `t` / `p` / `w` | Open article (using your **Default Open Mode**) in split / new browser tab / floating Rex popup / new Rex window |
| `M` | **Default Open Mode Picker** (`Reader Mode`, `Full Page`, `Text Only` — persisted to SQLite) |
| `b` / `B` / `P` | Override: live webpage in split / new browser tab / floating Rex popup |
| `c` / `C` | **Ask AI Agent** — docks a slim right-side pane beside the article with the URL pre-filled in the prompt / pick default agent |
| `T` | **Theme Picker** (`Midnight`, `Catppuccin Mocha`, `Gruvbox Dark`, `Tokyo Night`, `Sepia Paper`, `Clean Light` — syncs TUI + Reader Mode) |
| `z` | Override: built-in Full-Screen TUI text reader (~88-col centered) |
| `f` | Follow numbered link `[1]`, `[2]` inside Reader Mode |
| `H` / `L` / `Backspace` | Browser Back / Forward across followed links |
| `o` | Open current URL in default OS browser |
| `a` | Add feed modal (supports direct feed URLs and homepage auto-discovery) |
| `d` | Delete selected feed |
| `r` / `R` / `Ctrl+r` | Refresh selected feed / refresh all feeds / force-reload article bypassing cache |
| `m` / `A` | Toggle read / mark feed as read |
| `s` | Star / bookmark article |
| `/` | Full-text search (SQLite FTS5) |
| `e` | Export feeds to `feeds.toml` |
| `?` / `q` | Help / Quit |

## Verification

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```
