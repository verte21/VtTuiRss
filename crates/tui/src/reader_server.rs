use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, RwLock};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedSender;
use vt_rss_core::domain::{ReaderDocument, ReaderTheme};
use vt_rss_core::reader::render_reader_html_with_actions;

struct PublishedPage {
    html: String,
    document: ReaderDocument,
}

#[derive(Clone)]
pub struct LocalReaderServer {
    port: u16,
    pages: Arc<RwLock<HashMap<String, PublishedPage>>>,
}

impl LocalReaderServer {
    pub async fn start(
        ask_tx: UnboundedSender<ReaderDocument>,
        close_tx: UnboundedSender<String>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let pages: Arc<RwLock<HashMap<String, PublishedPage>>> =
            Arc::new(RwLock::new(HashMap::new()));
        let pages_task = Arc::clone(&pages);

        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let pages = Arc::clone(&pages_task);
                let ask_tx = ask_tx.clone();
                let close_tx = close_tx.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = request.lines().next().unwrap_or("").split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");

                    if method == "POST"
                        && let Some(key) = path.strip_prefix("/close/")
                    {
                        let _ = close_tx.send(key.to_string());
                        let body = r#"{"ok":true}"#;
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                        let _ = stream.shutdown().await;
                        return;
                    }

                    if method == "POST"
                        && let Some(key) = path.strip_prefix("/ask/")
                    {
                        let doc = pages
                            .read()
                            .ok()
                            .and_then(|map| map.get(key).map(|entry| entry.document.clone()));

                        let (status, body) = match doc {
                            Some(document) => {
                                let _ = ask_tx.send(document);
                                ("200 OK", r#"{"ok":true}"#)
                            }
                            None => ("404 Not Found", r#"{"ok":false}"#),
                        };

                        let response = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                        let _ = stream.shutdown().await;
                        return;
                    }

                    let key = path.trim_start_matches("/r/");
                    let html = pages
                        .read()
                        .ok()
                        .and_then(|map| map.get(key).map(|entry| entry.html.clone()));

                    let (status, body) = match html {
                        Some(content) => ("200 OK", content),
                        None => (
                            "404 Not Found",
                            "<html><body><h1>Article not found</h1></body></html>".to_string(),
                        ),
                    };

                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    let _ = stream.write_all(body.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });

        Ok(Self { port, pages })
    }

    pub fn publish_document(
        &self,
        doc: &ReaderDocument,
        theme: ReaderTheme,
        agent_label: Option<&str>,
        is_popup: bool,
    ) -> String {
        let mut hasher = DefaultHasher::new();
        doc.url.hash(&mut hasher);
        let key = format!("{:016x}", hasher.finish());

        let ask_endpoint = agent_label.map(|_| format!("http://127.0.0.1:{}/ask/{key}", self.port));
        let close_endpoint =
            is_popup.then(|| format!("http://127.0.0.1:{}/close/{key}", self.port));
        let html = render_reader_html_with_actions(
            doc,
            theme,
            ask_endpoint.as_deref(),
            agent_label,
            close_endpoint.as_deref(),
        );

        if let Ok(mut guard) = self.pages.write() {
            guard.insert(
                key.clone(),
                PublishedPage {
                    html,
                    document: doc.clone(),
                },
            );
        }

        format!("http://127.0.0.1:{}/r/{key}", self.port)
    }
}
