use std::path::PathBuf;
use std::process::Stdio;

use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct TerminalBrowser {
    binary: PathBuf,
}

impl TerminalBrowser {
    pub fn detect() -> Option<Self> {
        if let Some(found) = find_in_path("terminal-browser") {
            return Some(Self { binary: found });
        }

        if let Ok(home) = std::env::var("HOME") {
            let local_bin = PathBuf::from(home).join(".local/bin/terminal-browser");
            if local_bin.is_file() {
                return Some(Self { binary: local_bin });
            }
        }

        None
    }

    pub async fn open_url(&self, url: &str) -> Result<(), String> {
        if let Some(browser_key) = self.current_tab_browser_key().await {
            let escaped_url = serde_json::to_string(url)
                .map_err(|err| format!("failed to encode URL: {err}"))?;
            let script = format!("window.location.href = {escaped_url}");
            let navigated = self
                .run_silent(&["action", "--browser", &browser_key, "--", "eval", &script])
                .await
                .is_ok();
            if navigated {
                let _ = self
                    .run_silent(&["action", "--browser", &browser_key, "done"])
                    .await;
                return Ok(());
            }
        }

        self.run_silent(&["open", url, "--split", "right", "--size", "0.65"])
            .await
    }

    async fn current_tab_browser_key(&self) -> Option<String> {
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
                    .unwrap_or(true)
            })
            .or_else(|| browsers.first())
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
