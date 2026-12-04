use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use tokio::process::Command;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenTarget {
    Split,
    NewBrowserTab,
    FloatingPopup,
    NewRexWindow,
}

impl OpenTarget {
    pub fn label(self) -> &'static str {
        match self {
            OpenTarget::Split => "split",
            OpenTarget::NewBrowserTab => "new tab",
            OpenTarget::FloatingPopup => "popup",
            OpenTarget::NewRexWindow => "new window",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TerminalBrowser {
    binary: PathBuf,
    active_key: Arc<Mutex<Option<String>>>,
}

impl TerminalBrowser {
    pub fn detect() -> Option<Self> {
        let binary = find_in_path("terminal-browser").or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|home| PathBuf::from(home).join(".local/bin/terminal-browser"))
                .filter(|p| p.is_file())
        })?;

        Some(Self {
            binary,
            active_key: Arc::new(Mutex::new(None)),
        })
    }

    pub async fn open_url(
        &self,
        url: &str,
        target: OpenTarget,
        title: &str,
    ) -> Result<Option<String>, String> {
        match target {
            OpenTarget::Split => {
                self.open_in_split_reuse(url).await?;
                Ok(None)
            }
            OpenTarget::NewBrowserTab => {
                self.open_in_new_browser_tab(url).await?;
                Ok(None)
            }
            OpenTarget::FloatingPopup => self.open_in_rex_popup(url, title).await,
            OpenTarget::NewRexWindow => {
                self.open_in_rex_window(url, title).await?;
                Ok(None)
            }
        }
    }

    pub async fn close_rex_layer(layer_id: &str) -> Result<(), String> {
        let Some(rex_bin) = find_in_path("rex") else {
            return Ok(());
        };
        let Ok(session_id) = std::env::var("REX_SESSION") else {
            return Ok(());
        };

        let close_payload = serde_json::json!({ "layer_id": layer_id }).to_string();
        let _ = Command::new(&rex_bin)
            .args([
                "api",
                "call",
                "-s",
                &session_id,
                "session.close_layer",
                &close_payload,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .await;

        if let Ok(block_id) = std::env::var("REX_BLOCK") {
            let focus_payload = serde_json::json!({ "block_id": block_id }).to_string();
            let _ = Command::new(&rex_bin)
                .args([
                    "api",
                    "call",
                    "-s",
                    &session_id,
                    "session.focus_block",
                    &focus_payload,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .await;
        }

        Ok(())
    }

    pub async fn reload_current_tab_if_open(&self, url: &str) -> Result<bool, String> {
        if let Some(known_key) = self.active_key.lock().await.clone()
            && self.navigate_existing_tab(&known_key, url).await.is_ok()
        {
            return Ok(true);
        }

        let Some(browser_key) = self.discover_current_tab_browser_key().await else {
            return Ok(false);
        };
        *self.active_key.lock().await = Some(browser_key.clone());
        self.navigate_existing_tab(&browser_key, url).await?;
        Ok(true)
    }

    async fn open_in_split_reuse(&self, url: &str) -> Result<(), String> {
        if let Some(known_key) = self.active_key.lock().await.clone() {
            if self.navigate_existing_tab(&known_key, url).await.is_ok() {
                return Ok(());
            }
            *self.active_key.lock().await = None;
        }

        if let Some(browser_key) = self.discover_current_tab_browser_key().await
            && self.navigate_existing_tab(&browser_key, url).await.is_ok()
        {
            *self.active_key.lock().await = Some(browser_key);
            return Ok(());
        }

        self.run_silent(&["open", url, "--split", "right", "--size", "0.65"])
            .await?;

        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(450)).await;
            if let Some(key) = this.discover_current_tab_browser_key().await {
                *this.active_key.lock().await = Some(key);
            }
        });
        Ok(())
    }

    async fn open_in_new_browser_tab(&self, url: &str) -> Result<(), String> {
        if let Some(known_key) = self.active_key.lock().await.clone() {
            if self
                .run_silent(&["new-tab", "--browser", &known_key, url])
                .await
                .is_ok()
            {
                return Ok(());
            }
            *self.active_key.lock().await = None;
        }

        if let Some(browser_key) = self.discover_current_tab_browser_key().await {
            *self.active_key.lock().await = Some(browser_key.clone());
            return self
                .run_silent(&["new-tab", "--browser", &browser_key, url])
                .await;
        }

        self.run_silent(&["open", url, "--split", "right", "--size", "0.65"])
            .await
    }

    async fn open_in_rex_popup(&self, url: &str, title: &str) -> Result<Option<String>, String> {
        let Some(rex_bin) = find_in_path("rex") else {
            self.open_in_split_reuse(url).await?;
            return Ok(None);
        };
        let Ok(session_id) = std::env::var("REX_SESSION") else {
            self.open_in_split_reuse(url).await?;
            return Ok(None);
        };

        let window_id = self.current_rex_window_id(&rex_bin, &session_id).await;
        let label = sanitize_label(title);
        let mut payload = serde_json::json!({
            "bounds": [0.06, 0.05, 0.88, 0.90],
            "focus": true,
            "layout": {
                "block": {
                    "flavor": "com.superlogical.terminal.shell",
                    "label": label,
                    "options": {
                        "shell": "none",
                        "command": [
                            self.binary.to_string_lossy().to_string(),
                            "open",
                            "--no-merge",
                            url
                        ]
                    }
                }
            }
        });

        if let Some(wid) = window_id
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert("window_id".to_string(), serde_json::Value::String(wid));
        }

        let payload_str = payload.to_string();
        let output = Command::new(&rex_bin)
            .args([
                "api",
                "call",
                "-s",
                &session_id,
                "session.new_layer",
                &payload_str,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|err| format!("failed to spawn rex popup: {err}"))?;

        if output.status.success() {
            let layer_id = serde_json::from_slice::<serde_json::Value>(&output.stdout)
                .ok()
                .and_then(|v| {
                    v.get("layer_id")
                        .and_then(|id| id.as_str())
                        .map(ToString::to_string)
                });
            Ok(layer_id)
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                format!("rex popup exited with {}", output.status)
            } else {
                stderr
            })
        }
    }

    async fn open_in_rex_window(&self, url: &str, title: &str) -> Result<(), String> {
        let Some(rex_bin) = find_in_path("rex") else {
            return self.open_in_new_browser_tab(url).await;
        };
        let Ok(session_id) = std::env::var("REX_SESSION") else {
            return self.open_in_new_browser_tab(url).await;
        };

        let label = sanitize_label(title);
        let output = Command::new(&rex_bin)
            .args([
                "window",
                "new",
                "-s",
                &session_id,
                "--shell",
                "none",
                &label,
                "--",
                &self.binary.to_string_lossy(),
                "open",
                "--no-merge",
                url,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|err| format!("failed to spawn rex window: {err}"))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                format!("rex window new exited with {}", output.status)
            } else {
                stderr
            })
        }
    }

    async fn current_rex_window_id(&self, rex_bin: &PathBuf, session_id: &str) -> Option<String> {
        let block_id = std::env::var("REX_BLOCK").ok()?;
        let output = Command::new(rex_bin)
            .args(["block", "inspect", "-s", session_id, &block_id, "--json"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .await
            .ok()?;

        if !output.status.success() {
            return None;
        }
        let parsed = serde_json::from_slice::<serde_json::Value>(&output.stdout).ok()?;
        parsed
            .pointer("/block/window_id")
            .and_then(|v| v.as_str())
            .map(ToString::to_string)
    }

    async fn navigate_existing_tab(&self, browser_key: &str, url: &str) -> Result<(), String> {
        let escaped_url =
            serde_json::to_string(url).map_err(|err| format!("failed to encode URL: {err}"))?;
        let script = format!("window.location.href = {escaped_url}");
        self.run_silent(&["action", "--browser", browser_key, "--", "eval", &script])
            .await?;

        let bin = self.binary.clone();
        let key = browser_key.to_string();
        tokio::spawn(async move {
            let _ = Command::new(bin)
                .args(["action", "--browser", &key, "done"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        });
        Ok(())
    }

    async fn discover_current_tab_browser_key(&self) -> Option<String> {
        let output = Command::new(&self.binary)
            .args(["ls", "--json"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .await
            .ok()?;

        if !output.status.success() {
            return None;
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let json_start = stdout.find('{')?;
        let parsed = serde_json::from_str::<serde_json::Value>(&stdout[json_start..]).ok()?;
        let browsers = parsed.get("browsers")?.as_array()?;

        browsers
            .iter()
            .find(|b| {
                b.get("inCurrentTab")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            })
            .and_then(|b| b.get("key"))
            .and_then(|v| v.as_str())
            .map(ToString::to_string)
    }

    async fn run_silent(&self, args: &[&str]) -> Result<(), String> {
        let output = Command::new(&self.binary)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|err| format!("failed to spawn terminal-browser: {err}"))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                format!("terminal-browser exited with {}", output.status)
            } else {
                stderr
            })
        }
    }
}

fn sanitize_label(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        "Reader".to_string()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn find_in_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
