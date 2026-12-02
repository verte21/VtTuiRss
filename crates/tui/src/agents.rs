use std::path::{Path, PathBuf};
use std::process::Stdio;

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

pub async fn launch_agent_popup(
    agent: &DetectedAgent,
    title: &str,
    url: &str,
) -> Result<(), String> {
    let rex_bin = find_binary("rex", &["/opt/homebrew/bin/rex", "/usr/local/bin/rex"])
        .ok_or_else(|| "rex CLI not found on PATH".to_string())?;
    let session_id = std::env::var("REX_SESSION")
        .map_err(|_| "REX_SESSION not set — floating agent window requires Rex".to_string())?;

    let prompt = format!(
        "I am reading \"{}\" ({}). Open/read this page as context for my questions and reply in one short line when ready.",
        title.replace('"', "'"),
        url
    );

    let command = build_agent_command(agent, &prompt);
    let window_id = current_rex_window_id(&rex_bin, &session_id).await;
    let label = format!("AI: {}", agent.name);
    let path_prepend: Vec<String> = agent
        .binary
        .parent()
        .map(|p| vec![p.to_string_lossy().to_string()])
        .unwrap_or_default();

    let mut payload = serde_json::json!({
        "bounds": [0.46, 0.08, 0.50, 0.84],
        "focus": true,
        "layout": {
            "block": {
                "flavor": "com.superlogical.terminal.shell",
                "label": label,
                "options": {
                    "shell": "none",
                    "path_prepend": path_prepend,
                    "command": command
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
        .map_err(|err| format!("failed to launch agent window: {err}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("rex agent popup exited with {}", output.status)
        } else {
            stderr
        })
    }
}

fn build_agent_command(agent: &DetectedAgent, prompt: &str) -> Vec<String> {
    let bin = agent.binary.to_string_lossy().to_string();
    match agent.id {
        "agy" | "gemini" => vec![bin, "--prompt-interactive".to_string(), prompt.to_string()],
        "opencode" | "opencode2" => vec![bin, "--prompt".to_string(), prompt.to_string()],
        "claude" | "codex" => vec![bin, prompt.to_string()],
        "aider" => vec![bin, "--message".to_string(), prompt.to_string()],
        _ => vec![bin, prompt.to_string()],
    }
}

async fn current_rex_window_id(rex_bin: &Path, session_id: &str) -> Option<String> {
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
