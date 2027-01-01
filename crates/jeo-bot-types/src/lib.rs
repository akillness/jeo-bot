#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

pub mod agent_login;
pub use agent_login::*;
pub mod credentials;
pub use credentials::*;
mod http_call;
pub use http_call::http_call;
pub mod jev;
pub use jev::*;
pub mod request_origin;
pub use request_origin::RequestOrigin;
pub mod safety;
pub use safety::*;
pub mod team;
pub use team::*;

/// What a bot may do, least first.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum AccessMode {
    #[default]
    Readonly,
    WorktreeWrite,
    Full,
}

impl AccessMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Readonly => "readonly",
            Self::WorktreeWrite => "worktree-write",
            Self::Full => "full",
        }
    }
}

impl fmt::Display for AccessMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AccessMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "readonly" | "read-only" => Ok(Self::Readonly),
            "worktree-write" | "worktree_write" => Ok(Self::WorktreeWrite),
            "full" => Ok(Self::Full),
            other => Err(format!(
                "invalid access mode '{other}' (expected: readonly, worktree-write, full)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingLevel {
    #[default]
    Auto,
    Off,
    Low,
    Medium,
    High,
    #[serde(alias = "xhigh")]
    Max,
}

impl ThinkingLevel {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Off,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::Max,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => "max",
        }
    }
}

impl fmt::Display for ThinkingLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ThinkingLevel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "off" => Ok(Self::Off),
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "max" => Ok(Self::Max),
            _ => Err("invalid thinking level (expected: auto, off, low, medium, high, max)".into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotConfig {
    pub version: u32,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// One of `BOT_AVATAR_IDS`; `None` lets the UI draw initials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(default)]
    pub access_mode: AccessMode,
    pub workspace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<CliAgentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<AgentRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orca_account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coding_workspace: Option<String>,
    #[serde(
        default,
        alias = "thinking_level",
        skip_serializing_if = "Option::is_none"
    )]
    pub thinking: Option<ThinkingLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools_allow: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_allow: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_dirs: Option<Vec<String>>,
    #[serde(default)]
    pub allow_mcp_in_readonly: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl BotConfig {
    /// This bot with the settings that the owner said yes to: `then` is the bot as it was when
    /// the card was made. Whatever was changed since does not count, except that rights that
    /// were taken away stay away.
    pub fn as_confirmed(&self, then: &Self) -> Self {
        // No list allows everything.
        let both = |now: &Option<Vec<String>>, then: &Option<Vec<String>>| match (now, then) {
            (Some(now), Some(then)) => {
                let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
                let listed = now.iter().filter(|t| then.iter().any(|o| same(t, o)));
                Some(listed.cloned().collect())
            }
            _ => now.as_ref().or(then.as_ref()).cloned(),
        };
        Self {
            access_mode: self.access_mode.min(then.access_mode),
            tools_allow: both(&self.tools_allow, &then.tools_allow),
            skills_allow: both(&self.skills_allow, &then.skills_allow),
            allow_mcp_in_readonly: self.allow_mcp_in_readonly && then.allow_mcp_in_readonly,
            paused: self.paused,
            ..then.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomState {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
    pub stopped_through_seq: u64,
    pub max_hops: u32,
    pub max_turns: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomMessage {
    pub sequence: u64,
    pub room_id: String,
    pub sender: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_human_seq: Option<u64>,
    pub hop: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffStatus {
    Queued,
    Running,
    Done,
    Quiet,
    Capped,
    CancelledByStop,
    DeadMail,
}

impl HandoffStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Quiet => "quiet",
            Self::Capped => "capped",
            Self::CancelledByStop => "cancelled_by_stop",
            Self::DeadMail => "dead_mail",
        }
    }
}

impl fmt::Display for HandoffStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for HandoffStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "done" => Ok(Self::Done),
            "quiet" => Ok(Self::Quiet),
            "capped" => Ok(Self::Capped),
            "cancelled_by_stop" => Ok(Self::CancelledByStop),
            "dead_mail" => Ok(Self::DeadMail),
            other => Err(format!("invalid handoff status '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomHandoff {
    pub id: String,
    pub room_id: String,
    pub source_seq: u64,
    pub to_bot: String,
    pub root_human_seq: u64,
    pub hop: u32,
    pub status: HandoffStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleKind {
    Cron,
    Interval,
    Once,
}

impl ScheduleKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cron => "cron",
            Self::Interval => "interval",
            Self::Once => "once",
        }
    }
}

impl FromStr for ScheduleKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cron" => Ok(Self::Cron),
            "interval" => Ok(Self::Interval),
            "once" => Ok(Self::Once),
            other => Err(format!(
                "invalid schedule kind '{other}' (expected: cron, interval, once)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryMode {
    Always,
    #[default]
    OnChange,
    OnError,
    Silent,
    Discord,
    Slack,
}

impl DeliveryMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::OnChange => "on_change",
            Self::OnError => "on_error",
            Self::Silent => "silent",
            Self::Discord => "discord",
            Self::Slack => "slack",
        }
    }
}

impl FromStr for DeliveryMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "always" => Ok(Self::Always),
            "on_change" | "on-change" => Ok(Self::OnChange),
            "on_error" | "on-error" => Ok(Self::OnError),
            "silent" => Ok(Self::Silent),
            "discord" => Ok(Self::Discord),
            "slack" => Ok(Self::Slack),
            other => Err(format!(
                "invalid delivery mode '{other}' (expected: always, on_change, on_error, silent, discord, slack)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleRule {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub schedule_kind: ScheduleKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cron_expr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub once_at: Option<String>,
    pub prompt: String,
    pub delivery_mode: DeliveryMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_target: Option<String>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_reason: Option<String>,
    pub consecutive_failures: u32,
    pub max_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_output_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_due_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleRun {
    pub id: String,
    pub rule_id: String,
    pub slug: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_hash: Option<String>,
    pub delivered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub matched_due_at: String,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router_trace: Option<RouterExecutionTrace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: u64,
    pub category: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    pub detail: serde_json::Value,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptBudgetStats {
    pub estimated_full_tokens: usize,
    pub estimated_injected_tokens: usize,
    pub estimated_tokens_saved: usize,
    pub savings_percent: u8,
    pub skills_total: usize,
    pub skills_selected: usize,
    pub toon_skills_used: usize,
    pub core_memory_lines: usize,
    #[serde(default)]
    pub kg_hits: usize,
    pub recall_hits: usize,
    pub room_messages_omitted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStats {
    pub bot_slug: String,
    pub core_lines: usize,
    pub core_chars: usize,
    pub core_estimated_tokens: usize,
    pub recall_entries: usize,
    pub recall_estimated_tokens: usize,
    pub archival_files: Vec<String>,
    pub archival_lines: usize,
    pub archival_bytes: u64,
    pub tombstone_count: usize,
    pub core_line_cap: usize,
    pub core_budget_chars: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCompactResult {
    pub bot_slug: String,
    pub kept_core_lines: usize,
    pub archived_lines: usize,
    pub indexed_recall_entries: usize,
    pub skipped_forgotten: usize,
    pub archive_path: String,
    pub tombstone_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub id: String,
    pub bot_slug: String,
    pub source: String,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub normalized_key: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CuaRiskTier {
    Safe = 0,
    Elevated = 1,
    Blocked = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuaRiskDecision {
    pub allowed: bool,
    pub tier: CuaRiskTier,
    #[serde(default)]
    pub needs_confirm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "lowercase")]
pub enum McpServerConfig {
    Stdio {
        #[serde(default = "default_true")]
        enabled: bool,
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env_refs: BTreeMap<String, String>,
        #[serde(default)]
        secret_refs: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tools_allow: Option<Vec<String>>,
    },
    Http {
        #[serde(default = "default_true")]
        enabled: bool,
        url: String,
        #[serde(default)]
        header_secret_refs: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tools_allow: Option<Vec<String>>,
    },
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolsFile {
    pub version: u32,
    #[serde(default)]
    pub servers: BTreeMap<String, McpServerConfig>,
}

impl Default for McpToolsFile {
    fn default() -> Self {
        Self {
            version: 1,
            servers: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrchBackendKind {
    #[default]
    Auto,
    Tmux,
    Headless,
}

impl OrchBackendKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Tmux => "tmux",
            Self::Headless => "headless",
        }
    }
}

impl fmt::Display for OrchBackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for OrchBackendKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "tmux" => Ok(Self::Tmux),
            "headless" => Ok(Self::Headless),
            other => Err(format!(
                "invalid orch backend '{other}' (expected: auto, tmux, headless)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelKind {
    Discord,
    Slack,
}

impl ChannelKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discord => "discord",
            Self::Slack => "slack",
        }
    }
}

impl fmt::Display for ChannelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ChannelKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "discord" => Ok(Self::Discord),
            "slack" => Ok(Self::Slack),
            other => Err(format!(
                "invalid channel kind '{other}' (expected: discord, slack)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelConfig {
    pub name: String,
    pub kind: ChannelKind,
    pub bot_slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_secret_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub allowed_channels: Vec<String>,
    #[serde(default)]
    pub allowed_users: Vec<String>,
    #[serde(default = "default_true")]
    pub require_mention: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelEnvStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_env_set: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env_set: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_secret_env_set: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key_env_set: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSummary {
    pub channel: ChannelConfig,
    pub env_status: ChannelEnvStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSendResult {
    pub channel: String,
    pub kind: ChannelKind,
    pub dry_run: bool,
    pub transport: String,
    pub chunks_sent: usize,
    pub redacted_lines: usize,
    pub scrubbed_urls: usize,
    #[serde(default)]
    pub payloads: Vec<serde_json::Value>,
    #[serde(default)]
    pub message_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelInboundEvent {
    pub channel_name: String,
    pub kind: ChannelKind,
    pub event_id: String,
    pub external_channel_id: String,
    pub author_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    pub is_bot: bool,
    pub mentioned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelListenReport {
    pub channel: String,
    pub kind: ChannelKind,
    pub polls: usize,
    pub messages_seen: usize,
    pub messages_processed: usize,
    pub messages_skipped: usize,
    pub replies_sent: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    pub dry_run: bool,
    #[serde(default)]
    pub poll_errors: usize,
    /// The channel was polled for the first time: older messages only marked where to start
    /// and got no answer.
    #[serde(default)]
    pub first_poll: bool,
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum RouterProfile {
    #[default]
    Default,
    Fast,
    Coding,
    Reasoning,
    Cheap,
    Local,
}

impl RouterProfile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Fast => "fast",
            Self::Coding => "coding",
            Self::Reasoning => "reasoning",
            Self::Cheap => "cheap",
            Self::Local => "local",
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Fast,
        Self::Coding,
        Self::Reasoning,
        Self::Cheap,
        Self::Local,
    ];
}

impl fmt::Display for RouterProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RouterProfile {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "default" | "auto" | "balanced" => Ok(Self::Default),
            "fast" => Ok(Self::Fast),
            "coding" | "code" => Ok(Self::Coding),
            "reasoning" | "reason" | "deep" => Ok(Self::Reasoning),
            "cheap" | "budget" | "economy" => Ok(Self::Cheap),
            "local" => Ok(Self::Local),
            _ => Err(
                "invalid router profile (expected: default, fast, coding, reasoning, cheap, local)"
                    .into(),
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskKind {
    Fast,
    Balanced,
    Coding,
    Reasoning,
}

impl TaskKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::Coding => "coding",
            Self::Reasoning => "reasoning",
        }
    }
}

impl fmt::Display for TaskKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TaskKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "fast" => Ok(Self::Fast),
            "balanced" => Ok(Self::Balanced),
            "coding" | "code" => Ok(Self::Coding),
            "reasoning" | "reason" => Ok(Self::Reasoning),
            other => Err(format!(
                "invalid task kind '{other}' (expected: fast, balanced, coding, reasoning)"
            )),
        }
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum CostTier {
    Free = 0,
    Low = 1,
    #[default]
    Medium = 2,
    High = 3,
}

impl CostTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

impl fmt::Display for CostTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CostTier {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "free" => Ok(Self::Free),
            "low" => Ok(Self::Low),
            "medium" | "med" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            other => Err(format!(
                "invalid cost tier '{other}' (expected: free, low, medium, high)"
            )),
        }
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum RoutingStrategy {
    #[default]
    TaskAuto,
    Priority,
    Cost,
    LocalFirst,
}

impl RoutingStrategy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TaskAuto => "task_auto",
            Self::Priority => "priority",
            Self::Cost => "cost",
            Self::LocalFirst => "local_first",
        }
    }
}

impl fmt::Display for RoutingStrategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RoutingStrategy {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "task_auto" | "task-auto" => Ok(Self::TaskAuto),
            "priority" => Ok(Self::Priority),
            "cost" => Ok(Self::Cost),
            "local_first" | "local-first" => Ok(Self::LocalFirst),
            _ => Err(
                "invalid routing strategy (expected: task_auto, priority, cost, local_first)"
                    .into(),
            ),
        }
    }
}

const fn default_max_context_tokens() -> u32 {
    128_000
}

/// The priority of the route that the owner chose as the default. Up to this number a route is asked
/// first by every strategy, when a message has no purpose of its own.
pub const DEFAULT_CHOICE_PRIORITY: u32 = 1;

const fn default_route_priority() -> u32 {
    100
}

const fn default_route_cooldown_secs() -> u64 {
    60
}

const fn default_router_version() -> u32 {
    1
}

const fn default_max_fallback_hops() -> u32 {
    5
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderRouteEntry {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default)]
    pub cost_tier: CostTier,
    #[serde(default = "default_max_context_tokens")]
    pub max_context_tokens: u32,
    #[serde(default = "default_route_priority")]
    pub priority: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_route_cooldown_secs")]
    pub cooldown_secs: u64,
    #[serde(default)]
    pub profiles: Vec<RouterProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<CliAgentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<AgentRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orca_account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coding_workspace: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterConfig {
    #[serde(default = "default_router_version")]
    pub version: u32,
    #[serde(default)]
    pub strategy: RoutingStrategy,
    #[serde(default)]
    pub default_profile: RouterProfile,
    #[serde(default)]
    pub default_thinking: ThinkingLevel,
    #[serde(default = "default_max_fallback_hops")]
    pub max_fallback_hops: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_timeout_secs: Option<u64>,
    #[serde(default)]
    pub routes: Vec<ProviderRouteEntry>,
    #[serde(default)]
    pub updated_at: String,
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            version: default_router_version(),
            strategy: RoutingStrategy::TaskAuto,
            default_profile: RouterProfile::Default,
            default_thinking: ThinkingLevel::Auto,
            max_fallback_hops: default_max_fallback_hops(),
            default_timeout_secs: None,
            routes: Vec::new(),
            updated_at: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteCandidateInfo {
    pub provider: String,
    pub model: String,
    pub priority: u32,
    pub cost_tier: CostTier,
    pub max_context_tokens: u32,
    pub available: bool,
    pub in_cooldown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteDecision {
    pub strategy: RoutingStrategy,
    pub profile: RouterProfile,
    pub task_kind: TaskKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_model: Option<String>,
    pub reason: String,
    #[serde(default)]
    pub candidates: Vec<RouteCandidateInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterAttemptRecord {
    pub provider: String,
    pub model: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterExecutionTrace {
    pub selected_provider: String,
    pub selected_model: String,
    pub profile: RouterProfile,
    pub task_kind: TaskKind,
    pub strategy: RoutingStrategy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_thinking: Option<ThinkingLevel>,
    pub fallback_attempts: usize,
    pub fallback_used: bool,
    pub latency_ms: u64,
    #[serde(default)]
    pub attempts: Vec<RouterAttemptRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterHealthRow {
    pub provider: String,
    pub model: String,
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_latency_ms: Option<u64>,
    pub total_requests: u64,
    pub total_fallbacks: u64,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterAuditRow {
    pub id: u64,
    pub created_at: String,
    pub profile: String,
    pub selected_provider: String,
    pub selected_model: String,
    pub fallback_count: u32,
    pub status: String,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
}

/// Explicit execution mode separating Smart Router profiles from pinned provider/model pairs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExecutionMode {
    Auto,
    Router {
        profile: RouterProfile,
    },
    Pinned {
        provider: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    Agent {
        agent: CliAgentKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
}

impl ExecutionMode {
    pub fn router(profile: RouterProfile) -> Self {
        Self::Router { profile }
    }

    pub fn pinned(provider: impl Into<String>, model: Option<String>) -> Self {
        Self::Pinned {
            provider: provider.into(),
            model: model.and_then(|m| {
                let t = m.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }),
        }
    }

    pub fn agent(agent: CliAgentKind, model: Option<String>) -> Self {
        Self::Agent {
            agent,
            model: model.and_then(|m| {
                let t = m.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }),
        }
    }

    pub fn display_compact(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for ExecutionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("auto"),
            Self::Router { profile } => write!(f, "router:{profile}"),
            Self::Pinned { provider, model } => match model.as_deref() {
                Some(m) if !m.trim().is_empty() => write!(f, "pinned:{provider}/{m}"),
                _ => write!(f, "pinned:{provider}"),
            },
            Self::Agent { agent, model } => match model.as_deref() {
                Some(m) if !m.trim().is_empty() => write!(f, "agent:{agent}/{m}"),
                _ => write!(f, "agent:{agent}"),
            },
        }
    }
}

fn strip_ascii_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

fn is_safe_mode_provider(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_safe_mode_model(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
}

fn normalize_router_provider_alias(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "router" | "smart-router" | "auto"
    )
}

/// Parse `"router"`, `"router:<profile>"`, `"pinned:<provider>/<model>"`, `"pinned:<provider>"`,
/// or `"<provider>/<model>"`, enforcing Item 60 N1 invariants (router cannot pin a model).
pub fn parse_execution_mode(raw: &str) -> Result<ExecutionMode, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("execution mode cannot be empty".into());
    }
    if trimmed.eq_ignore_ascii_case("router")
        || trimmed.eq_ignore_ascii_case("smart-router")
        || trimmed.eq_ignore_ascii_case("auto")
    {
        return Ok(ExecutionMode::Router {
            profile: RouterProfile::Default,
        });
    }
    if let Some(rest) = strip_ascii_prefix_ignore_case(trimmed, "router:") {
        let prof_str = rest.trim();
        if prof_str.is_empty() {
            return Err("router profile cannot be empty (expected router:<profile>)".into());
        }
        let profile = RouterProfile::from_str(prof_str).map_err(|_| {
            "invalid router profile (expected: default, fast, coding, reasoning, cheap, local)"
                .to_string()
        })?;
        return Ok(ExecutionMode::Router { profile });
    }
    if let Some(rest) = strip_ascii_prefix_ignore_case(trimmed, "agent:") {
        let inner = rest.trim();
        if inner.is_empty() {
            return Err("agent mode requires <kind> or <kind>/<model>".into());
        }
        if let Some((agent_raw, model_raw)) = inner.split_once('/') {
            let agent = CliAgentKind::from_str(agent_raw.trim())?;
            let model = model_raw.trim();
            if model.is_empty() || !is_safe_mode_model(model) {
                return Err("invalid model identifier in agent mode".into());
            }
            return Ok(ExecutionMode::Agent {
                agent,
                model: Some(model.to_string()),
            });
        }
        let agent = CliAgentKind::from_str(inner)?;
        return Ok(ExecutionMode::Agent { agent, model: None });
    }
    if let Some(rest) = strip_ascii_prefix_ignore_case(trimmed, "pinned:") {
        let inner = rest.trim();
        if inner.is_empty() {
            return Err("pinned mode requires <provider> or <provider>/<model>".into());
        }
        if let Some((prov_raw, model_raw)) = inner.split_once('/') {
            let prov = prov_raw.trim().to_ascii_lowercase();
            let model = model_raw.trim();
            if normalize_router_provider_alias(&prov) {
                return Err("router mode cannot pin a model; use router:<profile> instead".into());
            }
            if !is_safe_mode_provider(&prov) {
                return Err("invalid provider identifier in pinned mode".into());
            }
            if model.is_empty() || !is_safe_mode_model(model) {
                return Err("invalid model identifier in pinned mode".into());
            }
            return Ok(ExecutionMode::Pinned {
                provider: prov,
                model: Some(model.to_string()),
            });
        }
        let prov = inner.to_ascii_lowercase();
        if normalize_router_provider_alias(&prov) {
            return Err("use router:<profile> instead of pinned:router".into());
        }
        if !is_safe_mode_provider(&prov) {
            return Err("invalid provider identifier in pinned mode".into());
        }
        return Ok(ExecutionMode::Pinned {
            provider: prov,
            model: None,
        });
    }
    if let Some((prov_raw, model_raw)) = trimmed.split_once('/') {
        let prov = prov_raw.trim().to_ascii_lowercase();
        let model = model_raw.trim();
        if normalize_router_provider_alias(&prov) {
            return Err("router mode cannot pin a model; use router:<profile> instead".into());
        }
        if !is_safe_mode_provider(&prov) {
            return Err("invalid provider identifier in execution mode".into());
        }
        if model.is_empty() || !is_safe_mode_model(model) {
            return Err("invalid model identifier in execution mode".into());
        }
        return Ok(ExecutionMode::Pinned {
            provider: prov,
            model: Some(model.to_string()),
        });
    }
    Err(
        "invalid execution mode (expected router[:<profile>], pinned:<provider>[/<model>], or <provider>/<model>)"
            .into(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Queued,
    Running,
    NeedsConfirm,
    Done,
    Failed,
    Cancelled,
}

impl TaskState {
    pub const ALL: [Self; 6] = [
        Self::Queued,
        Self::Running,
        Self::NeedsConfirm,
        Self::Done,
        Self::Failed,
        Self::Cancelled,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::NeedsConfirm => "needs_confirm",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub const fn short_pill(self) -> &'static str {
        match self {
            Self::Queued => "QUEUE",
            Self::Running => "RUN",
            Self::NeedsConfirm => "CONFIRM",
            Self::Done => "DONE",
            Self::Failed => "FAIL",
            Self::Cancelled => "CANC",
        }
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

impl fmt::Display for TaskState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TaskState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "needs_confirm" | "needs-confirm" | "confirm" => Ok(Self::NeedsConfirm),
            "done" => Ok(Self::Done),
            "failed" | "fail" => Ok(Self::Failed),
            "cancelled" | "canceled" | "canc" => Ok(Self::Cancelled),
            _ => Err(
                "invalid task state (expected: queued, running, needs_confirm, done, failed, cancelled)"
                    .into(),
            ),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskExecutionOptions {
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// Upper bound for the whole answer, over all fallbacks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_config_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mock_replies: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<CliAgentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<AgentRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_override: Option<String>,
    #[serde(default)]
    pub confirm_owner: bool,
    /// Who wrote the prompt, kept so that a run started from the database keeps the no-tool
    /// rule for untrusted origins. `None` means the local owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<RequestOrigin>,
    /// The last team run before this message, in a chat without a session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_run: Option<String>,
    /// Set by the store when the task belongs to a team run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<DelegationProvenance>,
    /// What `confirm_question` says, for a page that asks in another language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<ConfirmCard>,
    /// The bot as it was when the card was made; see `BotConfig::as_confirmed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_bot: Option<Box<BotConfig>>,
    /// The conversation before the prompt holds text of people in a Slack or Discord channel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_channel_text: bool,
}

impl TaskExecutionOptions {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// A person in a channel wrote the prompt.
    pub fn is_from_channel(&self) -> bool {
        self.origin == Some(RequestOrigin::Channel)
    }

    /// A person in a channel wrote some of what the agent gets.
    pub fn has_channel_text(&self) -> bool {
        self.is_from_channel() || self.after_channel_text
    }
}

/// The facts on a confirmation card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmCard {
    pub kind: ConfirmKind,
    /// One line about the task.
    pub title: String,
    /// The words that made JeoBts ask, on a card of the kind `risky`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risky: Option<String>,
    /// Coding only: `None` is the coding agent that is signed in when the task starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Coding only: `None` is the default model of the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Coding only: where files change, shortened like in the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Text of people in a Slack or Discord channel is part of the prompt, or of the
    /// conversation before it.
    #[serde(default)]
    pub from_channel: bool,
    /// The bots whose answers are part of the text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from_bots: Vec<String>,
    /// The question ends with the whole prompt.
    #[serde(default)]
    pub shows_prompt: bool,
}

/// Why a confirmation card asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmKind {
    /// The bot may change files.
    Coding,
    /// The owner wants to be asked first.
    #[default]
    Run,
    /// The request names something that is hard to undo.
    Risky,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    Direct,
    Room,
    Discord,
    Slack,
}

impl SessionKind {
    pub const ALL: [Self; 4] = [Self::Direct, Self::Room, Self::Discord, Self::Slack];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Room => "room",
            Self::Discord => "discord",
            Self::Slack => "slack",
        }
    }
}

impl fmt::Display for SessionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SessionKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "direct" => Ok(Self::Direct),
            "room" => Ok(Self::Room),
            "discord" => Ok(Self::Discord),
            "slack" => Ok(Self::Slack),
            _ => Err("invalid session kind (expected: direct, room, discord, slack)".into()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    #[default]
    Active,
    Paused,
    Archived,
}

impl SessionStatus {
    pub const ALL: [Self; 3] = [Self::Active, Self::Paused, Self::Archived];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Archived => "archived",
        }
    }
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SessionStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "active" => Ok(Self::Active),
            "paused" => Ok(Self::Paused),
            "archived" => Ok(Self::Archived),
            _ => Err("invalid session status (expected: active, paused, archived)".into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSessionRecord {
    pub id: String,
    pub title: String,
    pub kind: SessionKind,
    pub status: SessionStatus,
    pub bot_slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<ThinkingLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_task_id: Option<u64>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelListenerSnapshot {
    pub channel_name: String,
    pub running: bool,
    pub interval_secs: u64,
    pub dry_run: bool,
    pub polls: usize,
    pub fetched: usize,
    pub dispatched: usize,
    pub replied: usize,
    pub poll_errors: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_poll_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: u64,
    pub bot_slug: String,
    pub title: String,
    pub prompt: String,
    pub state: TaskState,
    pub mode: String,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default, skip_serializing_if = "TaskExecutionOptions::is_default")]
    pub execution_options: TaskExecutionOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub requested_thinking: ThinkingLevel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_thinking: Option<ThinkingLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_note: Option<String>,
    #[serde(default)]
    pub stage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_summary: Option<String>,
    #[serde(default)]
    pub fallback_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_question: Option<String>,
    #[serde(default)]
    pub confirm_options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_choice_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_choice_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_task_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskEventRecord {
    pub id: u64,
    pub task_id: u64,
    pub event_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_json: Option<serde_json::Value>,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCounts {
    pub queued: u32,
    pub running: u32,
    pub needs_confirm: u32,
    pub done: u32,
    pub failed: u32,
    pub cancelled: u32,
}

impl TaskCounts {
    pub fn total(self) -> u32 {
        self.queued
            .saturating_add(self.running)
            .saturating_add(self.needs_confirm)
            .saturating_add(self.done)
            .saturating_add(self.failed)
            .saturating_add(self.cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TaskProgressSignal {
    Stage {
        stage: String,
        message: String,
    },
    RouteSelected {
        provider: String,
        model: String,
        profile: String,
        effective_thinking: ThinkingLevel,
    },
    Fallback {
        from_provider: String,
        from_model: String,
        to_provider: String,
        to_model: String,
        hop: u32,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TaskActivityEvent {
    Submitted(TaskRecord),
    Updated(TaskRecord),
    Event(TaskEventRecord),
    NeedsConfirm(TaskRecord),
    Completed(TaskRecord),
    Failed(TaskRecord),
    Cancelled(TaskRecord),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_level_roundtrip_and_non_echo_error() {
        for lvl in ThinkingLevel::ALL {
            let parsed = ThinkingLevel::from_str(lvl.as_str()).expect("valid level");
            assert_eq!(parsed, lvl);
            assert_eq!(parsed.to_string(), lvl.as_str());
            let json = serde_json::to_string(&lvl).expect("serialize");
            let back: ThinkingLevel = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back, lvl);
        }
        assert_eq!(ThinkingLevel::default(), ThinkingLevel::Auto);
        let secret = "sk-ant-api03-SUPERSECRETVALUE123456";
        let err = ThinkingLevel::from_str(secret).expect_err("must fail");
        assert!(!err.contains("SUPERSECRETVALUE"));
        assert!(ThinkingLevel::from_str("xhigh").is_err());
    }

    #[test]
    fn router_config_deserializes_legacy_without_default_thinking() {
        let legacy =
            r#"{"version":1,"strategy":"task_auto","default_profile":"default","routes":[]}"#;
        let cfg: RouterConfig = serde_json::from_str(legacy).expect("legacy router config");
        assert_eq!(cfg.default_thinking, ThinkingLevel::Auto);
    }

    #[test]
    fn a_confirmed_bot_keeps_its_settings_and_loses_rights_only() {
        let bot = |access: &str, more: serde_json::Value| -> BotConfig {
            let mut bot = serde_json::json!({
                "version": 1, "slug": "ops", "name": "Ops", "access_mode": access,
                "workspace": "/ws", "created_at": "", "updated_at": "",
            });
            for (key, value) in more.as_object().unwrap() {
                bot[key] = value.clone();
            }
            serde_json::from_value(bot).unwrap()
        };
        let then = bot(
            "worktree-write",
            serde_json::json!({
                "agent": "claude", "model": "sonnet", "role": "coding",
                "managed_account": "work", "tools_allow": ["coding-agent", "web"],
            }),
        );
        let raised = bot(
            "full",
            serde_json::json!({
                "agent": "codex", "workspace": "/other", "allow_mcp_in_readonly": true,
                "managed_account": "home", "paused": true,
            }),
        );
        let paused = BotConfig {
            paused: true,
            ..then.clone()
        };
        assert_eq!(raised.as_confirmed(&then), paused);

        let lowered = bot(
            "readonly",
            serde_json::json!({ "tools_allow": ["Web", "shell"] }),
        );
        let runs = lowered.as_confirmed(&then);
        assert_eq!(runs.access_mode, AccessMode::Readonly);
        assert_eq!(runs.tools_allow, Some(vec!["Web".to_string()]));
        assert_eq!(runs.agent, Some(CliAgentKind::Claude));
        // A list that is new takes rights away; a list that is gone gives none back.
        assert_eq!(then.as_confirmed(&raised).tools_allow, then.tools_allow);
    }

    #[test]
    fn bot_config_accepts_thinking_and_thinking_level_alias() {
        let json_alias = r#"{
            "version": 1,
            "slug": "sec",
            "name": "Secretary",
            "workspace": "/tmp",
            "thinking_level": "high",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z"
        }"#;
        let bot: BotConfig = serde_json::from_str(json_alias).expect("alias parse");
        assert_eq!(bot.thinking, Some(ThinkingLevel::High));
        let serialized = serde_json::to_string(&bot).expect("serialize");
        assert!(serialized.contains("\"thinking\":\"high\""));
    }

    #[test]
    fn execution_mode_parse_display_and_n1_rejection() {
        let r = parse_execution_mode("router").expect("router");
        assert_eq!(r.to_string(), "router:default");
        let rc = parse_execution_mode("router:coding").expect("router:coding");
        assert_eq!(rc.to_string(), "router:coding");
        let p = parse_execution_mode("pinned:anthropic/claude-sonnet-4-20250514").expect("pinned");
        assert_eq!(p.to_string(), "pinned:anthropic/claude-sonnet-4-20250514");
        let p2 = parse_execution_mode("openai/gpt-4o-mini").expect("short pinned");
        assert_eq!(p2.to_string(), "pinned:openai/gpt-4o-mini");
        let p3 = parse_execution_mode("pinned:ollama").expect("pinned no model");
        assert_eq!(p3.to_string(), "pinned:ollama");
        assert!(matches!(
            p3,
            ExecutionMode::Pinned {
                ref provider,
                model: None
            } if provider == "ollama"
        ));

        // UTF-8 safe prefix checks must never panic on multi-byte characters.
        assert!(parse_execution_mode("한국어모델").is_err());
        assert!(parse_execution_mode("한글/모델").is_err());
        assert!(parse_execution_mode("pinned:한글").is_err());
        assert!(parse_execution_mode("pinned:").is_err());
        assert!(parse_execution_mode("router:").is_err());
        assert!(parse_execution_mode("가나다라마바사아자차").is_err());

        assert!(parse_execution_mode("router/gpt-4o").is_err());
        assert!(parse_execution_mode("pinned:router/gpt-4o").is_err());
        assert!(parse_execution_mode("pinned:router").is_err());
        let bad = "sk-ant-api03-SECRETTOKEN1234567890";
        let err = parse_execution_mode(bad).expect_err("must reject");
        assert!(!err.contains("SECRETTOKEN"));
    }

    #[test]
    fn thinking_level_serde_accepts_legacy_xhigh_alias() {
        let lvl: ThinkingLevel = serde_json::from_str("\"xhigh\"").expect("xhigh alias");
        assert_eq!(lvl, ThinkingLevel::Max);
        let legacy_bot = r#"{
            "version": 1,
            "slug": "legacy",
            "name": "Legacy",
            "workspace": "/tmp",
            "thinking": "xhigh",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z"
        }"#;
        let bot: BotConfig = serde_json::from_str(legacy_bot).expect("legacy bot xhigh");
        assert_eq!(bot.thinking, Some(ThinkingLevel::Max));
    }

    #[test]
    fn task_state_roundtrip_and_pills() {
        for state in TaskState::ALL {
            assert_eq!(TaskState::from_str(state.as_str()).expect("parse"), state);
            assert!(!state.short_pill().is_empty());
            let json = serde_json::to_string(&state).expect("ser");
            let back: TaskState = serde_json::from_str(&json).expect("de");
            assert_eq!(back, state);
        }
        assert!(TaskState::Done.is_terminal());
        assert!(TaskState::Failed.is_terminal());
        assert!(TaskState::Cancelled.is_terminal());
        assert!(!TaskState::Queued.is_terminal());
        assert!(!TaskState::Running.is_terminal());
        assert!(!TaskState::NeedsConfirm.is_terminal());
    }
}
