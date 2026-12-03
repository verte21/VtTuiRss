use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedAgent {
    pub id: &'static str,
    pub name: &'static str,
    pub binary: PathBuf,
    pub description: &'static str,
}

struct AgentCandidate {
    id: &'static str,
    name: &'static str,
    binary_name: &'static str,
    extra_paths: &'static [&'static str],
    description: &'static str,
}

const CANDIDATES: &[AgentCandidate] = &[
    AgentCandidate {
        id: "agy",
        name: "Antigravity (agy)",
        binary_name: "agy",
        extra_paths: &["/opt/homebrew/bin/agy", "/usr/local/bin/agy"],
        description: "Google Antigravity interactive CLI agent",
    },
    AgentCandidate {
        id: "opencode",
        name: "OpenCode",
        binary_name: "opencode",
        extra_paths: &[".opencode/bin/opencode", ".local/bin/opencode"],
        description: "OpenCode interactive TUI agent",
    },
    AgentCandidate {
        id: "opencode2",
        name: "OpenCode 2",
        binary_name: "opencode2",
        extra_paths: &[".opencode/bin/opencode2", ".local/bin/opencode2"],
        description: "OpenCode 2 interactive CLI agent",
    },
    AgentCandidate {
        id: "claude",
        name: "Claude Code",
        binary_name: "claude",
        extra_paths: &[".local/bin/claude", "/opt/homebrew/bin/claude"],
        description: "Anthropic Claude Code CLI",
    },
    AgentCandidate {
        id: "codex",
        name: "Codex CLI",
        binary_name: "codex",
        extra_paths: &["/opt/homebrew/bin/codex", ".local/bin/codex"],
        description: "OpenAI Codex interactive CLI",
    },
    AgentCandidate {
        id: "gemini",
        name: "Gemini CLI",
        binary_name: "gemini",
        extra_paths: &["/opt/homebrew/bin/gemini", ".local/bin/gemini"],
        description: "Google Gemini interactive CLI",
    },
    AgentCandidate {
        id: "aider",
        name: "Aider",
        binary_name: "aider",
        extra_paths: &[".local/bin/aider", "/opt/homebrew/bin/aider"],
        description: "Aider terminal pair programmer",
    },
];

pub fn detect_installed_agents() -> Vec<DetectedAgent> {
    let mut found = Vec::new();
    for candidate in CANDIDATES {
        if let Some(binary) = find_binary(candidate.binary_name, candidate.extra_paths) {
            found.push(DetectedAgent {
                id: candidate.id,
                name: candidate.name,
                binary,
                description: candidate.description,
            });
        }
    }
    found
}

pub async fn open_agent_side_pane(
    agent: &DetectedAgent,
    url: &str,
    browser_block_in_current_tab: Option<String>,
    existing_agent_block: Option<String>,
) -> Result<String, String> {
    let rex_bin = find_binary("rex", &["/opt/homebrew/bin/rex", "/usr/local/bin/rex"])
        .ok_or_else(|| "rex CLI not found on PATH".to_string())?;
    let session_id = std::env::var("REX_SESSION")
        .map_err(|_| "REX_SESSION not set — docked agent pane requires Rex".to_string())?;

    let self_block = std::env::var("REX_BLOCK").ok();
    let active_focused = active_window_focused_block(&rex_bin, &session_id).await;

    let resolved_anchor = match (&active_focused, &self_block) {
        (Some(focused), Some(self_id)) if focused != self_id => Some(focused.clone()),
        _ => browser_block_in_current_tab.or(active_focused).or(self_block),
    };

    if let Some(existing_id) = existing_agent_block
        && same_window_as(&rex_bin, &session_id, &existing_id, resolved_anchor.as_deref()).await
    {
        focus_block(&rex_bin, &session_id, &existing_id).await;
        send_text_to_block(&rex_bin, &session_id, &existing_id, &format!("{url} ")).await?;
        return Ok(existing_id);
    }

    let label = format!("AI: {}", agent.id);
    let path_prepend: Vec<String> = agent
        .binary
        .parent()
        .map(|p| vec![p.to_string_lossy().to_string()])
        .unwrap_or_default();

    let mut payload = serde_json::json!({
        "direction": "vertical",
        "side": "after",
        "ratio": 0.68,
        "focus": true,
        "layout": {
            "block": {
                "flavor": "com.superlogical.terminal.shell",
                "label": label,
                "options": {
                    "shell": "none",
                    "path_prepend": path_prepend,
                    "command": [agent.binary.to_string_lossy().to_string()]
                }
            }
        }
    });

    if let Some(anchor) = resolved_anchor
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert("anchor_id".to_string(), serde_json::Value::String(anchor));
    }

    let payload_str = payload.to_string();
    let output = Command::new(&rex_bin)
        .args([
            "api",
            "call",
            "-s",
            &session_id,
            "session.new_split",
            &payload_str,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|err| format!("failed to split agent pane: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("rex new_split exited with {}", output.status)
        } else {
            stderr
        });
    }

    let block_id = serde_json::from_slice::<serde_json::Value>(&output.stdout)
        .ok()
        .and_then(|v| {
            v.pointer("/block_ids/0")
                .and_then(|id| id.as_str())
                .map(ToString::to_string)
        })
        .ok_or_else(|| "rex new_split did not return a block_id".to_string())?;

    let prefill = format!("{url} ");
    let rex_for_send = rex_bin.clone();
    let session_for_send = session_id.clone();
    let block_for_send = block_id.clone();
    tokio::spawn(async move {
        wait_for_agent_prompt(&rex_for_send, &session_for_send, &block_for_send).await;
        let _ = send_text_to_block(&rex_for_send, &session_for_send, &block_for_send, &prefill)
            .await;
    });

    Ok(block_id)
}

async fn wait_for_agent_prompt(rex_bin: &Path, session_id: &str, block_id: &str) {
    for _ in 0..28 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let output = Command::new(rex_bin)
            .args(["capture", "-s", session_id, "-b", block_id, "--trim"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .await;

        let Ok(out) = output else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let ready = text.lines().count() >= 3
            && (text.contains('>')
                || text.contains('❯')
                || text.contains("Ask")
                || text.contains("Type")
                || text.contains("mode")
                || text.contains("ctrl+"));
        if ready {
            tokio::time::sleep(Duration::from_millis(250)).await;
            return;
        }
    }
}

async fn send_text_to_block(
    rex_bin: &Path,
    session_id: &str,
    block_id: &str,
    text: &str,
) -> Result<(), String> {
    let output = Command::new(rex_bin)
        .args(["send", "-s", session_id, "-b", block_id, text])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|err| format!("failed to paste URL into agent pane: {err}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("rex send exited with {}", output.status)
        } else {
            stderr
        })
    }
}

async fn active_window_focused_block(rex_bin: &Path, session_id: &str) -> Option<String> {
    let output = Command::new(rex_bin)
        .args(["session", "inspect", session_id, "--json"])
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
    let active_win = parsed.get("active_window_id")?.as_str()?;
    parsed
        .get("windows")?
        .as_array()?
        .iter()
        .find(|w| w.get("window_id").and_then(|v| v.as_str()) == Some(active_win))
        .and_then(|w| w.get("focused_block_id"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
}

async fn block_window_id(rex_bin: &Path, session_id: &str, block_id: &str) -> Option<String> {
    let output = Command::new(rex_bin)
        .args(["block", "inspect", "-s", session_id, block_id, "--json"])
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

async fn same_window_as(
    rex_bin: &Path,
    session_id: &str,
    candidate_block: &str,
    anchor_block: Option<&str>,
) -> bool {
    let Some(cand_win) = block_window_id(rex_bin, session_id, candidate_block).await else {
        return false;
    };
    let Some(anchor_id) = anchor_block else {
        return true;
    };
    let Some(anchor_win) = block_window_id(rex_bin, session_id, anchor_id).await else {
        return false;
    };
    cand_win == anchor_win
}

async fn focus_block(rex_bin: &Path, session_id: &str, block_id: &str) {
    let payload = serde_json::json!({ "block_id": block_id }).to_string();
    let _ = Command::new(rex_bin)
        .args([
            "api",
            "call",
            "-s",
            session_id,
            "session.focus_block",
            &payload,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await;
}

fn find_binary(binary_name: &str, extra_paths: &[&str]) -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(binary_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let home = std::env::var("HOME").ok().map(PathBuf::from);
    for extra in extra_paths {
        let path = if extra.starts_with('/') {
            PathBuf::from(extra)
        } else if let Some(ref h) = home {
            h.join(extra)
        } else {
            continue;
        };
        if path.is_file() {
            return Some(path);
        }
    }

    None
}
