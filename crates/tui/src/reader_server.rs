use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, RwLock};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone)]
pub struct LocalReaderServer {
    port: u16,
    pages: Arc<RwLock<HashMap<String, String>>>,
}

impl LocalReaderServer {
    pub async fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let pages: Arc<RwLock<HashMap<String, String>>> = Arc::new(RwLock::new(HashMap::new()));
        let pages_task = Arc::clone(&pages);

        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let pages = Arc::clone(&pages_task);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let path = request
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/");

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

    pub fn publish_html(&self, article_url: &str, html: String) -> String {
        let mut hasher = DefaultHasher::new();
        article_url.hash(&mut hasher);
        let key = format!("{:016x}", hasher.finish());

        if let Ok(mut guard) = self.pages.write() {
            guard.insert(key.clone(), html);
        }

        format!("http://127.0.0.1:{}/r/{key}", self.port)
    }
}
