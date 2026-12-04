use std::path::Path;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::domain::{
    Article, ArticleFilter, CoreError, CoreResult, Feed, IncomingArticle, NewFeed, ReaderDocument,
};

pub struct FeedRepository {
    conn: Connection,
}

impl FeedRepository {
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let repo = Self { conn };
        repo.initialize_schema()?;
        Ok(repo)
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        let repo = Self { conn };
        repo.initialize_schema()?;
        Ok(repo)
    }

    fn initialize_schema(&self) -> CoreResult<()> {
        self.conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA temp_store = MEMORY;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS feeds (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                site_url TEXT,
                folder TEXT NOT NULL DEFAULT 'General',
                etag TEXT,
                last_modified TEXT,
                last_fetched_at TEXT
            );

            CREATE TABLE IF NOT EXISTS articles (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                feed_id INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
                guid TEXT NOT NULL,
                title TEXT NOT NULL,
                url TEXT NOT NULL,
                author TEXT,
                summary TEXT,
                content_html TEXT,
                published_at TEXT,
                is_read INTEGER NOT NULL DEFAULT 0,
                is_starred INTEGER NOT NULL DEFAULT 0,
                UNIQUE(feed_id, guid)
            );

            CREATE INDEX IF NOT EXISTS idx_articles_feed_pub
                ON articles(feed_id, published_at DESC);

            CREATE INDEX IF NOT EXISTS idx_articles_unread_feed
                ON articles(feed_id) WHERE is_read = 0;

            CREATE INDEX IF NOT EXISTS idx_articles_starred
                ON articles(published_at DESC) WHERE is_starred = 1;

            CREATE TABLE IF NOT EXISTS reader_cache (
                url TEXT PRIMARY KEY,
                document_json TEXT NOT NULL,
                plain_text TEXT NOT NULL,
                fetched_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS articles_fts USING fts5(
                title,
                summary,
                content='articles',
                content_rowid='id'
            );

            CREATE TRIGGER IF NOT EXISTS articles_ai AFTER INSERT ON articles BEGIN
                INSERT INTO articles_fts(rowid, title, summary)
                VALUES (new.id, new.title, COALESCE(new.summary, ''));
            END;

            CREATE TRIGGER IF NOT EXISTS articles_ad AFTER DELETE ON articles BEGIN
                INSERT INTO articles_fts(articles_fts, rowid, title, summary)
                VALUES ('delete', old.id, old.title, COALESCE(old.summary, ''));
            END;

            CREATE TRIGGER IF NOT EXISTS articles_au AFTER UPDATE OF title, summary ON articles BEGIN
                INSERT INTO articles_fts(articles_fts, rowid, title, summary)
                VALUES ('delete', old.id, old.title, COALESCE(old.summary, ''));
                INSERT INTO articles_fts(rowid, title, summary)
                VALUES (new.id, new.title, COALESCE(new.summary, ''));
            END;
            ",
        )?;
        Ok(())
    }

    pub fn upsert_feed(&self, feed: &NewFeed) -> CoreResult<i64> {
        self.conn.execute(
            "
            INSERT INTO feeds (title, url, site_url, folder)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(url) DO UPDATE SET
                title = excluded.title,
                site_url = COALESCE(excluded.site_url, feeds.site_url),
                folder = excluded.folder
            ",
            params![feed.title, feed.url, feed.site_url, feed.folder],
        )?;

        let id: i64 = self.conn.query_row(
            "SELECT id FROM feeds WHERE url = ?1",
            params![feed.url],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    pub fn delete_feed(&self, feed_id: i64) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM feeds WHERE id = ?1", params![feed_id])?;
        Ok(())
    }

    pub fn update_feed_sync_metadata(
        &self,
        feed_id: i64,
        etag: Option<&str>,
        last_modified: Option<&str>,
        fetched_at: DateTime<Utc>,
    ) -> CoreResult<()> {
        self.conn.execute(
            "
            UPDATE feeds
            SET etag = ?2, last_modified = ?3, last_fetched_at = ?4
            WHERE id = ?1
            ",
            params![feed_id, etag, last_modified, fetched_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn list_feeds(&self) -> CoreResult<Vec<Feed>> {
        let mut stmt = self.conn.prepare(
            "
            SELECT
                f.id,
                f.title,
                f.url,
                f.site_url,
                f.folder,
                f.etag,
                f.last_modified,
                f.last_fetched_at,
                COUNT(a.id) AS unread_count
            FROM feeds f
            LEFT JOIN articles a ON a.feed_id = f.id AND a.is_read = 0
            GROUP BY f.id
            ORDER BY f.folder ASC, f.title ASC
            ",
        )?;

        let rows = stmt.query_map([], |row| {
            let last_fetched_raw: Option<String> = row.get(7)?;
            let last_fetched_at = last_fetched_raw
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));

            Ok(Feed {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                site_url: row.get(3)?,
                folder: row.get(4)?,
                etag: row.get(5)?,
                last_modified: row.get(6)?,
                last_fetched_at,
                unread_count: row.get::<_, i64>(8)? as usize,
            })
        })?;

        let mut feeds = Vec::new();
        for row in rows {
            feeds.push(row?);
        }
        Ok(feeds)
    }

    pub fn upsert_articles(&self, feed_id: i64, items: &[IncomingArticle]) -> CoreResult<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut inserted = 0usize;

        {
            let mut stmt = tx.prepare(
                "
                INSERT INTO articles (
                    feed_id, guid, title, url, author, summary, content_html, published_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(feed_id, guid) DO NOTHING
                ",
            )?;

            for item in items {
                let published = item.published_at.map(|dt| dt.to_rfc3339());
                let count = stmt.execute(params![
                    feed_id,
                    item.guid,
                    item.title,
                    item.url,
                    item.author,
                    item.summary,
                    item.content_html,
                    published,
                ])?;
                inserted += count;
            }
        }

        tx.commit()?;
        Ok(inserted)
    }

    pub fn list_articles(&self, filter: &ArticleFilter, limit: usize) -> CoreResult<Vec<Article>> {
        let limit_i64 = limit as i64;
        match filter {
            ArticleFilter::All => self.query_articles(
                "
                SELECT a.id, a.feed_id, f.title, a.guid, a.title, a.url, a.author,
                       a.summary, a.content_html, a.published_at, a.is_read, a.is_starred
                FROM articles a
                JOIN feeds f ON f.id = a.feed_id
                ORDER BY COALESCE(a.published_at, '') DESC, a.id DESC
                LIMIT ?1
                ",
                params![limit_i64],
            ),
            ArticleFilter::Unread => self.query_articles(
                "
                SELECT a.id, a.feed_id, f.title, a.guid, a.title, a.url, a.author,
                       a.summary, a.content_html, a.published_at, a.is_read, a.is_starred
                FROM articles a
                JOIN feeds f ON f.id = a.feed_id
                WHERE a.is_read = 0
                ORDER BY COALESCE(a.published_at, '') DESC, a.id DESC
                LIMIT ?1
                ",
                params![limit_i64],
            ),
            ArticleFilter::Starred => self.query_articles(
                "
                SELECT a.id, a.feed_id, f.title, a.guid, a.title, a.url, a.author,
                       a.summary, a.content_html, a.published_at, a.is_read, a.is_starred
                FROM articles a
                JOIN feeds f ON f.id = a.feed_id
                WHERE a.is_starred = 1
                ORDER BY COALESCE(a.published_at, '') DESC, a.id DESC
                LIMIT ?1
                ",
                params![limit_i64],
            ),
            ArticleFilter::Feed(feed_id) => self.query_articles(
                "
                SELECT a.id, a.feed_id, f.title, a.guid, a.title, a.url, a.author,
                       a.summary, a.content_html, a.published_at, a.is_read, a.is_starred
                FROM articles a
                JOIN feeds f ON f.id = a.feed_id
                WHERE a.feed_id = ?1
                ORDER BY COALESCE(a.published_at, '') DESC, a.id DESC
                LIMIT ?2
                ",
                params![feed_id, limit_i64],
            ),
            ArticleFilter::Folder(folder) => self.query_articles(
                "
                SELECT a.id, a.feed_id, f.title, a.guid, a.title, a.url, a.author,
                       a.summary, a.content_html, a.published_at, a.is_read, a.is_starred
                FROM articles a
                JOIN feeds f ON f.id = a.feed_id
                WHERE f.folder = ?1
                ORDER BY COALESCE(a.published_at, '') DESC, a.id DESC
                LIMIT ?2
                ",
                params![folder, limit_i64],
            ),
            ArticleFilter::Search(query) => {
                let sanitized = sanitize_fts_query(query);
                if sanitized.is_empty() {
                    return self.list_articles(&ArticleFilter::All, limit);
                }
                self.query_articles(
                    "
                    SELECT a.id, a.feed_id, f.title, a.guid, a.title, a.url, a.author,
                           a.summary, a.content_html, a.published_at, a.is_read, a.is_starred
                    FROM articles_fts fts
                    JOIN articles a ON a.id = fts.rowid
                    JOIN feeds f ON f.id = a.feed_id
                    WHERE articles_fts MATCH ?1
                    ORDER BY rank, COALESCE(a.published_at, '') DESC
                    LIMIT ?2
                    ",
                    params![sanitized, limit_i64],
                )
            }
        }
    }

    fn query_articles<P: rusqlite::Params>(&self, sql: &str, params: P) -> CoreResult<Vec<Article>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, |row| {
            let published_raw: Option<String> = row.get(9)?;
            let published_at = published_raw
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));

            Ok(Article {
                id: row.get(0)?,
                feed_id: row.get(1)?,
                feed_title: row.get(2)?,
                guid: row.get(3)?,
                title: row.get(4)?,
                url: row.get(5)?,
                author: row.get(6)?,
                summary: row.get(7)?,
                content_html: row.get(8)?,
                published_at,
                is_read: row.get::<_, i64>(10)? != 0,
                is_starred: row.get::<_, i64>(11)? != 0,
            })
        })?;

        let mut articles = Vec::new();
        for row in rows {
            articles.push(row?);
        }
        Ok(articles)
    }

    pub fn set_article_read(&self, article_id: i64, is_read: bool) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE articles SET is_read = ?2 WHERE id = ?1",
            params![article_id, i64::from(is_read)],
        )?;
        Ok(())
    }

    pub fn toggle_article_starred(&self, article_id: i64) -> CoreResult<bool> {
        self.conn.execute(
            "UPDATE articles SET is_starred = CASE WHEN is_starred = 0 THEN 1 ELSE 0 END WHERE id = ?1",
            params![article_id],
        )?;
        let starred: i64 = self.conn.query_row(
            "SELECT is_starred FROM articles WHERE id = ?1",
            params![article_id],
            |row| row.get(0),
        )?;
        Ok(starred != 0)
    }

    pub fn mark_feed_read(&self, feed_id: i64) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE articles SET is_read = 1 WHERE feed_id = ?1",
            params![feed_id],
        )?;
        Ok(())
    }

    pub fn mark_all_read(&self) -> CoreResult<()> {
        self.conn.execute("UPDATE articles SET is_read = 1", [])?;
        Ok(())
    }

    pub fn save_reader_cache(&self, document: &ReaderDocument) -> CoreResult<()> {
        let json = serde_json::to_string(document)
            .map_err(|e| CoreError::Serialization(e.to_string()))?;
        let plain = document.plain_text();
        self.conn.execute(
            "
            INSERT INTO reader_cache (url, document_json, plain_text, fetched_at)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(url) DO UPDATE SET
                document_json = excluded.document_json,
                plain_text = excluded.plain_text,
                fetched_at = excluded.fetched_at
            ",
            params![document.url, json, plain, document.fetched_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn load_reader_cache(&self, url: &str) -> CoreResult<Option<ReaderDocument>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT document_json FROM reader_cache WHERE url = ?1",
                params![url],
                |row| row.get(0),
            )
            .optional()?;

        match raw {
            Some(json) => {
                let doc = serde_json::from_str(&json)
                    .map_err(|e| CoreError::Serialization(e.to_string()))?;
                Ok(Some(doc))
            }
            None => Ok(None),
        }
    }

    pub fn total_unread_count(&self) -> CoreResult<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM articles WHERE is_read = 0",
            [],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    pub fn total_starred_count(&self) -> CoreResult<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM articles WHERE is_starred = 1",
            [],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    pub fn get_setting(&self, key: &str) -> CoreResult<Option<String>> {
        let value = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> CoreResult<()> {
        self.conn.execute(
            "
            INSERT INTO settings (key, value)
            VALUES (?1, ?2)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            ",
            params![key, value],
        )?;
        Ok(())
    }
}

fn sanitize_fts_query(raw: &str) -> String {
    raw.split_whitespace()
        .filter_map(|token| {
            let cleaned: String = token
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                Some(format!("\"{cleaned}\"*"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::FeedRepository;
    use crate::domain::{
        ArticleFilter, IncomingArticle, InlineSpan, NewFeed, ReaderBlock, ReaderDocument,
    };

    #[test]
    fn stores_feeds_articles_fts_search_and_reader_cache() {
        let repo = FeedRepository::open_in_memory().unwrap();
        let feed_id = repo
            .upsert_feed(&NewFeed {
                title: "Rust Blog".into(),
                url: "https://blog.rust-lang.org/feed.xml".into(),
                site_url: Some("https://blog.rust-lang.org".into()),
                folder: "Engineering".into(),
            })
            .unwrap();

        let inserted = repo
            .upsert_articles(
                feed_id,
                &[
                    IncomingArticle {
                        guid: "rust-1".into(),
                        title: "Announcing Rust 1.100".into(),
                        url: "https://blog.rust-lang.org/1.100".into(),
                        author: Some("Rust Team".into()),
                        summary: Some("Fast compiler and async improvements".into()),
                        content_html: None,
                        published_at: Some(Utc::now()),
                    },
                    IncomingArticle {
                        guid: "rust-2".into(),
                        title: "Async Traits Deep Dive".into(),
                        url: "https://blog.rust-lang.org/async".into(),
                        author: None,
                        summary: Some("Ergonomics for zero-cost futures".into()),
                        content_html: None,
                        published_at: Some(Utc::now()),
                    },
                ],
            )
            .unwrap();
        assert_eq!(inserted, 2);

        let search_hits = repo
            .list_articles(&ArticleFilter::Search("compiler".into()), 20)
            .unwrap();
        assert_eq!(search_hits.len(), 1);
        assert_eq!(search_hits[0].guid, "rust-1");

        repo.set_article_read(search_hits[0].id, true).unwrap();
        assert_eq!(repo.total_unread_count().unwrap(), 1);

        let starred = repo.toggle_article_starred(search_hits[0].id).unwrap();
        assert!(starred);
        assert_eq!(repo.total_starred_count().unwrap(), 1);

        let doc = ReaderDocument {
            url: "https://blog.rust-lang.org/1.100".into(),
            title: "Announcing Rust 1.100".into(),
            byline: Some("Rust Team".into()),
            site_name: Some("Rust Blog".into()),
            clean_html: Some("<p>Hello</p>".into()),
            requires_live_browser: false,
            blocks: vec![ReaderBlock::Paragraph(vec![InlineSpan::Plain("Hello".into())])],
            links: vec![],
            fetched_at: Utc::now(),
        };
        repo.save_reader_cache(&doc).unwrap();
        let cached = repo
            .load_reader_cache("https://blog.rust-lang.org/1.100")
            .unwrap()
            .unwrap();
        assert_eq!(cached.title, "Announcing Rust 1.100");

        repo.set_setting("reader_theme", "sepia").unwrap();
        assert_eq!(
            repo.get_setting("reader_theme").unwrap().as_deref(),
            Some("sepia")
        );
    }
}
