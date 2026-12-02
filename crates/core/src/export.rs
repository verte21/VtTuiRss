use std::collections::BTreeMap;
use std::path::Path;

use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};

use crate::domain::{CoreError, CoreResult, Feed, NewFeed};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedsConfigFile {
    #[serde(default)]
    pub feeds: Vec<FeedConfigEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeedConfigEntry {
    pub title: String,
    pub url: String,
    #[serde(default = "default_folder")]
    pub folder: String,
    pub site_url: Option<String>,
}

fn default_folder() -> String {
    "General".to_string()
}

pub fn export_feeds_toml(feeds: &[Feed]) -> CoreResult<String> {
    let config = FeedsConfigFile {
        feeds: feeds
            .iter()
            .map(|feed| FeedConfigEntry {
                title: feed.title.clone(),
                url: feed.url.clone(),
                folder: feed.folder.clone(),
                site_url: feed.site_url.clone(),
            })
            .collect(),
    };
    toml::to_string_pretty(&config).map_err(|e| CoreError::Serialization(e.to_string()))
}

pub fn parse_feeds_toml(content: &str) -> CoreResult<Vec<NewFeed>> {
    let parsed: FeedsConfigFile =
        toml::from_str(content).map_err(|e| CoreError::Serialization(e.to_string()))?;
    Ok(parsed
        .feeds
        .into_iter()
        .map(|entry| NewFeed {
            title: entry.title,
            url: entry.url,
            site_url: entry.site_url,
            folder: entry.folder,
        })
        .collect())
}

pub fn export_feeds_opml(feeds: &[Feed]) -> String {
    let mut by_folder: BTreeMap<&str, Vec<&Feed>> = BTreeMap::new();
    for feed in feeds {
        by_folder.entry(feed.folder.as_str()).or_default().push(feed);
    }

    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n    <title>VtTuiRss Subscriptions</title>\n  </head>\n  <body>\n",
    );

    for (folder, folder_feeds) in by_folder {
        let escaped_folder = escape_xml_attr(folder);
        xml.push_str(&format!(
            "    <outline text=\"{escaped_folder}\" title=\"{escaped_folder}\">\n"
        ));
        for feed in folder_feeds {
            let title = escape_xml_attr(&feed.title);
            let xml_url = escape_xml_attr(&feed.url);
            let html_attr = feed
                .site_url
                .as_deref()
                .map(|site| format!(" htmlUrl=\"{}\"", escape_xml_attr(site)))
                .unwrap_or_default();
            xml.push_str(&format!(
                "      <outline type=\"rss\" text=\"{title}\" title=\"{title}\" xmlUrl=\"{xml_url}\"{html_attr} />\n"
            ));
        }
        xml.push_str("    </outline>\n");
    }

    xml.push_str("  </body>\n</opml>\n");
    xml
}

pub fn parse_feeds_opml(content: &str) -> CoreResult<Vec<NewFeed>> {
    let doc = Html::parse_document(content);
    let outline_selector = Selector::parse("outline")
        .map_err(|e| CoreError::Serialization(format!("selector error: {e}")))?;

    let mut feeds = Vec::new();
    for element in doc.select(&outline_selector) {
        let Some(xml_url) = element.value().attr("xmlurl").or_else(|| element.value().attr("xmlUrl")) else {
            continue;
        };

        let title = element
            .value()
            .attr("title")
            .or_else(|| element.value().attr("text"))
            .unwrap_or(xml_url)
            .trim()
            .to_string();

        let site_url = element
            .value()
            .attr("htmlurl")
            .or_else(|| element.value().attr("htmlUrl"))
            .map(ToString::to_string);

        let folder = element
            .parent()
            .and_then(|parent| parent.value().as_element())
            .filter(|parent_el| parent_el.name().eq_ignore_ascii_case("outline"))
            .and_then(|parent_el| parent_el.attr("title").or_else(|| parent_el.attr("text")))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(default_folder);

        feeds.push(NewFeed {
            title,
            url: xml_url.trim().to_string(),
            site_url,
            folder,
        });
    }

    Ok(feeds)
}

pub fn write_text_file(path: &Path, content: &str) -> CoreResult<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(())
}

fn escape_xml_attr(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::{export_feeds_opml, export_feeds_toml, parse_feeds_opml, parse_feeds_toml};
    use crate::domain::Feed;

    fn sample_feeds() -> Vec<Feed> {
        vec![Feed {
            id: 1,
            title: "Rust Blog".into(),
            url: "https://blog.rust-lang.org/feed.xml".into(),
            site_url: Some("https://blog.rust-lang.org".into()),
            folder: "Systems".into(),
            unread_count: 3,
            etag: None,
            last_modified: None,
            last_fetched_at: None,
        }]
    }

    #[test]
    fn roundtrips_toml_and_opml() {
        let feeds = sample_feeds();

        let toml_text = export_feeds_toml(&feeds).unwrap();
        let from_toml = parse_feeds_toml(&toml_text).unwrap();
        assert_eq!(from_toml.len(), 1);
        assert_eq!(from_toml[0].url, feeds[0].url);
        assert_eq!(from_toml[0].folder, "Systems");

        let opml_text = export_feeds_opml(&feeds);
        let from_opml = parse_feeds_opml(&opml_text).unwrap();
        assert_eq!(from_opml.len(), 1);
        assert_eq!(from_opml[0].title, "Rust Blog");
        assert_eq!(from_opml[0].folder, "Systems");
    }
}
