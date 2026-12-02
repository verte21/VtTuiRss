use chrono::Utc;
use dom_smoothie::Readability;
use ego_tree::NodeRef;
use reqwest::Client;
use reqwest::header::USER_AGENT;
use scraper::{Html, Node};
use url::Url;

use crate::domain::{CoreError, CoreResult, InlineSpan, LinkRef, ReaderBlock, ReaderDocument};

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
        let response = self
            .client
            .get(target_url)
            .header(USER_AGENT, READER_USER_AGENT)
            .send()
            .await?
            .error_for_status()?;

        let final_url = response.url().to_string();
        let html = response.text().await?;
        extract_reader_document(&final_url, &html)
    }
}

pub fn extract_reader_document(page_url: &str, html: &str) -> CoreResult<ReaderDocument> {
    let mut readability = Readability::new(html, Some(page_url), None)
        .map_err(|err| CoreError::ReaderExtraction(err.to_string()))?;

    let article = readability
        .parse()
        .map_err(|err| CoreError::ReaderExtraction(err.to_string()))?;

    let base_url = Url::parse(page_url).ok();
    let (blocks, links) = html_to_blocks(&article.content, base_url.as_ref());

    Ok(ReaderDocument {
        url: page_url.to_string(),
        title: if article.title.trim().is_empty() {
            page_url.to_string()
        } else {
            article.title.trim().to_string()
        },
        byline: article.byline.filter(|b| !b.trim().is_empty()),
        site_name: article.site_name.filter(|s| !s.trim().is_empty()),
        blocks,
        links,
        fetched_at: Utc::now(),
    })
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
        blocks,
        links,
        fetched_at: Utc::now(),
    }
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
    let mut language = None;
    for child in pre_node.children() {
        if let Some(el) = child.value().as_element()
            && el.name().eq_ignore_ascii_case("code")
        {
            if let Some(class) = el.attr("class") {
                language = class.split_whitespace().find_map(|token| {
                    token
                        .strip_prefix("language-")
                        .or_else(|| token.strip_prefix("lang-"))
                        .map(ToString::to_string)
                });
            }
            return (language, collect_plain_text(child));
        }
    }
    (language, collect_plain_text(pre_node))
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
    }
}
