use std::path::PathBuf;

use chrono::Utc;
use image::DynamicImage;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;
use vt_rss_core::discovery::FeedFetcher;
use vt_rss_core::domain::{Feed, ReaderDocument};
use vt_rss_core::reader::{ArticleReader, document_from_fallback_html};
use vt_rss_core::storage::FeedRepository;

#[derive(Debug)]
pub enum WorkerCommand {
    AddFeed {
        url: String,
        folder: String,
    },
    RefreshFeed(Feed),
    RefreshAll(Vec<Feed>),
    FetchReader {
        url: String,
        fallback_title: String,
        fallback_byline: Option<String>,
        fallback_site: Option<String>,
        fallback_html: Option<String>,
        bypass_cache: bool,
    },
    FetchImage {
        url: String,
    },
}

#[derive(Debug)]
pub enum WorkerEvent {
    FeedAdded {
        title: String,
        inserted: usize,
    },
    FeedRefreshed {
        title: String,
        inserted: usize,
    },
    AllRefreshed {
        total_inserted: usize,
        failed: usize,
    },
    ReaderLoaded(Box<ReaderDocument>),
    ImageLoaded {
        url: String,
        image: DynamicImage,
    },
    Error(String),
}

pub fn spawn_worker(
    db_path: PathBuf,
    mut cmd_rx: UnboundedReceiver<WorkerCommand>,
    event_tx: UnboundedSender<WorkerEvent>,
) {
    tokio::spawn(async move {
        let Ok(fetcher) = FeedFetcher::new() else {
            let _ = event_tx.send(WorkerEvent::Error("Failed to initialize HTTP client".into()));
            return;
        };
        let reader = ArticleReader::new(fetcher.client().clone());

        while let Some(command) = cmd_rx.recv().await {
            match command {
                WorkerCommand::AddFeed { url, folder } => {
                    let fetcher = fetcher.clone();
                    let db_path = db_path.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match fetcher.discover_and_fetch(&url, &folder).await {
                            Ok(discovered) => {
                                let title = discovered.feed.title.clone();
                                let saved = tokio::task::spawn_blocking(move || {
                                    let repo = FeedRepository::open(&db_path)?;
                                    let feed_id = repo.upsert_feed(&discovered.feed)?;
                                    let inserted =
                                        repo.upsert_articles(feed_id, &discovered.articles)?;
                                    repo.update_feed_sync_metadata(
                                        feed_id,
                                        discovered.etag.as_deref(),
                                        discovered.last_modified.as_deref(),
                                        Utc::now(),
                                    )?;
                                    Ok::<usize, vt_rss_core::domain::CoreError>(inserted)
                                })
                                .await;

                                match saved {
                                    Ok(Ok(inserted)) => {
                                        let _ = tx.send(WorkerEvent::FeedAdded { title, inserted });
                                    }
                                    Ok(Err(err)) => {
                                        let _ = tx.send(WorkerEvent::Error(err.to_string()));
                                    }
                                    Err(err) => {
                                        let _ = tx.send(WorkerEvent::Error(err.to_string()));
                                    }
                                }
                            }
                            Err(err) => {
                                let _ = tx.send(WorkerEvent::Error(err.to_string()));
                            }
                        }
                    });
                }

                WorkerCommand::RefreshFeed(feed) => {
                    let fetcher = fetcher.clone();
                    let db_path = db_path.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match refresh_single_feed(&fetcher, &db_path, &feed).await {
                            Ok(inserted) => {
                                let _ = tx.send(WorkerEvent::FeedRefreshed {
                                    title: feed.title,
                                    inserted,
                                });
                            }
                            Err(err) => {
                                let _ = tx.send(WorkerEvent::Error(format!(
                                    "Refresh failed ({}): {err}",
                                    feed.title
                                )));
                            }
                        }
                    });
                }

                WorkerCommand::RefreshAll(feeds) => {
                    let fetcher = fetcher.clone();
                    let db_path = db_path.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        let mut join_set = JoinSet::new();
                        for feed in feeds {
                            let fetcher = fetcher.clone();
                            let db_path = db_path.clone();
                            join_set.spawn(async move {
                                refresh_single_feed(&fetcher, &db_path, &feed).await
                            });
                        }

                        let mut total_inserted = 0usize;
                        let mut failed = 0usize;
                        while let Some(res) = join_set.join_next().await {
                            match res {
                                Ok(Ok(count)) => total_inserted += count,
                                _ => failed += 1,
                            }
                        }
                        let _ = tx.send(WorkerEvent::AllRefreshed {
                            total_inserted,
                            failed,
                        });
                    });
                }

                WorkerCommand::FetchReader {
                    url,
                    fallback_title,
                    fallback_byline,
                    fallback_site,
                    fallback_html,
                    bypass_cache,
                } => {
                    let reader = reader.clone();
                    let db_path = db_path.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        if !bypass_cache {
                            let cache_db = db_path.clone();
                            let cache_url = url.clone();
                            if let Ok(Ok(Some(cached))) = tokio::task::spawn_blocking(move || {
                                let repo = FeedRepository::open(&cache_db)?;
                                repo.load_reader_cache(&cache_url)
                            })
                            .await
                            {
                                let _ = tx.send(WorkerEvent::ReaderLoaded(Box::new(cached)));
                                return;
                            }
                        }

                        let document = match reader.fetch_article(&url).await {
                            Ok(doc) => doc,
                            Err(err) => {
                                if let Some(html) = fallback_html.filter(|h| !h.trim().is_empty()) {
                                    document_from_fallback_html(
                                        &url,
                                        &fallback_title,
                                        fallback_byline,
                                        fallback_site,
                                        &html,
                                    )
                                } else {
                                    let _ = tx.send(WorkerEvent::Error(format!(
                                        "Reader fetch failed: {err}"
                                    )));
                                    return;
                                }
                            }
                        };

                        let to_cache = document.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            if let Ok(repo) = FeedRepository::open(&db_path) {
                                let _ = repo.save_reader_cache(&to_cache);
                            }
                        })
                        .await;

                        let _ = tx.send(WorkerEvent::ReaderLoaded(Box::new(document)));
                    });
                }

                WorkerCommand::FetchImage { url } => {
                    let client = fetcher.client().clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        let Ok(resp) = client.get(&url).send().await else {
                            return;
                        };
                        if !resp.status().is_success() {
                            return;
                        }
                        let Ok(bytes) = resp.bytes().await else {
                            return;
                        };
                        if bytes.len() > 8 * 1024 * 1024 {
                            return;
                        }
                        let decoded = tokio::task::spawn_blocking(move || {
                            image::load_from_memory(&bytes).ok()
                        })
                        .await;
                        if let Ok(Some(image)) = decoded {
                            let _ = tx.send(WorkerEvent::ImageLoaded { url, image });
                        }
                    });
                }
            }
        }
    });
}

async fn refresh_single_feed(
    fetcher: &FeedFetcher,
    db_path: &PathBuf,
    feed: &Feed,
) -> Result<usize, String> {
    let fetched = fetcher
        .fetch_feed(
            &feed.url,
            feed.etag.as_deref(),
            feed.last_modified.as_deref(),
        )
        .await
        .map_err(|e| e.to_string())?;

    let feed_id = feed.id;
    let db_path = db_path.clone();
    tokio::task::spawn_blocking(move || {
        let repo = FeedRepository::open(&db_path)?;
        let inserted = if fetched.not_modified {
            0
        } else {
            repo.upsert_articles(feed_id, &fetched.articles)?
        };
        repo.update_feed_sync_metadata(
            feed_id,
            fetched.etag.as_deref(),
            fetched.last_modified.as_deref(),
            Utc::now(),
        )?;
        Ok::<usize, vt_rss_core::domain::CoreError>(inserted)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}
