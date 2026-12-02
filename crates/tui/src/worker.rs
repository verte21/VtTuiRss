use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use tokio::sync::Mutex;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;
use vt_rss_core::discovery::FeedFetcher;
use vt_rss_core::domain::{
    CoreError, Feed, InlineSpan, ReaderBlock, ReaderDocument, ReaderTheme,
};
use vt_rss_core::reader::{
    ArticleReader, document_from_fallback_html, looks_like_skeleton_reader_html,
};
use vt_rss_core::storage::FeedRepository;

use crate::agents::{DetectedAgent, launch_agent_popup, write_article_context_markdown};
use crate::browser::{OpenTarget, TerminalBrowser};
use crate::reader_server::LocalReaderServer;

#[derive(Debug)]
pub enum WorkerCommand {
    AddFeed {
        url: String,
        folder: String,
    },
    RefreshFeed(Feed),
    RefreshAll(Vec<Feed>),
    FetchReader {
        request_id: u64,
        url: String,
        fallback_title: String,
        fallback_byline: Option<String>,
        fallback_site: Option<String>,
        fallback_html: Option<String>,
        bypass_cache: bool,
        browser_target: Option<OpenTarget>,
        theme: ReaderTheme,
    },
    OpenLiveInTerminalBrowser {
        url: String,
        title: String,
        target: OpenTarget,
    },
    ApplyThemeToActiveDocument {
        document: Box<ReaderDocument>,
        theme: ReaderTheme,
    },
    SetActiveAgent(DetectedAgent),
    ClosePopup,
    AttachAgentToDocument {
        agent: DetectedAgent,
        document: Box<ReaderDocument>,
    },
    AttachAgentToArticle {
        agent: DetectedAgent,
        url: String,
        fallback_title: String,
        fallback_byline: Option<String>,
        fallback_site: Option<String>,
        fallback_html: Option<String>,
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
    ReaderLoaded {
        request_id: u64,
        document: Box<ReaderDocument>,
    },
    BrowserOpened {
        label: String,
    },
    Error(String),
}

pub fn spawn_worker(
    db_path: PathBuf,
    data_dir: PathBuf,
    reader_server: Option<LocalReaderServer>,
    mut active_agent: Option<DetectedAgent>,
    mut cmd_rx: UnboundedReceiver<WorkerCommand>,
    mut ask_rx: UnboundedReceiver<ReaderDocument>,
    mut close_rx: UnboundedReceiver<String>,
    event_tx: UnboundedSender<WorkerEvent>,
) {
    tokio::spawn(async move {
        let Ok(fetcher) = FeedFetcher::new() else {
            let _ = event_tx.send(WorkerEvent::Error("Failed to initialize HTTP client".into()));
            return;
        };
        let reader = ArticleReader::new(fetcher.client().clone());
        let terminal_browser = TerminalBrowser::detect();
        let agent_context_root = data_dir.join("agent-context");
        let popup_layer: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        loop {
            tokio::select! {
                Some(_closed_key) = close_rx.recv() => {
                    let popup_layer = Arc::clone(&popup_layer);
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        let existing = popup_layer.lock().await.take();
                        if let Some(layer_id) = existing {
                            let _ = TerminalBrowser::close_rex_layer(&layer_id).await;
                            let _ = tx.send(WorkerEvent::BrowserOpened {
                                label: "Closed popup".to_string(),
                            });
                        }
                    });
                }
                Some(doc_from_page) = ask_rx.recv() => {
                    if let Some(agent) = active_agent.clone() {
                        spawn_agent_attachment(
                            agent,
                            doc_from_page,
                            terminal_browser.clone(),
                            agent_context_root.clone(),
                            event_tx.clone(),
                        );
                    } else {
                        let _ = event_tx.send(WorkerEvent::Error(
                            "No CLI agents detected on PATH".into(),
                        ));
                    }
                }
                maybe_cmd = cmd_rx.recv() => {
                    let Some(command) = maybe_cmd else {
                        break;
                    };
                    match command {
                        WorkerCommand::SetActiveAgent(agent) => {
                            active_agent = Some(agent);
                        }

                        WorkerCommand::ClosePopup => {
                            let popup_layer = Arc::clone(&popup_layer);
                            let tx = event_tx.clone();
                            tokio::spawn(async move {
                                let existing = popup_layer.lock().await.take();
                                if let Some(layer_id) = existing {
                                    let _ = TerminalBrowser::close_rex_layer(&layer_id).await;
                                    let _ = tx.send(WorkerEvent::BrowserOpened {
                                        label: "Closed popup".to_string(),
                                    });
                                }
                            });
                        }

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
                            request_id,
                            url,
                            fallback_title,
                            fallback_byline,
                            fallback_site,
                            fallback_html,
                            bypass_cache,
                            browser_target,
                            theme,
                        } => {
                            let reader = reader.clone();
                            let db_path = db_path.clone();
                            let browser = terminal_browser.clone();
                            let server = reader_server.clone();
                            let popup_layer = Arc::clone(&popup_layer);
                            let agent_label = active_agent.as_ref().map(|a| a.id);
                            let tx = event_tx.clone();
                            tokio::spawn(async move {
                                let cached_doc = if !bypass_cache {
                                    let cache_db = db_path.clone();
                                    let cache_url = url.clone();
                                    tokio::task::spawn_blocking(move || {
                                        let repo = FeedRepository::open(&cache_db)?;
                                        repo.load_reader_cache(&cache_url)
                                    })
                                    .await
                                    .ok()
                                    .and_then(|res| res.ok())
                                    .flatten()
                                    .filter(|doc| doc.clean_html.is_some())
                                } else {
                                    None
                                };

                                let document = match cached_doc {
                                    Some(doc) => doc,
                                    None => {
                                        let fetched_doc = match reader.fetch_article(&url).await {
                                            Ok(doc) => doc,
                                            Err(CoreError::BlockedByRemote {
                                                url: blocked_url,
                                                status,
                                            }) => ReaderDocument {
                                                url: blocked_url,
                                                title: fallback_title.clone(),
                                                byline: fallback_byline.clone(),
                                                site_name: fallback_site.clone(),
                                                clean_html: None,
                                                requires_live_browser: true,
                                                blocks: vec![ReaderBlock::Paragraph(vec![
                                                    InlineSpan::Plain(format!(
                                                        "Site blocked automated fetch (HTTP {status}) — opening live in browser."
                                                    )),
                                                ])],
                                                links: Vec::new(),
                                                fetched_at: Utc::now(),
                                            },
                                            Err(err) => {
                                                if let Some(html) =
                                                    fallback_html.filter(|h| !h.trim().is_empty())
                                                {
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

                                        if !fetched_doc.requires_live_browser {
                                            let to_cache = fetched_doc.clone();
                                            let _ = tokio::task::spawn_blocking(move || {
                                                if let Ok(repo) = FeedRepository::open(&db_path) {
                                                    let _ = repo.save_reader_cache(&to_cache);
                                                }
                                            })
                                            .await;
                                        }

                                        fetched_doc
                                    }
                                };

                                if let Some(target) = browser_target
                                    && let Some(browser) = browser
                                    && let Some(server) = server
                                {
                                    let use_live = looks_like_skeleton_reader_html(&document);
                                    let is_popup = target == OpenTarget::FloatingPopup;
                                    if is_popup {
                                        let prev = popup_layer.lock().await.take();
                                        if let Some(prev_id) = prev {
                                            let _ = TerminalBrowser::close_rex_layer(&prev_id).await;
                                        }
                                    }

                                    let (open_url, status_label) = if use_live {
                                        (
                                            document.url.clone(),
                                            format!(
                                                "Interactive page — opened live ({}): {}",
                                                target.label(),
                                                document.title
                                            ),
                                        )
                                    } else {
                                        let local_url = server.publish_document(
                                            &document,
                                            theme,
                                            agent_label,
                                            is_popup,
                                        );
                                        (
                                            local_url,
                                            format!(
                                                "Reader ({}, {}): {}",
                                                target.label(),
                                                theme.label(),
                                                document.title
                                            ),
                                        )
                                    };

                                    match browser.open_url(&open_url, target, &document.title).await {
                                        Ok(maybe_layer) => {
                                            if let Some(layer_id) = maybe_layer {
                                                *popup_layer.lock().await = Some(layer_id);
                                            }
                                            let _ = tx.send(WorkerEvent::BrowserOpened {
                                                label: status_label,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = tx.send(WorkerEvent::Error(err));
                                        }
                                    }
                                }

                                let _ = tx.send(WorkerEvent::ReaderLoaded {
                                    request_id,
                                    document: Box::new(document),
                                });
                            });
                        }

                        WorkerCommand::OpenLiveInTerminalBrowser { url, title, target } => {
                            let browser = terminal_browser.clone();
                            let popup_layer = Arc::clone(&popup_layer);
                            let tx = event_tx.clone();
                            tokio::spawn(async move {
                                let Some(browser) = browser else {
                                    let _ = tx.send(WorkerEvent::Error(
                                        "terminal-browser not found on PATH".into(),
                                    ));
                                    return;
                                };
                                if target == OpenTarget::FloatingPopup {
                                    let prev = popup_layer.lock().await.take();
                                    if let Some(prev_id) = prev {
                                        let _ = TerminalBrowser::close_rex_layer(&prev_id).await;
                                    }
                                }
                                match browser.open_url(&url, target, &title).await {
                                    Ok(maybe_layer) => {
                                        if let Some(layer_id) = maybe_layer {
                                            *popup_layer.lock().await = Some(layer_id);
                                        }
                                        let _ = tx.send(WorkerEvent::BrowserOpened {
                                            label: format!("Live ({}): {title}", target.label()),
                                        });
                                    }
                                    Err(err) => {
                                        let _ = tx.send(WorkerEvent::Error(err));
                                    }
                                }
                            });
                        }

                        WorkerCommand::ApplyThemeToActiveDocument { document, theme } => {
                            let browser = terminal_browser.clone();
                            let server = reader_server.clone();
                            let agent_label = active_agent.as_ref().map(|a| a.id);
                            let tx = event_tx.clone();
                            tokio::spawn(async move {
                                let (Some(browser), Some(server)) = (browser, server) else {
                                    return;
                                };
                                if looks_like_skeleton_reader_html(&document) {
                                    return;
                                }
                                let local_url =
                                    server.publish_document(&document, theme, agent_label, false);
                                match browser.reload_current_tab_if_open(&local_url).await {
                                    Ok(true) => {
                                        let _ = tx.send(WorkerEvent::BrowserOpened {
                                            label: format!("Theme applied: {}", theme.label()),
                                        });
                                    }
                                    Ok(false) => {}
                                    Err(err) => {
                                        let _ = tx.send(WorkerEvent::Error(err));
                                    }
                                }
                            });
                        }

                        WorkerCommand::AttachAgentToDocument { agent, document } => {
                            spawn_agent_attachment(
                                agent,
                                *document,
                                terminal_browser.clone(),
                                agent_context_root.clone(),
                                event_tx.clone(),
                            );
                        }

                        WorkerCommand::AttachAgentToArticle {
                            agent,
                            url,
                            fallback_title,
                            fallback_byline,
                            fallback_site,
                            fallback_html,
                        } => {
                            let reader = reader.clone();
                            let db_path = db_path.clone();
                            let browser = terminal_browser.clone();
                            let context_root = agent_context_root.clone();
                            let tx = event_tx.clone();
                            tokio::spawn(async move {
                                let cached_doc = {
                                    let cache_db = db_path.clone();
                                    let cache_url = url.clone();
                                    tokio::task::spawn_blocking(move || {
                                        let repo = FeedRepository::open(&cache_db)?;
                                        repo.load_reader_cache(&cache_url)
                                    })
                                    .await
                                    .ok()
                                    .and_then(|res| res.ok())
                                    .flatten()
                                };

                                let document = match cached_doc {
                                    Some(doc) => doc,
                                    None => match reader.fetch_article(&url).await {
                                        Ok(doc) => {
                                            if !doc.requires_live_browser {
                                                let to_cache = doc.clone();
                                                let _ = tokio::task::spawn_blocking(move || {
                                                    if let Ok(repo) = FeedRepository::open(&db_path) {
                                                        let _ = repo.save_reader_cache(&to_cache);
                                                    }
                                                })
                                                .await;
                                            }
                                            doc
                                        }
                                        Err(_) => document_from_fallback_html(
                                            &url,
                                            &fallback_title,
                                            fallback_byline,
                                            fallback_site,
                                            fallback_html.as_deref().unwrap_or(""),
                                        ),
                                    },
                                };

                                spawn_agent_attachment(agent, document, browser, context_root, tx);
                            });
                        }
                    }
                }
            }
        }
    });
}

fn spawn_agent_attachment(
    agent: DetectedAgent,
    mut document: ReaderDocument,
    browser: Option<TerminalBrowser>,
    context_root: PathBuf,
    tx: UnboundedSender<WorkerEvent>,
) {
    tokio::spawn(async move {
        let needs_live_dom = looks_like_skeleton_reader_html(&document)
            || document.plain_text().trim().chars().count() < 400;

        if needs_live_dom
            && let Some(ref browser) = browser
            && let Some((live_title, live_url, live_text)) = browser.extract_live_page_text().await
        {
            if !live_title.trim().is_empty() {
                document.title = live_title;
            }
            if live_url.starts_with("http://") || live_url.starts_with("https://") {
                if !live_url.starts_with("http://127.0.0.1:") {
                    document.url = live_url;
                }
            }
            document.blocks = live_text
                .split("\n\n")
                .map(str::trim)
                .filter(|chunk| !chunk.is_empty())
                .map(|chunk| ReaderBlock::Paragraph(vec![InlineSpan::Plain(chunk.to_string())]))
                .collect();
        }

        let doc_for_md = document.clone();
        let written = tokio::task::spawn_blocking(move || {
            write_article_context_markdown(&context_root, &doc_for_md)
        })
        .await;

        match written {
            Ok(Ok((article_dir, _))) => {
                match launch_agent_popup(&agent, &document, &article_dir).await {
                    Ok(()) => {
                        let _ = tx.send(WorkerEvent::BrowserOpened {
                            label: format!("Attached {} → {}", agent.name, document.title),
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(WorkerEvent::Error(err));
                    }
                }
            }
            Ok(Err(err)) => {
                let _ = tx.send(WorkerEvent::Error(format!(
                    "Failed writing article context: {err}"
                )));
            }
            Err(err) => {
                let _ = tx.send(WorkerEvent::Error(err.to_string()));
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
