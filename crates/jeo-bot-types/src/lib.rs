#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingLevel {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ThinkingLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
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
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "xhigh" => Ok(Self::Xhigh),
            "max" => Ok(Self::Max),
            other => Err(format!(
                "invalid thinking level '{other}' (expected: low, medium, high, xhigh, max)"
            )),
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
    #[serde(default)]
    pub access_mode: AccessMode,
    pub workspace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
            other => Err(format!(
                "invalid router profile '{other}' (expected: default, fast, coding, reasoning, cheap, local)"
            )),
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
            other => Err(format!(
                "invalid routing strategy '{other}' (expected: task_auto, priority, cost, local_first)"
            )),
        }
    }
}

const fn default_max_context_tokens() -> u32 {
    128_000
}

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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouterConfig {
    #[serde(default = "default_router_version")]
    pub version: u32,
    #[serde(default)]
    pub strategy: RoutingStrategy,
    #[serde(default)]
    pub default_profile: RouterProfile,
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
}
