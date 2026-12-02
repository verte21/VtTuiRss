use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("invalid URL: {0}")]
    InvalidUrl(#[from] url::ParseError),
    #[error("feed parse error: {0}")]
    FeedParse(String),
    #[error("no RSS or Atom feed found at {0}")]
    FeedNotFound(String),
    #[error("reader extraction error: {0}")]
    ReaderExtraction(String),
    #[error("remote blocked automated fetch (HTTP {status}): {url}")]
    BlockedByRemote { url: String, status: u16 },
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type CoreResult<T> = Result<T, CoreError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feed {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub site_url: Option<String>,
    pub folder: String,
    pub unread_count: usize,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_fetched_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewFeed {
    pub title: String,
    pub url: String,
    pub site_url: Option<String>,
    pub folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Article {
    pub id: i64,
    pub feed_id: i64,
    pub feed_title: String,
    pub guid: String,
    pub title: String,
    pub url: String,
    pub author: Option<String>,
    pub summary: Option<String>,
    pub content_html: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub is_read: bool,
    pub is_starred: bool,
}

#[derive(Debug, Clone)]
pub struct IncomingArticle {
    pub guid: String,
    pub title: String,
    pub url: String,
    pub author: Option<String>,
    pub summary: Option<String>,
    pub content_html: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArticleFilter {
    All,
    Unread,
    Starred,
    Feed(i64),
    Folder(String),
    Search(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinkRef {
    pub index: usize,
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum InlineSpan {
    Plain(String),
    Strong(String),
    Emphasis(String),
    InlineCode(String),
    Link { text: String, index: usize },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ReaderBlock {
    Heading { level: u8, text: String },
    Paragraph(Vec<InlineSpan>),
    Blockquote(String),
    CodeBlock { language: Option<String>, code: String },
    ListItem { ordered: Option<usize>, spans: Vec<InlineSpan> },
    Image { url: String, alt: String },
    HorizontalRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DefaultOpenMode {
    #[default]
    ReaderMode,
    FullPage,
    TextOnly,
}

impl DefaultOpenMode {
    pub const ALL: [DefaultOpenMode; 3] = [
        DefaultOpenMode::ReaderMode,
        DefaultOpenMode::FullPage,
        DefaultOpenMode::TextOnly,
    ];

    pub fn id(self) -> &'static str {
        match self {
            DefaultOpenMode::ReaderMode => "reader",
            DefaultOpenMode::FullPage => "full-page",
            DefaultOpenMode::TextOnly => "text",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DefaultOpenMode::ReaderMode => "Reader Mode",
            DefaultOpenMode::FullPage => "Full Page",
            DefaultOpenMode::TextOnly => "Text Only",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            DefaultOpenMode::ReaderMode => {
                "Themed Reader HTML in terminal-browser (auto-live for charts/PDFs)"
            }
            DefaultOpenMode::FullPage => "Live interactive webpage directly in terminal-browser",
            DefaultOpenMode::TextOnly => "Built-in Full-Screen TUI text reader (no browser)",
        }
    }

    pub fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "full-page" | "full" | "live" => DefaultOpenMode::FullPage,
            "text" | "tui" => DefaultOpenMode::TextOnly,
            _ => DefaultOpenMode::ReaderMode,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ReaderTheme {
    #[default]
    Midnight,
    Catppuccin,
    Gruvbox,
    TokyoNight,
    Sepia,
    Light,
}

impl ReaderTheme {
    pub const ALL: [ReaderTheme; 6] = [
        ReaderTheme::Midnight,
        ReaderTheme::Catppuccin,
        ReaderTheme::Gruvbox,
        ReaderTheme::TokyoNight,
        ReaderTheme::Sepia,
        ReaderTheme::Light,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ReaderTheme::Midnight => "midnight",
            ReaderTheme::Catppuccin => "catppuccin",
            ReaderTheme::Gruvbox => "gruvbox",
            ReaderTheme::TokyoNight => "tokyo-night",
            ReaderTheme::Sepia => "sepia",
            ReaderTheme::Light => "light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReaderTheme::Midnight => "Midnight",
            ReaderTheme::Catppuccin => "Catppuccin Mocha",
            ReaderTheme::Gruvbox => "Gruvbox Dark",
            ReaderTheme::TokyoNight => "Tokyo Night",
            ReaderTheme::Sepia => "Sepia Paper",
            ReaderTheme::Light => "Clean Light",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ReaderTheme::Midnight => "Deep slate dark, cyan links, clean sans-serif",
            ReaderTheme::Catppuccin => "Warm pastel dark, soft lavender & sky accents",
            ReaderTheme::Gruvbox => "Retro warm charcoal, amber & aqua accents",
            ReaderTheme::TokyoNight => "Cool indigo night, crisp blue & cyan accents",
            ReaderTheme::Sepia => "Warm book paper with editorial serif typography",
            ReaderTheme::Light => "High-contrast daylight white with deep blue links",
        }
    }

    pub fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "catppuccin" => ReaderTheme::Catppuccin,
            "gruvbox" => ReaderTheme::Gruvbox,
            "tokyo-night" => ReaderTheme::TokyoNight,
            "sepia" => ReaderTheme::Sepia,
            "light" => ReaderTheme::Light,
            _ => ReaderTheme::Midnight,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReaderDocument {
    pub url: String,
    pub title: String,
    pub byline: Option<String>,
    pub site_name: Option<String>,
    #[serde(default)]
    pub clean_html: Option<String>,
    #[serde(default)]
    pub requires_live_browser: bool,
    pub blocks: Vec<ReaderBlock>,
    pub links: Vec<LinkRef>,
    pub fetched_at: DateTime<Utc>,
}

impl ReaderDocument {
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&self.title);
        out.push('\n');
        for block in &self.blocks {
            match block {
                ReaderBlock::Heading { text, .. } | ReaderBlock::Blockquote(text) => {
                    out.push_str(text);
                    out.push('\n');
                }
                ReaderBlock::Paragraph(spans) | ReaderBlock::ListItem { spans, .. } => {
                    for span in spans {
                        match span {
                            InlineSpan::Plain(t)
                            | InlineSpan::Strong(t)
                            | InlineSpan::Emphasis(t)
                            | InlineSpan::InlineCode(t)
                            | InlineSpan::Link { text: t, .. } => out.push_str(t),
                        }
                    }
                    out.push('\n');
                }
                ReaderBlock::CodeBlock { code, .. } => {
                    out.push_str(code);
                    out.push('\n');
                }
                ReaderBlock::Image { alt, .. } => {
                    if !alt.is_empty() {
                        out.push_str(alt);
                        out.push('\n');
                    }
                }
                ReaderBlock::HorizontalRule => {}
            }
        }
        out
    }

    pub fn image_urls(&self) -> Vec<String> {
        self.blocks
            .iter()
            .filter_map(|block| match block {
                ReaderBlock::Image { url, .. } => Some(url.clone()),
                _ => None,
            })
            .collect()
    }
}
