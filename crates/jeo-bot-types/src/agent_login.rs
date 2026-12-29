#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;
use std::str::FromStr;

pub fn mask_email_in_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let is_token = |c: char| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-' | '@' | '*')
        };
        if !is_token(chars[i]) {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && is_token(chars[i]) {
            i += 1;
        }
        let tok: String = chars[start..i].iter().collect();
        if let Some((local, domain)) = tok.split_once('@') {
            if !domain.is_empty() && domain.contains('.') && !domain.contains('@') {
                let prefix = local
                    .chars()
                    .next()
                    .map(|c| format!("{c}***"))
                    .unwrap_or_else(|| "***".to_string());
                out.push_str(&prefix);
                out.push('@');
                out.push_str(domain);
                continue;
            }
        }
        out.push_str(&tok);
    }
    out
}

fn is_path_boundary_before(s: &str, start: usize) -> bool {
    if start == 0 {
        return true;
    }
    match s[..start].chars().next_back() {
        Some(c) => {
            c.is_whitespace() || matches!(c, '\'' | '"' | '`' | '(' | '[' | '{' | '=' | ',' | ';')
        }
        None => true,
    }
}

fn scan_unix_path_end(s: &str, after_marker: usize, allow_spaces_in_first_segment: bool) -> usize {
    let is_hard_delim = |c: char| matches!(c, '\'' | '"' | '`' | ')' | ']' | '}' | ',' | ';' | ':');
    let mut idx = after_marker;
    let mut seen_slash = false;
    while idx < s.len() {
        let ch = match s[idx..].chars().next() {
            Some(c) => c,
            None => break,
        };
        if is_hard_delim(ch) || (ch.is_whitespace() && ch != ' ') {
            break;
        }
        if ch == ' ' {
            if !allow_spaces_in_first_segment || seen_slash {
                break;
            }
            let next_start = idx + 1;
            let next_ch = s[next_start..].chars().next();
            if matches!(next_ch, None | Some('/')) || next_ch.is_some_and(char::is_whitespace) {
                break;
            }
            let max_end = s.len().min(next_start + 64);
            let mut look = next_start;
            let mut found_slash = false;
            while look < max_end {
                let Some(lc) = s[look..].chars().next() else {
                    break;
                };
                if is_hard_delim(lc) || (lc.is_whitespace() && lc != ' ') {
                    break;
                }
                if s[look..].starts_with(" /") || s[look..].starts_with("://") {
                    break;
                }
                if lc == '/' {
                    found_slash = true;
                    break;
                }
                look += lc.len_utf8();
            }
            if !found_slash {
                break;
            }
            idx += 1;
            continue;
        }
        if ch == '/' {
            seen_slash = true;
        }
        idx += ch.len_utf8();
    }
    while idx > after_marker && s[..idx].ends_with('.') {
        idx -= 1;
    }
    idx
}

pub fn scrub_host_paths(raw: &str) -> String {
    let mut out = raw.to_string();
    for marker in ["/Users/", "/home/"] {
        let mut cursor = 0usize;
        while let Some(rel) = out[cursor..].find(marker) {
            let start = cursor + rel;
            let after_marker = start + marker.len();
            let seg_end = out[after_marker..]
                .find(|c: char| {
                    c == '/'
                        || c.is_whitespace()
                        || matches!(c, '\'' | '"' | ')' | ']' | ',' | ';' | ':')
                })
                .map(|r| after_marker + r)
                .unwrap_or(out.len());
            if seg_end > after_marker {
                out.replace_range(start..seg_end, "~");
                cursor = start + 1;
            } else {
                cursor = after_marker;
            }
        }
    }
    for marker in ["/Volumes/", "/opt/"] {
        let mut cursor = 0usize;
        while let Some(rel) = out[cursor..].find(marker) {
            let start = cursor + rel;
            let after_marker = start + marker.len();
            if !is_path_boundary_before(&out, start) {
                cursor = after_marker;
                continue;
            }
            let seg_end = scan_unix_path_end(&out, after_marker, marker == "/Volumes/");
            if seg_end > after_marker {
                let slice = &out[start..seg_end];
                let base = Path::new(slice)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty());
                let replacement = match base {
                    Some(name) => format!(".../{name}"),
                    None => "[path]".to_string(),
                };
                out.replace_range(start..seg_end, &replacement);
                cursor = start + replacement.len();
            } else {
                cursor = after_marker;
            }
        }
    }
    out
}

pub fn sanitize_agent_text(raw: &str) -> String {
    scrub_host_paths(&mask_email_in_text(raw))
}

pub fn redact_workspace_display(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "[workspace]".to_string();
    }
    let home_relative = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
        .filter(|h| !h.trim().is_empty())
        .and_then(|h| {
            let h_clean = h.trim().trim_end_matches(['/', '\\']);
            if trimmed == h_clean {
                Some("~".to_string())
            } else {
                trimmed
                    .strip_prefix(h_clean)
                    .and_then(|r| r.strip_prefix('/').or_else(|| r.strip_prefix('\\')))
                    .map(|rest| format!("~/{rest}"))
            }
        });
    let candidate = home_relative.unwrap_or_else(|| trimmed.to_string());
    let cleaned = sanitize_agent_text(&candidate);
    let is_windows_abs = {
        let b = cleaned.as_bytes();
        b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/')
    };
    if cleaned.starts_with('/') || is_windows_abs {
        let base = Path::new(&cleaned)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty());
        match base {
            Some(name) => format!(".../{name}"),
            None => "[workspace]".to_string(),
        }
    } else {
        cleaned
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CliAgentKind {
    Agy,
    Claude,
    Codex,
    Jeo,
    Gemini,
    #[serde(rename = "opencode", alias = "open-code")]
    OpenCode,
    Pi,
    // Orca ACP coding/chat agents (Wave 2)
    Grok,
    Cursor,
    Copilot,
    Kimi,
    Kiro,
    Goose,
    Hermes,
    #[serde(rename = "qwen-code")]
    QwenCode,
    Cline,
    Droid,
    Devin,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForkMode {
    Native,
    SessionCopy,
    #[default]
    Unsupported,
}

impl ForkMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::SessionCopy => "session_copy",
            Self::Unsupported => "unsupported",
        }
    }
}

impl fmt::Display for ForkMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SteeringMode {
    MidTurn,
    Queued,
    #[default]
    Unsupported,
}

impl SteeringMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MidTurn => "mid_turn",
            Self::Queued => "queued",
            Self::Unsupported => "unsupported",
        }
    }
}

impl fmt::Display for SteeringMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionCapabilities {
    #[serde(default)]
    pub fork: ForkMode,
    #[serde(default)]
    pub rewind: bool,
    #[serde(default)]
    pub compact: bool,
    #[serde(default)]
    pub resume: bool,
    #[serde(default)]
    pub steering: SteeringMode,
    #[serde(default)]
    pub protocol: String,
}

impl CliAgentKind {
    pub const FIRST_CLASS: [Self; 4] = [Self::Agy, Self::Claude, Self::Codex, Self::Jeo];

    pub const CORE_SEVEN: [Self; 7] = [
        Self::Agy,
        Self::Claude,
        Self::Codex,
        Self::Jeo,
        Self::Gemini,
        Self::OpenCode,
        Self::Pi,
    ];

    pub const ACP_AGENTS: [Self; 11] = [
        Self::Grok,
        Self::Cursor,
        Self::Copilot,
        Self::Kimi,
        Self::Kiro,
        Self::Goose,
        Self::Hermes,
        Self::QwenCode,
        Self::Cline,
        Self::Droid,
        Self::Devin,
    ];

    pub const ALL: [Self; 18] = [
        Self::Agy,
        Self::Claude,
        Self::Codex,
        Self::Jeo,
        Self::Gemini,
        Self::OpenCode,
        Self::Pi,
        Self::Grok,
        Self::Cursor,
        Self::Copilot,
        Self::Kimi,
        Self::Kiro,
        Self::Goose,
        Self::Hermes,
        Self::QwenCode,
        Self::Cline,
        Self::Droid,
        Self::Devin,
    ];

    pub const AUTO_SWITCH: [Self; 6] = [
        Self::Claude,
        Self::Codex,
        Self::Agy,
        Self::OpenCode,
        Self::Devin,
        Self::Jeo,
    ];

    pub const fn is_acp(self) -> bool {
        matches!(
            self,
            Self::Grok
                | Self::Cursor
                | Self::Copilot
                | Self::Kimi
                | Self::Kiro
                | Self::Goose
                | Self::Hermes
                | Self::QwenCode
                | Self::Cline
                | Self::Droid
                | Self::Devin
        )
    }

    pub const fn supports_auto_switch(self) -> bool {
        matches!(
            self,
            Self::Claude | Self::Codex | Self::Agy | Self::OpenCode | Self::Devin | Self::Jeo
        )
    }

    pub const fn default_binary_name(self) -> &'static str {
        match self {
            Self::Cursor => "cursor-agent",
            Self::QwenCode => "qwen",
            _ => self.as_str(),
        }
    }

    pub fn session_capabilities(self) -> AgentSessionCapabilities {
        match self {
            Self::Claude => AgentSessionCapabilities {
                fork: ForkMode::Native,
                rewind: true,
                compact: true,
                resume: true,
                steering: SteeringMode::MidTurn,
                protocol: "cli-json".to_string(),
            },
            Self::Codex => AgentSessionCapabilities {
                fork: ForkMode::SessionCopy,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "cli-jsonl".to_string(),
            },
            Self::Agy => AgentSessionCapabilities {
                fork: ForkMode::SessionCopy,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "cli-json".to_string(),
            },
            Self::Jeo => AgentSessionCapabilities {
                fork: ForkMode::SessionCopy,
                rewind: true,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "cli-json".to_string(),
            },
            Self::Gemini => AgentSessionCapabilities {
                fork: ForkMode::SessionCopy,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Unsupported,
                protocol: "cli-json".to_string(),
            },
            Self::OpenCode => AgentSessionCapabilities {
                fork: ForkMode::Native,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "cli-ndjson".to_string(),
            },
            Self::Pi => AgentSessionCapabilities {
                fork: ForkMode::Unsupported,
                rewind: false,
                compact: false,
                resume: false,
                steering: SteeringMode::Unsupported,
                protocol: "cli-ndjson".to_string(),
            },
            Self::Grok => AgentSessionCapabilities {
                fork: ForkMode::Unsupported,
                rewind: false,
                compact: false,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "acp-jsonrpc-stdio".to_string(),
            },
            Self::Cursor => AgentSessionCapabilities {
                fork: ForkMode::SessionCopy,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "acp-jsonrpc-stdio".to_string(),
            },
            Self::Copilot => AgentSessionCapabilities {
                fork: ForkMode::Unsupported,
                rewind: false,
                compact: false,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "acp-jsonrpc-stdio".to_string(),
            },
            Self::Kimi => AgentSessionCapabilities {
                fork: ForkMode::Unsupported,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Unsupported,
                protocol: "acp-jsonrpc-stdio".to_string(),
            },
            Self::Kiro => AgentSessionCapabilities {
                fork: ForkMode::Unsupported,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "acp-jsonrpc-stdio".to_string(),
            },
            Self::Goose => AgentSessionCapabilities {
                fork: ForkMode::Native,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "acp-jsonrpc-stdio".to_string(),
            },
            Self::Hermes => AgentSessionCapabilities {
                fork: ForkMode::Unsupported,
                rewind: false,
                compact: false,
                resume: true,
                steering: SteeringMode::Unsupported,
                protocol: "acp-cli-flag".to_string(),
            },
            Self::QwenCode => AgentSessionCapabilities {
                fork: ForkMode::SessionCopy,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "acp-jsonrpc-stdio".to_string(),
            },
            Self::Cline => AgentSessionCapabilities {
                fork: ForkMode::Unsupported,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "acp-cli-flag".to_string(),
            },
            Self::Droid => AgentSessionCapabilities {
                fork: ForkMode::Unsupported,
                rewind: false,
                compact: false,
                resume: true,
                steering: SteeringMode::Queued,
                protocol: "acp-cli-flag".to_string(),
            },
            Self::Devin => AgentSessionCapabilities {
                fork: ForkMode::SessionCopy,
                rewind: false,
                compact: true,
                resume: true,
                steering: SteeringMode::MidTurn,
                protocol: "acp-jsonrpc-stdio".to_string(),
            },
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Jeo => "jeo",
            Self::Gemini => "gemini",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Grok => "grok",
            Self::Cursor => "cursor",
            Self::Copilot => "copilot",
            Self::Kimi => "kimi",
            Self::Kiro => "kiro",
            Self::Goose => "goose",
            Self::Hermes => "hermes",
            Self::QwenCode => "qwen-code",
            Self::Cline => "cline",
            Self::Droid => "droid",
            Self::Devin => "devin",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Agy => "Antigravity CLI",
            Self::Claude => "Claude Code CLI",
            Self::Codex => "OpenAI Codex CLI",
            Self::Jeo => "Jeo Code CLI",
            Self::Gemini => "Gemini CLI",
            Self::OpenCode => "OpenCode CLI",
            Self::Pi => "Pi CLI",
            Self::Grok => "Grok Build ACP",
            Self::Cursor => "Cursor Agent ACP",
            Self::Copilot => "GitHub Copilot ACP",
            Self::Kimi => "Kimi Code ACP",
            Self::Kiro => "Kiro CLI ACP",
            Self::Goose => "Goose ACP",
            Self::Hermes => "Hermes ACP",
            Self::QwenCode => "Qwen Code ACP",
            Self::Cline => "Cline ACP",
            Self::Droid => "Factory Droid ACP",
            Self::Devin => "Devin ACP",
        }
    }

    pub const fn provider_name(self) -> &'static str {
        match self {
            Self::Agy => "agy-cli",
            Self::Claude => "claude-cli",
            Self::Codex => "codex-cli",
            Self::Jeo => "jeo-cli",
            Self::Gemini => "gemini-cli",
            Self::OpenCode => "opencode-cli",
            Self::Pi => "pi-cli",
            Self::Grok => "grok-acp",
            Self::Cursor => "cursor-acp",
            Self::Copilot => "copilot-acp",
            Self::Kimi => "kimi-acp",
            Self::Kiro => "kiro-acp",
            Self::Goose => "goose-acp",
            Self::Hermes => "hermes-acp",
            Self::QwenCode => "qwen-code-acp",
            Self::Cline => "cline-acp",
            Self::Droid => "droid-acp",
            Self::Devin => "devin-acp",
        }
    }

    pub fn from_provider_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "agy-cli" => Some(Self::Agy),
            "claude-cli" => Some(Self::Claude),
            "codex-cli" => Some(Self::Codex),
            "jeo-cli" => Some(Self::Jeo),
            "gemini-cli" => Some(Self::Gemini),
            "opencode-cli" => Some(Self::OpenCode),
            "pi-cli" => Some(Self::Pi),
            "grok-acp" | "grok-cli" => Some(Self::Grok),
            "cursor-acp" | "cursor-cli" => Some(Self::Cursor),
            "copilot-acp" | "copilot-cli" => Some(Self::Copilot),
            "kimi-acp" | "kimi-cli" => Some(Self::Kimi),
            "kiro-acp" | "kiro-cli" => Some(Self::Kiro),
            "goose-acp" | "goose-cli" => Some(Self::Goose),
            "hermes-acp" | "hermes-cli" => Some(Self::Hermes),
            "qwen-code-acp" | "qwen-code-cli" | "qwen-acp" | "qwen-cli" => Some(Self::QwenCode),
            "cline-acp" | "cline-cli" => Some(Self::Cline),
            "droid-acp" | "droid-cli" => Some(Self::Droid),
            "devin-acp" | "devin-cli" => Some(Self::Devin),
            _ => None,
        }
    }

    pub const fn orca_agent_id(self) -> Option<&'static str> {
        match self {
            Self::Agy => Some("antigravity"),
            Self::Claude => Some("claude"),
            Self::Codex => Some("codex"),
            Self::OpenCode => Some("opencode"),
            Self::Devin => Some("devin"),
            _ => None,
        }
    }

    pub const fn supports_orca_add(self) -> bool {
        matches!(self, Self::Claude | Self::Codex | Self::OpenCode)
    }

    pub const fn login_hint(self) -> &'static str {
        match self {
            Self::Agy => "agy login",
            Self::Claude => "claude auth login",
            Self::Codex => "codex login",
            Self::Jeo => "jeo auth login",
            Self::Gemini => "gemini",
            Self::OpenCode => "opencode auth login",
            Self::Pi => "pi",
            Self::Grok => "grok login",
            Self::Cursor => "cursor-agent login",
            Self::Copilot => "copilot auth login",
            Self::Kimi => "kimi login",
            Self::Kiro => "kiro auth login",
            Self::Goose => "goose configure",
            Self::Hermes => "hermes login",
            Self::QwenCode => "qwen login",
            Self::Cline => "cline auth",
            Self::Droid => "droid login",
            Self::Devin => "devin login",
        }
    }
}

impl fmt::Display for CliAgentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CliAgentKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "agy" | "agy-cli" | "antigravity" => Ok(Self::Agy),
            "claude" | "claude-cli" | "claude-code" | "claude_cli" | "claude_code" => {
                Ok(Self::Claude)
            }
            "codex" | "codex-cli" | "codex_cli" => Ok(Self::Codex),
            "jeo" | "jeo-cli" | "jeo-code" | "jeo_cli" | "jeo_code" => Ok(Self::Jeo),
            "gemini" | "gemini-cli" | "gemini_cli" => Ok(Self::Gemini),
            "opencode" | "opencode-cli" | "opencode_cli" => Ok(Self::OpenCode),
            "pi" | "pi-cli" | "pi_cli" => Ok(Self::Pi),
            "grok" | "grok-acp" | "grok-cli" | "grok_acp" | "grok_cli" => Ok(Self::Grok),
            "cursor" | "cursor-agent" | "cursor-acp" | "cursor-cli" | "cursor_acp" => {
                Ok(Self::Cursor)
            }
            "copilot" | "copilot-acp" | "copilot-cli" | "github-copilot" => Ok(Self::Copilot),
            "kimi" | "kimi-acp" | "kimi-cli" | "kimi-code" => Ok(Self::Kimi),
            "kiro" | "kiro-acp" | "kiro-cli" => Ok(Self::Kiro),
            "goose" | "goose-acp" | "goose-cli" => Ok(Self::Goose),
            "hermes" | "hermes-acp" | "hermes-cli" => Ok(Self::Hermes),
            "qwen-code" | "qwen_code" | "qwen" | "qwen-code-acp" | "qwen-code-cli"
            | "qwen-acp" | "qwen-cli" => Ok(Self::QwenCode),
            "cline" | "cline-acp" | "cline-cli" => Ok(Self::Cline),
            "droid" | "droid-acp" | "droid-cli" | "factory-droid" => Ok(Self::Droid),
            "devin" | "devin-acp" | "devin-cli" => Ok(Self::Devin),
            _ => Err(
                "invalid agent (expected: agy, claude, codex, jeo, gemini, opencode, pi, grok, cursor, copilot, kimi, kiro, goose, hermes, qwen-code, cline, droid, devin)"
                    .to_string(),
            ),
        }
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum AgentRole {
    #[default]
    Chat,
    Coding,
}

impl AgentRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Coding => "coding",
        }
    }
}

impl fmt::Display for AgentRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AgentRole {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "chat" | "general" => Ok(Self::Chat),
            "coding" | "code" => Ok(Self::Coding),
            _ => Err("invalid agent role (expected: chat, coding)".to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthSource {
    OrcaAccount,
    CliSession,
    ApiKey,
    LocalDaemon,
    #[default]
    None,
}

impl AuthSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OrcaAccount => "orca_account",
            Self::CliSession => "cli_session",
            Self::ApiKey => "api_key",
            Self::LocalDaemon => "local_daemon",
            Self::None => "none",
        }
    }
}

impl fmt::Display for AuthSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSource {
    Discovered,
    #[default]
    Catalog,
}

impl ModelSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Catalog => "catalog",
        }
    }
}

impl fmt::Display for ModelSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModelInfo {
    pub agent: CliAgentKind,
    pub id: String,
    pub display_name: String,
    pub source: ModelSource,
    pub available: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<AgentRole>,
    #[serde(default)]
    pub supports_thinking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrcaAccountSummary {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<String>,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub selected: bool,
}

impl OrcaAccountSummary {
    pub fn sanitized(&self) -> Self {
        Self {
            id: if self.id.contains('@') {
                mask_email_in_text(&self.id)
            } else {
                sanitize_agent_text(&self.id)
            },
            email: self.email.as_deref().map(mask_email_in_text),
            label: self.label.as_deref().map(sanitize_agent_text),
            auth_method: self.auth_method.as_deref().map(sanitize_agent_text),
            active: self.active,
            selected: self.selected,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRotationTrace {
    pub agent: CliAgentKind,
    pub from_account: String,
    pub to_account: String,
    pub reason: String,
    pub cooldown_secs: u64,
    pub cooldown_until: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedAccountEntry {
    pub id: String,
    pub agent: CliAgentKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jeo_provider: Option<String>,
    #[serde(default)]
    pub active: bool,
    pub created_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verified_at_ms: Option<i64>,
    #[serde(default)]
    pub last_logged_in: bool,
    #[serde(default)]
    pub last_model_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_kind: Option<String>,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_switch_eligible: Option<bool>,
}

impl ManagedAccountEntry {
    pub fn is_auto_switch_eligible(&self) -> bool {
        self.auto_switch_eligible
            .unwrap_or_else(|| self.agent.supports_auto_switch())
    }

    pub fn sanitized(&self) -> Self {
        Self {
            id: if self.id.contains('@') {
                mask_email_in_text(&self.id)
            } else {
                sanitize_agent_text(&self.id)
            },
            agent: self.agent,
            label: sanitize_agent_text(&self.label),
            jeo_provider: self
                .jeo_provider
                .as_deref()
                .map(|p| p.trim().to_ascii_lowercase())
                .filter(|p| !p.is_empty()),
            active: self.active,
            created_at_ms: self.created_at_ms,
            last_verified_at_ms: self.last_verified_at_ms,
            last_logged_in: self.last_logged_in,
            last_model_count: self.last_model_count,
            cooldown_until: self.cooldown_until.clone(),
            last_error_kind: self.last_error_kind.as_deref().map(sanitize_agent_text),
            consecutive_failures: self.consecutive_failures,
            auto_switch_eligible: self.auto_switch_eligible,
        }
    }
}

const fn default_managed_accounts_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedAccountsFile {
    #[serde(default = "default_managed_accounts_version")]
    pub version: u32,
    #[serde(default)]
    pub accounts: Vec<ManagedAccountEntry>,
    #[serde(default)]
    pub updated_at: String,
}

impl Default for ManagedAccountsFile {
    fn default() -> Self {
        Self {
            version: default_managed_accounts_version(),
            accounts: Vec::new(),
            updated_at: String::new(),
        }
    }
}

impl ManagedAccountsFile {
    pub fn sanitized(&self) -> Self {
        Self {
            version: self.version,
            accounts: self.accounts.iter().map(|a| a.sanitized()).collect(),
            updated_at: self.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedAccountSummary {
    pub id: String,
    pub agent: CliAgentKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jeo_provider: Option<String>,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub logged_in: bool,
    #[serde(default)]
    pub model_count: usize,
    #[serde(default)]
    pub applies_to_direct_cli: bool,
    #[serde(default)]
    pub is_system: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_kind: Option<String>,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub auto_switch_eligible: bool,
    #[serde(default)]
    pub in_cooldown: bool,
}

impl ManagedAccountSummary {
    pub fn sanitized(&self) -> Self {
        Self {
            id: if self.id.contains('@') {
                mask_email_in_text(&self.id)
            } else {
                sanitize_agent_text(&self.id)
            },
            agent: self.agent,
            label: sanitize_agent_text(&self.label),
            jeo_provider: self
                .jeo_provider
                .as_deref()
                .map(|p| p.trim().to_ascii_lowercase())
                .filter(|p| !p.is_empty()),
            active: self.active,
            logged_in: self.logged_in,
            model_count: self.model_count,
            applies_to_direct_cli: self.applies_to_direct_cli,
            is_system: self.is_system,
            cooldown_until: self.cooldown_until.clone(),
            last_error_kind: self.last_error_kind.as_deref().map(sanitize_agent_text),
            consecutive_failures: self.consecutive_failures,
            auto_switch_eligible: self.auto_switch_eligible,
            in_cooldown: self.in_cooldown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAuthStatus {
    pub agent: CliAgentKind,
    pub display_name: String,
    pub installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub logged_in: bool,
    #[serde(default)]
    pub cli_session_logged_in: bool,
    pub auth_source: AuthSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(default)]
    pub models: Vec<AgentModelInfo>,
    #[serde(default)]
    pub orca_accounts: Vec<OrcaAccountSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orca_active_account: Option<String>,
    #[serde(default)]
    pub orca_selection_applies_to_direct_cli: bool,
    #[serde(default)]
    pub managed_accounts: Vec<ManagedAccountSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_managed_account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remediation: Option<String>,
    #[serde(default)]
    pub supports_chat: bool,
    #[serde(default)]
    pub supports_coding: bool,
    #[serde(default)]
    pub supports_model_discovery: bool,
    #[serde(default)]
    pub is_acp: bool,
    #[serde(default)]
    pub auto_switch_eligible: bool,
    #[serde(default)]
    pub capabilities: AgentSessionCapabilities,
}

impl AgentAuthStatus {
    pub fn sanitized(&self) -> Self {
        Self {
            agent: self.agent,
            display_name: sanitize_agent_text(&self.display_name),
            installed: self.installed,
            version: self.version.as_deref().map(sanitize_agent_text),
            logged_in: self.logged_in,
            cli_session_logged_in: self.cli_session_logged_in,
            auth_source: self.auth_source,
            auth_method: self.auth_method.as_deref().map(sanitize_agent_text),
            account_label: self.account_label.as_deref().map(sanitize_agent_text),
            default_model: self.default_model.clone(),
            models: self
                .models
                .iter()
                .map(|m| AgentModelInfo {
                    agent: m.agent,
                    id: m.id.clone(),
                    display_name: sanitize_agent_text(&m.display_name),
                    source: m.source,
                    available: m.available,
                    is_default: m.is_default,
                    roles: m.roles.clone(),
                    supports_thinking: m.supports_thinking,
                    locked_reason: m.locked_reason.as_deref().map(sanitize_agent_text),
                })
                .collect(),
            orca_accounts: self.orca_accounts.iter().map(|a| a.sanitized()).collect(),
            orca_active_account: self.orca_active_account.as_deref().map(sanitize_agent_text),
            orca_selection_applies_to_direct_cli: self.orca_selection_applies_to_direct_cli,
            managed_accounts: self
                .managed_accounts
                .iter()
                .map(|a| a.sanitized())
                .collect(),
            active_managed_account: self
                .active_managed_account
                .as_deref()
                .map(sanitize_agent_text),
            auth_note: self.auth_note.as_deref().map(sanitize_agent_text),
            remediation: self.remediation.as_deref().map(sanitize_agent_text),
            supports_chat: self.supports_chat,
            supports_coding: self.supports_coding,
            supports_model_discovery: self.supports_model_discovery,
            is_acp: self.is_acp,
            auto_switch_eligible: self.auto_switch_eligible,
            capabilities: self.capabilities.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRouterSnapshot {
    pub checked_at: String,
    pub orca_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orca_error: Option<String>,
    pub agents: Vec<AgentAuthStatus>,
    pub logged_in_agents: Vec<CliAgentKind>,
    pub total_available_models: usize,
}

impl LoginRouterSnapshot {
    pub fn sanitized(&self) -> Self {
        Self {
            checked_at: self.checked_at.clone(),
            orca_available: self.orca_available,
            orca_error: self.orca_error.as_deref().map(sanitize_agent_text),
            agents: self.agents.iter().map(|a| a.sanitized()).collect(),
            logged_in_agents: self.logged_in_agents.clone(),
            total_available_models: self.total_available_models,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodingExecutionPlan {
    pub agent: CliAgentKind,
    pub provider: String,
    pub model: String,
    pub workspace: String,
    pub role: AgentRole,
    pub thinking: crate::ThinkingLevel,
    pub command_preview: Vec<String>,
    pub requires_confirmation: bool,
}

pub fn jeo_available_providers(status: &AgentAuthStatus) -> Vec<String> {
    let mut out = Vec::new();
    for m in &status.models {
        if m.available {
            if let Some((prov, rest)) = m.id.trim().split_once('/') {
                let p = prov.trim().to_ascii_lowercase();
                if !p.is_empty() && !rest.trim().is_empty() && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    if out.is_empty() {
        if let Some(ref dm) = status.default_model {
            if let Some((prov, rest)) = dm.trim().split_once('/') {
                let p = prov.trim().to_ascii_lowercase();
                if !p.is_empty() && !rest.trim().is_empty() {
                    out.push(p);
                }
            }
        }
    }
    out
}

pub fn best_available_model(status: &AgentAuthStatus) -> Option<String> {
    status
        .default_model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .or_else(|| {
            status
                .models
                .iter()
                .find(|m| m.available)
                .map(|m| m.id.clone())
        })
}

/// Replace `configured_model` ONLY when proven incompatible with `status`:
/// - `configured_model` is empty/whitespace or `"default"`, OR
/// - for `jeo`, it carries an explicit `<provider>/...` prefix whose provider is absent
///   from the account's active/available providers.
///
/// For all non-`jeo` agents (`claude`, `codex`, `agy`, `gemini`, `opencode`, `pi`), any
/// non-empty user-chosen model is preserved verbatim even if absent from the static catalog.
/// Returns `Some((replacement, notice))` when a replacement is made.
pub fn reconcile_model_for_status(
    configured_model: &str,
    status: &AgentAuthStatus,
) -> Option<(String, String)> {
    if !status.logged_in {
        return None;
    }
    let trimmed = configured_model.trim();
    let empty_or_default = trimmed.is_empty() || trimmed == "default";
    let jeo_mismatch = if status.agent == CliAgentKind::Jeo {
        trimmed.split_once('/').and_then(|(prov, rest)| {
            let p = prov.trim().to_ascii_lowercase();
            if p.is_empty() || rest.trim().is_empty() {
                return None;
            }
            let active = jeo_available_providers(status);
            if !active.is_empty() && !active.iter().any(|a| a == &p) {
                Some((p, active))
            } else {
                None
            }
        })
    } else {
        None
    };
    if !empty_or_default && jeo_mismatch.is_none() {
        return None;
    }
    let replacement = best_available_model(status)?;
    if replacement == trimmed {
        return None;
    }
    let notice = if let Some((old_prov, active)) = jeo_mismatch {
        format!(
            "replaced incompatible jeo model '{}' (provider '{}' unavailable; active: {}) with '{}'",
            trimmed,
            old_prov,
            active.join(","),
            replacement
        )
    } else {
        format!(
            "set {} route model from '{}' to '{}'",
            status.agent.as_str(),
            if trimmed.is_empty() {
                "<empty>"
            } else {
                trimmed
            },
            replacement
        )
    };
    Some((replacement, notice))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodingRunResult {
    pub ok: bool,
    pub dry_run: bool,
    pub needs_confirm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<u64>,
    pub plan: CodingExecutionPlan,
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub fallback_used: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_sha256: Option<String>,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_rotation: Option<AccountRotationTrace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_session_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_execution_mode, BotConfig, ExecutionMode, RouterConfig};

    #[test]
    fn cli_agent_kind_parsing_and_provider_mapping() {
        for kind in CliAgentKind::ALL {
            assert_eq!(CliAgentKind::from_str(kind.as_str()).unwrap(), kind);
            assert_eq!(
                CliAgentKind::from_provider_name(kind.provider_name()),
                Some(kind)
            );
            assert_eq!(kind.to_string(), kind.as_str());
        }
        assert_eq!(CliAgentKind::Agy.orca_agent_id(), Some("antigravity"));
        assert_eq!(CliAgentKind::Claude.orca_agent_id(), Some("claude"));
        assert_eq!(CliAgentKind::Codex.orca_agent_id(), Some("codex"));
        assert_eq!(CliAgentKind::Jeo.orca_agent_id(), None);
        assert!(!CliAgentKind::Agy.supports_orca_add());
        assert!(CliAgentKind::Claude.supports_orca_add());
        assert!(CliAgentKind::Codex.supports_orca_add());

        let secret = format!("{}-{}-{}", "sk", "proj", "DO_NOT_ECHO_12345");
        let err = CliAgentKind::from_str(&secret).unwrap_err();
        assert!(!err.contains("DO_NOT_ECHO"));
    }

    #[test]
    fn execution_mode_agent_roundtrip_and_backward_compat() {
        let m1 = parse_execution_mode("agent:agy").unwrap();
        assert_eq!(m1, ExecutionMode::agent(CliAgentKind::Agy, None));
        assert_eq!(m1.to_string(), "agent:agy");

        let m2 = parse_execution_mode("agent:codex/gpt-5.3-codex").unwrap();
        assert_eq!(
            m2,
            ExecutionMode::agent(CliAgentKind::Codex, Some("gpt-5.3-codex".into()))
        );
        assert_eq!(m2.to_string(), "agent:codex/gpt-5.3-codex");
        assert!(parse_execution_mode("agent:").is_err());
        assert!(parse_execution_mode("agent:agy/-bad").is_err());

        // Legacy v1 router.json and BotConfig deserialize cleanly with None defaults.
        let legacy_router = r#"{"version":1,"strategy":"task_auto","default_profile":"default","routes":[{"provider":"openai","model":"gpt-4o-mini"}]}"#;
        let rc: RouterConfig = serde_json::from_str(legacy_router).unwrap();
        assert_eq!(rc.routes[0].agent, None);
        assert_eq!(rc.routes[0].role, None);
        assert_eq!(rc.routes[0].orca_account, None);
        assert_eq!(rc.routes[0].coding_workspace, None);

        let legacy_bot = r#"{"version":1,"slug":"old","name":"Old","workspace":"/tmp","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}"#;
        let bc: BotConfig = serde_json::from_str(legacy_bot).unwrap();
        assert_eq!(bc.agent, None);
        assert_eq!(bc.role, None);
        assert_eq!(bc.orca_account, None);
        assert_eq!(bc.coding_workspace, None);
    }

    #[test]
    fn privacy_helpers_mask_emails_scrub_paths_and_redact_workspace() {
        assert_eq!(
            mask_email_in_text("Signed in as alice@example.test (OAuth)"),
            "Signed in as a***@example.test (OAuth)"
        );
        assert_eq!(
            scrub_host_paths("err at /Users/someone/proj/a.rs and /home/dev/b.rs"),
            "err at ~/proj/a.rs and ~/b.rs"
        );
        let ext_scrubbed = scrub_host_paths(
            "mounted /Volumes/WorkSSD/repo/src/lib.rs and tool /opt/homebrew/bin/node.",
        );
        assert!(
            !ext_scrubbed.contains("/Volumes/") && !ext_scrubbed.contains("/opt/"),
            "{ext_scrubbed}"
        );
        assert_eq!(ext_scrubbed, "mounted .../lib.rs and tool .../node.");
        // R4-L4: path boundaries keep URLs and relative paths intact, and scrub spaces in /Volumes/<Name>/...
        assert_eq!(
            scrub_host_paths("https://ex.com/opt/docs/x.html"),
            "https://ex.com/opt/docs/x.html"
        );
        assert_eq!(scrub_host_paths("src/opt/mod.rs"), "src/opt/mod.rs");
        assert_eq!(scrub_host_paths("/opt/secret/file.rs"), ".../file.rs");
        assert_eq!(scrub_host_paths("/Volumes/My Disk/secret/f.rs"), ".../f.rs");
        assert_eq!(
            scrub_host_paths("open /Volumes/Disk and /tmp/a"),
            "open .../Disk and /tmp/a"
        );
        let ws = redact_workspace_display("/private/tmp/jeo-bot-xyz/my-repo");
        assert!(!ws.starts_with('/'), "unexpected raw abs path: {ws}");
        assert!(ws.contains("my-repo"), "{ws}");
        assert_eq!(redact_workspace_display(""), "[workspace]");

        let snap = LoginRouterSnapshot {
            checked_at: "2026-01-01T00:00:00Z".into(),
            orca_available: true,
            orca_error: Some("failed at /Users/someone/orca".into()),
            agents: vec![AgentAuthStatus {
                agent: CliAgentKind::Claude,
                display_name: "Claude Code CLI".into(),
                installed: true,
                version: Some("2.1".into()),
                logged_in: true,
                cli_session_logged_in: true,
                auth_source: AuthSource::CliSession,
                auth_method: Some("oauth".into()),
                account_label: Some("alice@example.test".into()),
                default_model: Some("sonnet".into()),
                models: vec![],
                orca_accounts: vec![OrcaAccountSummary {
                    id: "alice@example.test".into(),
                    email: Some("alice@example.test".into()),
                    label: Some("Work alice@example.test".into()),
                    auth_method: Some("oauth".into()),
                    active: true,
                    selected: true,
                }],
                orca_active_account: Some("alice@example.test".into()),
                orca_selection_applies_to_direct_cli: false,
                managed_accounts: vec![],
                active_managed_account: None,
                auth_note: Some("see /Users/someone/note".into()),
                remediation: None,
                supports_chat: true,
                supports_coding: true,
                supports_model_discovery: false,
                is_acp: false,
                auto_switch_eligible: true,
                capabilities: CliAgentKind::Claude.session_capabilities(),
            }],
            logged_in_agents: vec![CliAgentKind::Claude],
            total_available_models: 0,
        };
        let clean = snap.sanitized();
        let json_s = serde_json::to_string(&clean).unwrap();
        assert!(!json_s.contains("alice@example.test"), "{json_s}");
        assert!(!json_s.contains("/Users/someone"), "{json_s}");
        assert!(json_s.contains("a***@example.test"), "{json_s}");
    }

    #[test]
    fn wave2_s_h1_opencode_wave1_serde_backward_compat() {
        for raw in ["\"opencode\"", "\"open-code\""] {
            let parsed: CliAgentKind = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, CliAgentKind::OpenCode);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), "\"opencode\"");
        }
        // Wave 1 core 7 serialize identically.
        let core_wire: Vec<String> = CliAgentKind::CORE_SEVEN
            .iter()
            .map(|k| serde_json::to_string(k).unwrap())
            .collect();
        assert_eq!(
            core_wire,
            vec![
                "\"agy\"",
                "\"claude\"",
                "\"codex\"",
                "\"jeo\"",
                "\"gemini\"",
                "\"opencode\"",
                "\"pi\"",
            ]
        );
        // Wave 1 accounts.json with "opencode" loads cleanly and re-emits "opencode".
        let accts_raw = r#"{"version":1,"accounts":[{"id":"oc1","agent":"opencode","label":"oc","active":true,"created_at_ms":1}],"updated_at":""}"#;
        let accts: ManagedAccountsFile = serde_json::from_str(accts_raw).unwrap();
        assert_eq!(accts.accounts[0].agent, CliAgentKind::OpenCode);
        assert!(serde_json::to_string(&accts)
            .unwrap()
            .contains("\"agent\":\"opencode\""));
    }
}
