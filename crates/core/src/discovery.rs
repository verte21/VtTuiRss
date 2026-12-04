use std::time::Duration;

use chrono::Utc;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, USER_AGENT};
use reqwest::{Client, StatusCode};
use scraper::{Html, Selector};
use url::Url;

use crate::domain::{CoreError, CoreResult, IncomingArticle, NewFeed};

const CLIENT_USER_AGENT: &str = "VtTuiRss/0.1 (+https://github.com/vt-tui-rss)";

#[derive(Debug, Clone)]
pub struct DiscoveredFeed {
    pub feed: NewFeed,
    pub articles: Vec<IncomingArticle>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FetchedFeed {
    pub not_modified: bool,
    pub title: String,
    pub site_url: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub articles: Vec<IncomingArticle>,
}

#[derive(Clone)]
pub struct FeedFetcher {
    client: Client,
}

impl FeedFetcher {
    pub fn new() -> CoreResult<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::limited(6))
            .build()?;
        Ok(Self { client })
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    pub async fn discover_and_fetch(
        &self,
        raw_input: &str,
        folder: &str,
    ) -> CoreResult<DiscoveredFeed> {
        let normalized = normalize_url(raw_input)?;
        let response = self
            .client
            .get(normalized.as_str())
            .header(USER_AGENT, CLIENT_USER_AGENT)
            .send()
            .await?
            .error_for_status()?;

        let final_url = response.url().clone();
        let etag = header_value(&response, ETAG);
        let last_modified = header_value(&response, LAST_MODIFIED);
        let bytes = response.bytes().await?;

        if let Ok(parsed) = feed_rs::parser::parse(bytes.as_ref()) {
            let (title, site_url, articles) = convert_parsed_feed(parsed, &final_url);
            return Ok(DiscoveredFeed {
                feed: NewFeed {
                    title,
                    url: final_url.to_string(),
                    site_url,
                    folder: normalize_folder(folder),
                },
                articles,
                etag,
                last_modified,
            });
        }

        let html = String::from_utf8_lossy(&bytes);
        let candidates = extract_feed_links_from_html(&html, &final_url);
        for candidate in candidates {
            if let Ok(fetched) = self.fetch_feed(&candidate, None, None).await {
                return Ok(DiscoveredFeed {
                    feed: NewFeed {
                        title: fetched.title,
                        url: candidate,
                        site_url: fetched.site_url.or_else(|| Some(final_url.to_string())),
                        folder: normalize_folder(folder),
                    },
                    articles: fetched.articles,
                    etag: fetched.etag,
                    last_modified: fetched.last_modified,
                });
            }
        }

        Err(CoreError::FeedNotFound(final_url.to_string()))
    }

    pub async fn fetch_feed(
        &self,
        feed_url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> CoreResult<FetchedFeed> {
        let mut request = self
            .client
            .get(feed_url)
            .header(USER_AGENT, CLIENT_USER_AGENT);

        if let Some(etag_val) = etag {
            request = request.header(IF_NONE_MATCH, etag_val);
        }
        if let Some(lm_val) = last_modified {
            request = request.header(IF_MODIFIED_SINCE, lm_val);
        }

        let response = request.send().await?;
        if response.status() == StatusCode::NOT_MODIFIED {
            return Ok(FetchedFeed {
                not_modified: true,
                title: String::new(),
                site_url: None,
                etag: etag.map(ToString::to_string),
                last_modified: last_modified.map(ToString::to_string),
                articles: Vec::new(),
            });
        }

        let response = response.error_for_status()?;
        let final_url = response.url().clone();
        let next_etag = header_value(&response, ETAG);
        let next_last_modified = header_value(&response, LAST_MODIFIED);
        let bytes = response.bytes().await?;

        let parsed = feed_rs::parser::parse(bytes.as_ref())
            .map_err(|err| CoreError::FeedParse(err.to_string()))?;
        let (title, site_url, articles) = convert_parsed_feed(parsed, &final_url);

        Ok(FetchedFeed {
            not_modified: false,
            title,
            site_url,
            etag: next_etag,
            last_modified: next_last_modified,
            articles,
        })
    }
}

pub fn normalize_url(raw: &str) -> CoreResult<Url> {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Ok(Url::parse(trimmed)?)
    } else {
        Ok(Url::parse(&format!("https://{trimmed}"))?)
    }
}

pub fn extract_feed_links_from_html(html: &str, base_url: &Url) -> Vec<String> {
    let doc = Html::parse_document(html);
    let Ok(selector) = Selector::parse("link[rel~='alternate'][href]") else {
        return Vec::new();
    };

    let mut urls = Vec::new();
    for element in doc.select(&selector) {
        let Some(mime) = element.value().attr("type") else {
            continue;
        };
        let mime_lower = mime.to_ascii_lowercase();
        let is_feed_mime = mime_lower.contains("rss")
            || mime_lower.contains("atom")
            || mime_lower.contains("feed+json");
        if !is_feed_mime {
            continue;
        }
        if let Some(href) = element.value().attr("href")
            && let Ok(resolved) = base_url.join(href.trim())
        {
            let resolved_str = resolved.to_string();
            if !urls.contains(&resolved_str) {
                urls.push(resolved_str);
            }
        }
    }
    urls
}

fn convert_parsed_feed(
    parsed: feed_rs::model::Feed,
    feed_url: &Url,
) -> (String, Option<String>, Vec<IncomingArticle>) {
    let title = parsed
        .title
        .map(|t| t.content.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| {
            feed_url
                .host_str()
                .unwrap_or("Untitled Feed")
                .to_string()
        });

    let site_url = parsed
        .links
        .iter()
        .find(|link| link.rel.as_deref() == Some("alternate") || link.rel.is_none())
        .map(|link| resolve_feed_link(feed_url, &link.href));

    let articles = parsed
        .entries
        .into_iter()
        .filter_map(|entry| {
            let article_url = entry
                .links
                .iter()
                .find(|l| l.rel.as_deref() == Some("alternate") || l.rel.is_none())
                .or_else(|| entry.links.first())
                .map(|l| resolve_feed_link(feed_url, &l.href))
                .unwrap_or_default();

            let guid = if !entry.id.trim().is_empty() {
                entry.id.trim().to_string()
            } else if !article_url.is_empty() {
                article_url.clone()
            } else {
                return None;
            };

            let title = entry
                .title
                .map(|t| t.content.trim().to_string())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "(Untitled)".to_string());

            let author = entry
                .authors
                .first()
                .and_then(|person| person.name.as_deref())
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty());

            let content_html = entry
                .content
                .and_then(|content| content.body)
                .filter(|body| !body.trim().is_empty());

            let summary = entry
                .summary
                .map(|s| strip_html_summary(&s.content))
                .filter(|s| !s.is_empty());

            let published_at = entry
                .published
                .or(entry.updated)
                .and_then(|zdt| {
                    chrono::DateTime::from_timestamp(zdt.timestamp().as_second(), 0)
                })
                .or_else(|| Some(Utc::now()));

            Some(IncomingArticle {
                guid,
                title,
                url: article_url,
                author,
                summary,
                content_html,
                published_at,
            })
        })
        .collect();

    (title, site_url, articles)
}

fn resolve_feed_link(base_url: &Url, raw_href: &str) -> String {
    let trimmed = raw_href.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    base_url
        .join(trimmed)
        .map(|u| u.to_string())
        .unwrap_or_else(|_| trimmed.to_string())
}

fn strip_html_summary(raw: &str) -> String {
    let fragment = Html::parse_fragment(raw);
    let text: String = fragment
        .root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn header_value(
    response: &reqwest::Response,
    name: reqwest::header::HeaderName,
) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|val| val.to_str().ok())
        .map(ToString::to_string)
}

fn normalize_folder(folder: &str) -> String {
    let trimmed = folder.trim();
    if trimmed.is_empty() {
        "General".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::extract_feed_links_from_html;

    #[test]
    fn discovers_relative_and_absolute_feed_links() {
        let html = r#"
            <html><head>
                <link rel="alternate" type="application/atom+xml" href="/feed.xml" />
                <link rel="alternate" type="application/rss+xml" href="https://example.org/rss" />
                <link rel="stylesheet" type="text/css" href="/style.css" />
            </head></html>
        "#;
        let base = Url::parse("https://blog.example.org/posts/").unwrap();
        let links = extract_feed_links_from_html(html, &base);
        assert_eq!(
            links,
            vec![
                "https://blog.example.org/feed.xml".to_string(),
                "https://example.org/rss".to_string(),
            ]
        );
    }
}
