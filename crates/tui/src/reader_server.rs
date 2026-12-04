use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::timeout;
use vt_rss_core::domain::{ReaderDocument, ReaderTheme};
use vt_rss_core::reader::render_reader_html_with_close;

#[derive(Clone)]
pub struct LocalReaderServer {
    port: u16,
    pages: Arc<RwLock<HashMap<String, String>>>,
}

impl LocalReaderServer {
    pub async fn start(close_tx: UnboundedSender<String>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let pages: Arc<RwLock<HashMap<String, String>>> = Arc::new(RwLock::new(HashMap::new()));
        let pages_task = Arc::clone(&pages);

        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let pages = Arc::clone(&pages_task);
                let close_tx = close_tx.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 8192];
                    let Ok(Ok(n)) = timeout(Duration::from_secs(3), stream.read(&mut buf)).await
                    else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = request.lines().next().unwrap_or("").split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");

                    if method == "OPTIONS" {
                        let response = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(response.as_bytes()).await;
                        let _ = stream.shutdown().await;
                        return;
                    }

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

                    let key = path.trim_start_matches("/r/");
                    let html = pages
                        .read()
                        .ok()
                        .and_then(|map| map.get(key).cloned());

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
        is_popup: bool,
    ) -> String {
        let mut hasher = DefaultHasher::new();
        doc.url.hash(&mut hasher);
        let key = format!("{:016x}", hasher.finish());

        let close_endpoint =
            is_popup.then(|| format!("http://127.0.0.1:{}/close/{key}", self.port));
        let html = render_reader_html_with_close(doc, theme, close_endpoint.as_deref());

        if let Ok(mut guard) = self.pages.write() {
            guard.insert(key.clone(), html);
        }

        format!("http://127.0.0.1:{}/r/{key}", self.port)
    }
}
