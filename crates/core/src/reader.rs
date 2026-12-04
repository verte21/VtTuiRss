use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use chrono::Utc;
use dom_smoothie::{Config as ReadabilityConfig, Readability};
use ego_tree::NodeRef;
use reqwest::Client;
use reqwest::header::{CONTENT_TYPE, USER_AGENT};
use scraper::{Html, Node};
use url::Url;

use crate::domain::{
    CoreError, CoreResult, InlineSpan, LinkRef, ReaderBlock, ReaderDocument, ReaderTheme,
};

const READER_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) VtTuiRss/0.1";

#[derive(Clone)]
pub struct ArticleReader {
    client: Client,
}

impl ArticleReader {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    pub async fn fetch_article(&self, target_url: &str) -> CoreResult<ReaderDocument> {
        if is_known_web_app_url(target_url) {
            return Ok(live_only_document(
                target_url,
                filename_from_url(target_url).unwrap_or_else(|| target_url.to_string()),
                "Interactive web app — opening live in browser.",
            ));
        }

        let response = self
            .client
            .get(target_url)
            .header(USER_AGENT, READER_USER_AGENT)
            .send()
            .await?;

        let status = response.status();
        let final_url = response.url().to_string();

        if matches!(status.as_u16(), 401 | 403 | 429 | 503) {
            return Err(CoreError::BlockedByRemote {
                url: final_url,
                status: status.as_u16(),
            });
        }

        let response = response.error_for_status()?;
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|val| val.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if is_non_html_media(&content_type, &final_url) {
            return Ok(live_only_document(
                &final_url,
                filename_from_url(&final_url).unwrap_or_else(|| final_url.clone()),
                &format!("Non-HTML media ({content_type}) — opening live in browser."),
            ));
        }

        let html = response.text().await?;
        extract_reader_document(&final_url, &html)
    }
}

fn live_only_document(url: &str, title: String, reason: &str) -> ReaderDocument {
    ReaderDocument {
        url: url.to_string(),
        title,
        byline: None,
        site_name: Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(ToString::to_string)),
        clean_html: None,
        requires_live_browser: true,
        blocks: vec![ReaderBlock::Paragraph(vec![InlineSpan::Plain(
            reason.to_string(),
        )])],
        links: Vec::new(),
        fetched_at: Utc::now(),
    }
}

pub fn is_known_web_app_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let host = parsed
        .host_str()
        .unwrap_or("")
        .to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let path = parsed.path().to_ascii_lowercase();

    match host {
        "x.com"
        | "twitter.com"
        | "youtube.com"
        | "youtu.be"
        | "vimeo.com"
        | "twitch.tv"
        | "figma.com"
        | "excalidraw.com"
        | "reddit.com"
        | "old.reddit.com"
        | "open.spotify.com"
        | "music.apple.com"
        | "news.ycombinator.com" => true,
        "github.com" | "gitlab.com" | "codeberg.org" => !path.starts_with("/blog"),
        _ => false,
    }
}

fn is_non_html_media(content_type: &str, url: &str) -> bool {
    if content_type.starts_with("application/pdf")
        || content_type.starts_with("image/")
        || content_type.starts_with("video/")
        || content_type.starts_with("audio/")
        || content_type.starts_with("application/octet-stream")
    {
        return true;
    }

    if content_type.is_empty() {
        let lower = url.to_ascii_lowercase();
        let path_only = lower.split('?').next().unwrap_or(&lower);
        return path_only.ends_with(".pdf")
            || path_only.ends_with(".png")
            || path_only.ends_with(".jpg")
            || path_only.ends_with(".jpeg")
            || path_only.ends_with(".webp")
            || path_only.ends_with(".gif");
    }

    false
}

fn filename_from_url(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    parsed
        .path_segments()?
        .next_back()
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

pub fn extract_reader_document(page_url: &str, html: &str) -> CoreResult<ReaderDocument> {
    if is_known_web_app_url(page_url) || is_bot_challenge_html(html) {
        let title = extract_html_title(html).unwrap_or_else(|| page_url.to_string());
        return Ok(live_only_document(
            page_url,
            title,
            "Interactive or protected page — opening live in browser.",
        ));
    }

    let prepared_html = promote_lazy_images(html);
    let config = ReadabilityConfig {
        keep_classes: true,
        ..Default::default()
    };
    let mut readability = Readability::new(prepared_html.as_str(), Some(page_url), Some(config))
        .map_err(|err| CoreError::ReaderExtraction(err.to_string()))?;

    let probably_readable = readability.is_probably_readable();
    let article = readability
        .parse()
        .map_err(|err| CoreError::ReaderExtraction(err.to_string()))?;

    let clean_html = article.content.to_string();
    let base_url = Url::parse(page_url).ok();
    let (blocks, links) = html_to_blocks(&clean_html, base_url.as_ref());

    let mut doc = ReaderDocument {
        url: page_url.to_string(),
        title: if article.title.trim().is_empty() {
            page_url.to_string()
        } else {
            article.title.trim().to_string()
        },
        byline: article.byline.filter(|b| !b.trim().is_empty()),
        site_name: article.site_name.filter(|s| !s.trim().is_empty()),
        clean_html: Some(clean_html),
        requires_live_browser: !probably_readable,
        blocks,
        links,
        fetched_at: Utc::now(),
    };

    if !doc.requires_live_browser {
        doc.requires_live_browser = detect_requires_live_browser(html, &doc);
    }
    Ok(doc)
}

fn extract_html_title(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let selector = scraper::Selector::parse("title").ok()?;
    let title = doc
        .select(&selector)
        .next()?
        .text()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = title.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn document_from_fallback_html(
    page_url: &str,
    title: &str,
    byline: Option<String>,
    site_name: Option<String>,
    html: &str,
) -> ReaderDocument {
    let base_url = Url::parse(page_url).ok();
    let (blocks, links) = html_to_blocks(html, base_url.as_ref());

    ReaderDocument {
        url: page_url.to_string(),
        title: title.to_string(),
        byline,
        site_name,
        clean_html: Some(html.to_string()),
        requires_live_browser: false,
        blocks,
        links,
        fetched_at: Utc::now(),
    }
}

pub fn looks_like_skeleton_reader_html(doc: &ReaderDocument) -> bool {
    if doc.requires_live_browser || is_known_web_app_url(&doc.url) {
        return true;
    }
    let Some(html) = doc.clean_html.as_deref() else {
        return true;
    };
    let lower = html.to_ascii_lowercase();
    let plain_len = doc.plain_text().trim().chars().count();
    let paragraph_count = doc
        .blocks
        .iter()
        .filter(|b| matches!(b, ReaderBlock::Paragraph(_) | ReaderBlock::ListItem { .. }))
        .count();

    if plain_len < 380 || paragraph_count < 2 {
        return true;
    }

    plain_len < 900
        && (lower.contains("loading data")
            || lower.contains("class=\"stat skeleton\"")
            || lower.contains("skeleton")
            || lower.contains("enable javascript")
            || lower.contains("javascript is not available")
            || lower.contains("just a moment")
            || lower.contains("verify you are human")
            || lower.contains("checking your browser")
            || lower.contains("please enable cookies"))
}

pub fn is_bot_challenge_html(raw_html: &str) -> bool {
    let lower = raw_html.to_ascii_lowercase();
    lower.contains("cf-browser-verification")
        || lower.contains("attention required! | cloudflare")
        || lower.contains("just a moment...")
        || lower.contains("verify you are human")
        || lower.contains("javascript is not available")
        || (lower.contains("enable javascript") && raw_html.len() < 15_000)
}

fn detect_requires_live_browser(raw_html: &str, doc: &ReaderDocument) -> bool {
    if is_bot_challenge_html(raw_html) {
        return true;
    }

    let raw_lower = raw_html.to_ascii_lowercase();
    let plain_len = doc.plain_text().trim().chars().count();
    let paragraph_count = doc
        .blocks
        .iter()
        .filter(|b| matches!(b, ReaderBlock::Paragraph(_)))
        .count();

    let has_interactive_graphics = raw_lower.contains("<canvas")
        || raw_lower.contains("#version 300 es")
        || raw_lower.contains("getcontext('webgl")
        || raw_lower.contains("getcontext(\"webgl")
        || raw_lower.contains("chart.js")
        || raw_lower.contains("plotly")
        || raw_lower.contains("echarts")
        || raw_lower.contains("vega-embed")
        || raw_lower.contains("three.min.js")
        || raw_lower.contains("d3.min.js");

    if has_interactive_graphics && plain_len < 1500 {
        return true;
    }

    if raw_html.len() > 40_000 && paragraph_count < 3 && plain_len < 800 {
        return true;
    }

    looks_like_skeleton_reader_html(doc)
}

fn promote_lazy_images(html: &str) -> String {
    if !html.contains("<img") && !html.contains("<IMG") {
        return html.to_string();
    }

    let mut result = String::with_capacity(html.len());
    let mut rest = html;

    while let Some(idx) = find_img_tag_start(rest) {
        result.push_str(&rest[..idx]);
        let after_start = &rest[idx..];
        let Some(end_rel) = after_start.find('>') else {
            result.push_str(after_start);
            return result;
        };
        let tag = &after_start[..=end_rel];
        result.push_str(&rewrite_single_img_tag(tag));
        rest = &after_start[end_rel + 1..];
    }
    result.push_str(rest);
    result
}

fn find_img_tag_start(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    for i in 0..bytes.len().saturating_sub(4) {
        if bytes[i] == b'<'
            && bytes[i + 1].eq_ignore_ascii_case(&b'i')
            && bytes[i + 2].eq_ignore_ascii_case(&b'm')
            && bytes[i + 3].eq_ignore_ascii_case(&b'g')
            && matches!(bytes.get(i + 4), Some(b' ' | b'\t' | b'\n' | b'\r' | b'/'))
        {
            return Some(i);
        }
    }
    None
}

fn rewrite_single_img_tag(tag: &str) -> String {
    let current_src = extract_attr_value(tag, "src");
    let has_real_src = current_src.as_deref().is_some_and(|s| {
        let trimmed = s.trim();
        let lower = trimmed.to_ascii_lowercase();
        !trimmed.is_empty()
            && !lower.starts_with("data:")
            && !lower.contains("placeholder")
            && !lower.contains("spacer")
            && !lower.contains("blank.gif")
            && !lower.contains("1x1")
    });

    if has_real_src {
        return tag.to_string();
    }

    let replacement_url = extract_attr_value(tag, "data-src")
        .or_else(|| extract_attr_value(tag, "data-lazy-src"))
        .or_else(|| extract_attr_value(tag, "data-original"))
        .or_else(|| extract_attr_value(tag, "data-actualsrc"))
        .or_else(|| {
            extract_attr_value(tag, "data-srcset")
                .or_else(|| extract_attr_value(tag, "srcset"))
                .and_then(|set| first_url_from_srcset(&set))
        });

    let Some(real_url) = replacement_url.filter(|u| !u.trim().is_empty()) else {
        return tag.to_string();
    };

    let cleaned = strip_attr(tag, "src");
    let escaped = escape_html(real_url.trim());
    if let Some(prefix) = cleaned.strip_suffix("/>") {
        format!("{prefix} src=\"{escaped}\" />")
    } else if let Some(prefix) = cleaned.strip_suffix('>') {
        format!("{prefix} src=\"{escaped}\">")
    } else {
        cleaned
    }
}

fn extract_attr_value(tag: &str, attr_name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let mut search_from = 0;

    while let Some(pos) = lower[search_from..].find(&needle) {
        let abs = search_from + pos;
        let prev_is_boundary = abs == 0
            || lower.as_bytes()[abs - 1].is_ascii_whitespace()
            || lower.as_bytes()[abs - 1] == b'<';
        if !prev_is_boundary {
            search_from = abs + needle.len();
            continue;
        }
        let val_start = abs + needle.len();
        let after = &tag[val_start..];
        let mut chars = after.chars();
        let quote = chars.next()?;
        if quote == '"' || quote == '\'' {
            let rest = &after[quote.len_utf8()..];
            let end = rest.find(quote)?;
            return Some(rest[..end].to_string());
        } else {
            let end = after
                .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
                .unwrap_or(after.len());
            return Some(after[..end].to_string());
        }
    }
    None
}

fn strip_attr(tag: &str, attr_name: &str) -> String {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let mut search_from = 0;

    while let Some(pos) = lower[search_from..].find(&needle) {
        let abs = search_from + pos;
        let prev_is_boundary = abs > 0 && lower.as_bytes()[abs - 1].is_ascii_whitespace();
        if !prev_is_boundary {
            search_from = abs + needle.len();
            continue;
        }
        let val_start = abs + needle.len();
        let after = &tag[val_start..];
        let end_rel = match after.chars().next() {
            Some(q @ ('"' | '\'')) => {
                let rest = &after[q.len_utf8()..];
                rest.find(q).map(|i| q.len_utf8() + i + q.len_utf8())
            }
            Some(_) => Some(
                after
                    .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
                    .unwrap_or(after.len()),
            ),
            None => None,
        };
        if let Some(rel) = end_rel {
            let remove_start = abs - 1;
            let remove_end = val_start + rel;
            let mut out = String::with_capacity(tag.len());
            out.push_str(&tag[..remove_start]);
            out.push_str(&tag[remove_end..]);
            return out;
        }
        break;
    }
    tag.to_string()
}

fn first_url_from_srcset(srcset: &str) -> Option<String> {
    srcset
        .split(',')
        .filter_map(|candidate| candidate.split_whitespace().next())
        .map(str::trim)
        .find(|u| !u.is_empty() && !u.starts_with("data:"))
        .map(ToString::to_string)
}

pub fn write_reader_html_file(
    cache_dir: &Path,
    doc: &ReaderDocument,
    theme: ReaderTheme,
) -> CoreResult<PathBuf> {
    std::fs::create_dir_all(cache_dir)?;
    let mut hasher = DefaultHasher::new();
    doc.url.hash(&mut hasher);
    let filename = format!("article-{:016x}.html", hasher.finish());
    let path = cache_dir.join(filename);
    std::fs::write(&path, render_reader_html(doc, theme))?;
    Ok(path)
}

struct ThemePalette {
    color_scheme: &'static str,
    bg: &'static str,
    fg: &'static str,
    heading: &'static str,
    muted: &'static str,
    accent: &'static str,
    accent_underline: &'static str,
    accent_bg: &'static str,
    accent_bg_hover: &'static str,
    accent_border: &'static str,
    surface: &'static str,
    border: &'static str,
    code_bg: &'static str,
    code_fg: &'static str,
    pre_fg: &'static str,
    font_body: &'static str,
}

fn palette_for(theme: ReaderTheme) -> ThemePalette {
    match theme {
        ReaderTheme::Midnight => ThemePalette {
            color_scheme: "dark",
            bg: "#111318",
            fg: "#e4e7ee",
            heading: "#f6f8fc",
            muted: "#8b95a7",
            accent: "#67e8f9",
            accent_underline: "#2c5b66",
            accent_bg: "#142229",
            accent_bg_hover: "#1a303a",
            accent_border: "#23424d",
            surface: "#171b22",
            border: "#262b36",
            code_bg: "#1b202a",
            code_fg: "#a7f3d0",
            pre_fg: "#d8dee9",
            font_body: r#"-apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif"#,
        },
        ReaderTheme::Catppuccin => ThemePalette {
            color_scheme: "dark",
            bg: "#1e1e2e",
            fg: "#cdd6f4",
            heading: "#f5e0dc",
            muted: "#a6adc8",
            accent: "#89b4fa",
            accent_underline: "#45475a",
            accent_bg: "#26263a",
            accent_bg_hover: "#313244",
            accent_border: "#45475a",
            surface: "#181825",
            border: "#313244",
            code_bg: "#313244",
            code_fg: "#a6e3a1",
            pre_fg: "#cdd6f4",
            font_body: r#"-apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif"#,
        },
        ReaderTheme::Gruvbox => ThemePalette {
            color_scheme: "dark",
            bg: "#1d2021",
            fg: "#ebdbb2",
            heading: "#fbf1c7",
            muted: "#a89984",
            accent: "#8ec07c",
            accent_underline: "#504945",
            accent_bg: "#282828",
            accent_bg_hover: "#3c3836",
            accent_border: "#504945",
            surface: "#282828",
            border: "#3c3836",
            code_bg: "#282828",
            code_fg: "#fabd2f",
            pre_fg: "#ebdbb2",
            font_body: r#"-apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif"#,
        },
        ReaderTheme::TokyoNight => ThemePalette {
            color_scheme: "dark",
            bg: "#1a1b26",
            fg: "#c0caf5",
            heading: "#e0e7ff",
            muted: "#787c99",
            accent: "#7aa2f7",
            accent_underline: "#3b4261",
            accent_bg: "#202336",
            accent_bg_hover: "#292e42",
            accent_border: "#3b4261",
            surface: "#16161e",
            border: "#292e42",
            code_bg: "#24283b",
            code_fg: "#9ece6a",
            pre_fg: "#c0caf5",
            font_body: r#"-apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif"#,
        },
        ReaderTheme::Sepia => ThemePalette {
            color_scheme: "light",
            bg: "#f4ecd8",
            fg: "#3b3026",
            heading: "#221a12",
            muted: "#786652",
            accent: "#9a441f",
            accent_underline: "#cfa88a",
            accent_bg: "#ebe0c7",
            accent_bg_hover: "#e2d3b2",
            accent_border: "#d4c2a1",
            surface: "#ece2cb",
            border: "#d8c9ac",
            code_bg: "#e7dbc0",
            code_fg: "#6b3a19",
            pre_fg: "#33281d",
            font_body: r#"Charter, "Iowan Old Style", Georgia, Cambria, serif"#,
        },
        ReaderTheme::Light => ThemePalette {
            color_scheme: "light",
            bg: "#ffffff",
            fg: "#1f2328",
            heading: "#0d1117",
            muted: "#59636e",
            accent: "#0969da",
            accent_underline: "#9ecbff",
            accent_bg: "#f0f6fc",
            accent_bg_hover: "#ddf4ff",
            accent_border: "#b6e3ff",
            surface: "#f6f8fa",
            border: "#d0d7de",
            code_bg: "#f3f4f6",
            code_fg: "#116329",
            pre_fg: "#1f2328",
            font_body: r#"-apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif"#,
        },
    }
}

pub fn render_reader_html(doc: &ReaderDocument, theme: ReaderTheme) -> String {
    render_reader_html_with_close(doc, theme, None)
}

pub fn render_reader_html_with_close(
    doc: &ReaderDocument,
    theme: ReaderTheme,
    close_endpoint: Option<&str>,
) -> String {
    let p = palette_for(theme);
    let escaped_title = escape_html(&doc.title);
    let escaped_url = escape_html(&doc.url);

    let mut meta_parts = Vec::new();
    if let Some(site) = &doc.site_name {
        meta_parts.push(escape_html(site));
    }
    if let Some(byline) = &doc.byline {
        meta_parts.push(escape_html(byline));
    }
    let meta_html = if meta_parts.is_empty() {
        String::new()
    } else {
        format!("<div class=\"meta\">{}</div>", meta_parts.join(" &middot; "))
    };

    let (close_button_html, actions_script_html) = match close_endpoint {
        Some(endpoint) => {
            let escaped_ep = escape_html(endpoint);
            let button = "<button id=\"vt-close-popup\" class=\"action-btn close-btn\" type=\"button\">&#10005; Close <kbd>Esc</kbd></button>".to_string();
            let script = format!(
                r#"<script>
(() => {{
  const closeBtn = document.getElementById('vt-close-popup');
  async function triggerClose() {{
    try {{ await fetch('{escaped_ep}', {{ method: 'POST' }}); }} catch (_) {{}}
  }}
  if (closeBtn) closeBtn.addEventListener('click', triggerClose);
  window.addEventListener('keydown', (e) => {{
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const tag = (e.target && e.target.tagName || '').toLowerCase();
    if (tag === 'input' || tag === 'textarea' || (e.target && e.target.isContentEditable)) return;
    if (e.key === 'Escape') {{
      e.preventDefault();
      triggerClose();
    }}
  }});
}})();
</script>"#
            );
            (button, script)
        }
        None => (String::new(), String::new()),
    };

    let body_html = doc
        .clean_html
        .as_deref()
        .filter(|h| !h.trim().is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("<p>{}</p>", escape_html(&doc.plain_text())));

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<meta name="referrer" content="no-referrer" />
<base href="{escaped_url}" />
<title>{escaped_title}</title>
<style>
  :root {{
    color-scheme: {scheme};
    --bg: {bg};
    --fg: {fg};
    --heading: {heading};
    --muted: {muted};
    --accent: {accent};
    --accent-underline: {accent_underline};
    --accent-bg: {accent_bg};
    --accent-bg-hover: {accent_bg_hover};
    --accent-border: {accent_border};
    --surface: {surface};
    --border: {border};
    --code-bg: {code_bg};
    --code-fg: {code_fg};
    --pre-fg: {pre_fg};
    --font-body: {font_body};
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    padding: 2.2rem 1.5rem 5rem;
    background: var(--bg);
    color: var(--fg);
    font-family: var(--font-body);
    font-size: 18px;
    line-height: 1.72;
    -webkit-font-smoothing: antialiased;
  }}
  main {{
    max-width: 72ch;
    margin: 0 auto;
  }}
  header.reader-header {{
    border-bottom: 1px solid var(--border);
    padding-bottom: 1.2rem;
    margin-bottom: 2rem;
  }}
  header.reader-header h1 {{
    margin: 0 0 0.6rem;
    font-size: 2rem;
    line-height: 1.25;
    color: var(--heading);
    letter-spacing: -0.02em;
  }}
  .meta {{
    color: var(--muted);
    font-size: 0.92rem;
    margin-bottom: 0.85rem;
  }}
  .header-actions {{
    display: flex;
    flex-wrap: wrap;
    gap: 0.6rem;
    align-items: center;
  }}
  .source-link, .action-btn {{
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    font-family: inherit;
    font-size: 0.85rem;
    color: var(--accent);
    text-decoration: none;
    border: 1px solid var(--accent-border);
    background: var(--accent-bg);
    padding: 0.28rem 0.72rem;
    border-radius: 6px;
    cursor: pointer;
  }}
  .source-link:hover, .action-btn:hover {{ background: var(--accent-bg-hover); }}
  .action-btn kbd {{
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
    font-size: 0.76rem;
    padding: 0.05rem 0.35rem;
    border-radius: 4px;
    border: 1px solid var(--accent-border);
    background: var(--surface);
    color: var(--fg);
  }}
  article h1, article h2, article h3, article h4 {{
    color: var(--heading);
    line-height: 1.3;
    margin-top: 2rem;
    margin-bottom: 0.7rem;
  }}
  article a {{ color: var(--accent); text-decoration-color: var(--accent-underline); text-underline-offset: 3px; }}
  article a:hover {{ text-decoration-color: var(--accent); }}
  article img, article video, article figure, article svg {{
    max-width: 100%;
    height: auto;
    border-radius: 8px;
  }}
  article figure {{ margin: 1.5rem 0; }}
  article figcaption {{ color: var(--muted); font-size: 0.88rem; margin-top: 0.4rem; }}
  article blockquote {{
    margin: 1.4rem 0;
    padding: 0.4rem 1.1rem;
    border-left: 3px solid var(--accent);
    color: var(--muted);
    background: var(--surface);
    border-radius: 0 6px 6px 0;
  }}
  article pre {{
    overflow-x: auto;
    padding: 1rem 1.2rem;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    font-size: 0.88rem;
    line-height: 1.55;
  }}
  article code {{
    font-family: ui-monospace, "SF Mono", "JetBrains Mono", Menlo, monospace;
    background: var(--code-bg);
    padding: 0.12rem 0.35rem;
    border-radius: 4px;
    font-size: 0.9em;
    color: var(--code-fg);
  }}
  article pre code {{
    background: transparent;
    padding: 0;
    color: var(--pre-fg);
  }}
  article table {{
    width: 100%;
    border-collapse: collapse;
    margin: 1.5rem 0;
    font-size: 0.92rem;
  }}
  article th, article td {{
    border: 1px solid var(--border);
    padding: 0.55rem 0.75rem;
    text-align: left;
  }}
  article th {{ background: var(--surface); }}
  article hr {{ border: 0; border-top: 1px solid var(--border); margin: 2rem 0; }}
</style>
</head>
<body>
  <main>
    <header class="reader-header">
      <h1>{escaped_title}</h1>
      {meta_html}
      <div class="header-actions">
        <a class="source-link" href="{escaped_url}">Open Original Page &nearr;</a>
        {close_button_html}
      </div>
    </header>
    <article>
      {body_html}
    </article>
  </main>
  {actions_script_html}
</body>
</html>
"#,
        scheme = p.color_scheme,
        bg = p.bg,
        fg = p.fg,
        heading = p.heading,
        muted = p.muted,
        accent = p.accent,
        accent_underline = p.accent_underline,
        accent_bg = p.accent_bg,
        accent_bg_hover = p.accent_bg_hover,
        accent_border = p.accent_border,
        surface = p.surface,
        border = p.border,
        code_bg = p.code_bg,
        code_fg = p.code_fg,
        pre_fg = p.pre_fg,
        font_body = p.font_body,
    )
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

struct DomWalker<'a> {
    base_url: Option<&'a Url>,
    blocks: Vec<ReaderBlock>,
    links: Vec<LinkRef>,
}

impl<'a> DomWalker<'a> {
    fn new(base_url: Option<&'a Url>) -> Self {
        Self {
            base_url,
            blocks: Vec::new(),
            links: Vec::new(),
        }
    }

    fn register_link(&mut self, raw_href: &str, label: &str) -> Option<usize> {
        let resolved = resolve_url(self.base_url, raw_href)?;
        if !resolved.starts_with("http://") && !resolved.starts_with("https://") {
            return None;
        }
        if let Some(existing) = self.links.iter().find(|link| link.url == resolved) {
            return Some(existing.index);
        }
        let index = self.links.len() + 1;
        let clean_label = if label.trim().is_empty() {
            resolved.clone()
        } else {
            label.trim().to_string()
        };
        self.links.push(LinkRef {
            index,
            label: clean_label,
            url: resolved,
        });
        Some(index)
    }

    fn walk_children(&mut self, node: NodeRef<'_, Node>) {
        for child in node.children() {
            self.walk_block(child);
        }
    }

    fn walk_block(&mut self, node: NodeRef<'_, Node>) {
        let Some(element) = node.value().as_element() else {
            return;
        };

        let tag = element.name().to_ascii_lowercase();
        match tag.as_str() {
            "script" | "style" | "noscript" | "svg" | "nav" => {}
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = tag.as_bytes()[1].saturating_sub(b'0').clamp(1, 6);
                let text = normalize_whitespace(&collect_plain_text(node));
                if !text.is_empty() {
                    self.blocks.push(ReaderBlock::Heading { level, text });
                }
            }
            "p" => {
                self.emit_images_inside(node);
                let spans = self.collect_inline_spans(node);
                if !spans.is_empty() {
                    self.blocks.push(ReaderBlock::Paragraph(spans));
                }
            }
            "blockquote" => {
                let text = normalize_whitespace(&collect_plain_text(node));
                if !text.is_empty() {
                    self.blocks.push(ReaderBlock::Blockquote(text));
                }
            }
            "pre" => {
                let (language, code) = extract_code_block(node);
                if !code.trim().is_empty() {
                    self.blocks.push(ReaderBlock::CodeBlock { language, code });
                }
            }
            "ul" => {
                for item in node.children() {
                    if item
                        .value()
                        .as_element()
                        .is_some_and(|el| el.name().eq_ignore_ascii_case("li"))
                    {
                        let spans = self.collect_inline_spans(item);
                        if !spans.is_empty() {
                            self.blocks.push(ReaderBlock::ListItem {
                                ordered: None,
                                spans,
                            });
                        }
                    }
                }
            }
            "ol" => {
                let mut counter = 1usize;
                for item in node.children() {
                    if item
                        .value()
                        .as_element()
                        .is_some_and(|el| el.name().eq_ignore_ascii_case("li"))
                    {
                        let spans = self.collect_inline_spans(item);
                        if !spans.is_empty() {
                            self.blocks.push(ReaderBlock::ListItem {
                                ordered: Some(counter),
                                spans,
                            });
                            counter += 1;
                        }
                    }
                }
            }
            "img" => {
                self.push_image_element(element);
            }
            "hr" => {
                self.blocks.push(ReaderBlock::HorizontalRule);
            }
            _ => {
                self.walk_children(node);
            }
        }
    }

    fn emit_images_inside(&mut self, node: NodeRef<'_, Node>) {
        for child in node.children() {
            if let Some(el) = child.value().as_element() {
                if el.name().eq_ignore_ascii_case("img") {
                    self.push_image_element(el);
                } else {
                    self.emit_images_inside(child);
                }
            }
        }
    }

    fn push_image_element(&mut self, element: &scraper::node::Element) {
        let raw_src = element
            .attr("src")
            .or_else(|| element.attr("data-src"))
            .unwrap_or_default();
        if let Some(url) = resolve_url(self.base_url, raw_src)
            && (url.starts_with("http://") || url.starts_with("https://"))
        {
            let alt = element.attr("alt").unwrap_or("").trim().to_string();
            self.blocks.push(ReaderBlock::Image { url, alt });
        }
    }

    fn collect_inline_spans(&mut self, node: NodeRef<'_, Node>) -> Vec<InlineSpan> {
        let mut spans = Vec::new();
        self.collect_inline_into(node, &mut spans);
        trim_spans(spans)
    }

    fn collect_inline_into(&mut self, node: NodeRef<'_, Node>, out: &mut Vec<InlineSpan>) {
        for child in node.children() {
            match child.value() {
                Node::Text(text) => {
                    let collapsed = collapse_inline_whitespace(text);
                    if !collapsed.is_empty() {
                        push_plain_span(out, collapsed);
                    }
                }
                Node::Element(el) => {
                    let tag = el.name().to_ascii_lowercase();
                    match tag.as_str() {
                        "strong" | "b" => {
                            let text = normalize_whitespace(&collect_plain_text(child));
                            if !text.is_empty() {
                                out.push(InlineSpan::Strong(text));
                            }
                        }
                        "em" | "i" => {
                            let text = normalize_whitespace(&collect_plain_text(child));
                            if !text.is_empty() {
                                out.push(InlineSpan::Emphasis(text));
                            }
                        }
                        "code" => {
                            let text = collect_plain_text(child).trim().to_string();
                            if !text.is_empty() {
                                out.push(InlineSpan::InlineCode(text));
                            }
                        }
                        "a" => {
                            let label = normalize_whitespace(&collect_plain_text(child));
                            if let Some(href) = el.attr("href")
                                && let Some(index) = self.register_link(href, &label)
                            {
                                let display = if label.is_empty() {
                                    href.to_string()
                                } else {
                                    label
                                };
                                out.push(InlineSpan::Link {
                                    text: display,
                                    index,
                                });
                            } else if !label.is_empty() {
                                push_plain_span(out, label);
                            }
                        }
                        "br" => push_plain_span(out, " ".to_string()),
                        "img" | "script" | "style" | "svg" => {}
                        _ => self.collect_inline_into(child, out),
                    }
                }
                _ => {}
            }
        }
    }
}

fn html_to_blocks(html: &str, base_url: Option<&Url>) -> (Vec<ReaderBlock>, Vec<LinkRef>) {
    let fragment = Html::parse_fragment(html);
    let mut walker = DomWalker::new(base_url);
    walker.walk_children(*fragment.root_element());

    if walker.blocks.is_empty() {
        let fallback_text = normalize_whitespace(&collect_plain_text(*fragment.root_element()));
        if !fallback_text.is_empty() {
            walker
                .blocks
                .push(ReaderBlock::Paragraph(vec![InlineSpan::Plain(fallback_text)]));
        }
    }

    (walker.blocks, walker.links)
}

fn extract_code_block(pre_node: NodeRef<'_, Node>) -> (Option<String>, String) {
    let pre_lang = pre_node
        .value()
        .as_element()
        .and_then(|el| el.attr("class"))
        .and_then(extract_language_from_class);

    for child in pre_node.children() {
        if let Some(el) = child.value().as_element()
            && el.name().eq_ignore_ascii_case("code")
        {
            let code_lang = el.attr("class").and_then(extract_language_from_class);
            return (code_lang.or(pre_lang), collect_plain_text(child));
        }
    }
    (pre_lang, collect_plain_text(pre_node))
}

fn extract_language_from_class(class: &str) -> Option<String> {
    class.split_whitespace().find_map(|token| {
        token
            .strip_prefix("language-")
            .or_else(|| token.strip_prefix("lang-"))
            .map(ToString::to_string)
    })
}

fn collect_plain_text(node: NodeRef<'_, Node>) -> String {
    let mut out = String::new();
    for descendant in node.descendants() {
        if let Node::Text(text) = descendant.value() {
            out.push_str(text);
        }
    }
    out
}

fn resolve_url(base: Option<&Url>, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("javascript:") {
        return None;
    }
    if let Ok(abs) = Url::parse(trimmed) {
        return Some(abs.to_string());
    }
    base.and_then(|b| b.join(trimmed).ok())
        .map(|u| u.to_string())
}

fn normalize_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collapse_inline_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_was_space = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    out
}

fn push_plain_span(out: &mut Vec<InlineSpan>, text: String) {
    if let Some(InlineSpan::Plain(prev)) = out.last_mut() {
        prev.push_str(&text);
    } else {
        out.push(InlineSpan::Plain(text));
    }
}

fn trim_spans(mut spans: Vec<InlineSpan>) -> Vec<InlineSpan> {
    if let Some(InlineSpan::Plain(first)) = spans.first_mut() {
        let trimmed = first.trim_start().to_string();
        if trimmed.is_empty() {
            spans.remove(0);
        } else {
            *first = trimmed;
        }
    }
    if let Some(InlineSpan::Plain(last)) = spans.last_mut() {
        let trimmed = last.trim_end().to_string();
        if trimmed.is_empty() {
            spans.pop();
        } else {
            *last = trimmed;
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::extract_reader_document;
    use crate::domain::ReaderBlock;

    #[test]
    fn extracts_headings_links_code_and_images_in_reader_mode() {
        let html = r#"
            <html>
              <head><title>Fast Terminal Reading</title></head>
              <body>
                <nav>Skip me</nav>
                <article>
                  <h1>Fast Terminal Reading</h1>
                  <p>Read the <a href="/docs">documentation</a> and explore <a href="https://rust-lang.org">Rust</a> for building high-speed terminal interfaces without web browser bloat or heavy electron runtimes.</p>
                  <p>Second paragraph with enough meaningful content so Mozilla Readability clearly recognizes this article body as the primary readable document on the page.</p>
                  <pre><code class="language-rust">fn main() { println!("hello"); }</code></pre>
                  <p><img src="/hero.png" alt="Architecture diagram" /></p>
                </article>
              </body>
            </html>
        "#;

        let doc = extract_reader_document("https://example.org/post", html).unwrap();
        assert_eq!(doc.title, "Fast Terminal Reading");
        assert!(doc.links.iter().any(|l| l.url == "https://example.org/docs"));
        assert!(doc.links.iter().any(|l| l.url == "https://rust-lang.org/"));
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            ReaderBlock::CodeBlock { language: Some(lang), .. } if lang == "rust"
        )));
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            ReaderBlock::Image { url, alt } if url == "https://example.org/hero.png" && alt == "Architecture diagram"
        )));

        let rendered = super::render_reader_html(&doc, crate::domain::ReaderTheme::Sepia);
        assert!(rendered.contains("<base href=\"https://example.org/post\" />"));
        assert!(rendered.contains("Fast Terminal Reading"));
        assert!(rendered.contains("#f4ecd8"));
    }

    #[test]
    fn flags_interactive_chart_pages_for_live_browser() {
        let html = r#"
            <html>
              <head>
                <title>npm Registry Download Trend</title>
                <script src="https://cdn.jsdelivr.net/npm/chart.js@4"></script>
              </head>
              <body>
                <main>
                  <p>Total downloads across all packages on the npm registry</p>
                  <div class="chart-container"><p>Loading data...</p><canvas id="chart"></canvas></div>
                </main>
              </body>
            </html>
        "#;
        let doc = extract_reader_document("https://jonchurch.com/npm-global-trend/", html).unwrap();
        assert!(doc.requires_live_browser);
    }

    #[test]
    fn promotes_relative_lazy_images_and_replaces_data_uri_placeholder() {
        let html = r#"
            <html>
              <head><title>Lazy Image Article</title></head>
              <body>
                <article>
                  <h1>Lazy Image Article</h1>
                  <p>First long paragraph describing modern lazy-loading image patterns across Next.js, Astro, and Substack blogs so Readability scores this article clearly.</p>
                  <p>Second paragraph with enough prose to pass Readability content scoring thresholds reliably during extraction.</p>
                  <p><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7" data-src="/assets/diagram.png" alt="Diagram" /></p>
                </article>
              </body>
            </html>
        "#;
        let doc = extract_reader_document("https://example.org/posts/lazy", html).unwrap();
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            ReaderBlock::Image { url, alt } if url == "https://example.org/assets/diagram.png" && alt == "Diagram"
        )));

        let rendered = super::render_reader_html(&doc, crate::domain::ReaderTheme::Midnight);
        assert!(rendered.contains("content=\"no-referrer\""));
    }

    #[test]
    fn routes_webgl_interactive_apps_and_web_app_urls_to_live_browser() {
        let webgl_quiz = r#"
            <!doctype html>
            <html>
              <head><title>Illuminated Quiz</title></head>
              <body>
                <p>Enable JavaScript to play.</p>
                <canvas id="manuscript"></canvas>
                <script>const fs = `#version 300 es\nvoid main(){}`;</script>
              </body>
            </html>
        "#;
        let doc = extract_reader_document("https://blesswrong.com/#creed", webgl_quiz).unwrap();
        assert!(doc.requires_live_browser);

        assert!(super::is_known_web_app_url("https://github.com/laravel/go"));
        assert!(super::is_known_web_app_url("https://x.com/user/status/123"));
        assert!(super::is_known_web_app_url("https://news.ycombinator.com/item?id=1"));
        assert!(!super::is_known_web_app_url("https://blog.rust-lang.org/post"));
    }

    #[test]
    fn keeps_long_form_articles_in_smart_reader_mode() {
        let html = r#"
            <!doctype html>
            <html>
              <head><title>Why Small Systems Last</title></head>
              <body>
                <article>
                  <h1>Why Small Systems Last</h1>
                  <p>Software that stays focused on a single clear purpose tends to outlive sprawling platforms by decades. Every unnecessary abstraction layer adds cognitive drag, fragile upgrade paths, and subtle edge cases that only surface under production load.</p>
                  <p>When we design tools around simple data models and explicit state transitions, debugging remains straightforward even years later. Reading the source code from top to bottom takes minutes instead of weeks of archeology across microservices.</p>
                  <p>The hardest part of engineering discipline is deciding what to leave out. Dropping half-working features keeps the core workflow crisp, fast, and reliable for the people who depend on it every single day.</p>
                </article>
              </body>
            </html>
        "#;
        let doc = extract_reader_document("https://example.org/essays/small-systems", html).unwrap();
        assert!(!doc.requires_live_browser);
        assert!(!super::looks_like_skeleton_reader_html(&doc));
    }
}
