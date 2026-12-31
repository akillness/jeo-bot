use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

// =====================================================================
// Deliverable 1: Standalone Multi-Plane Connectors, Identity Split & Leave-Thread
// =====================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectorKind {
    Github,
    Slack,
    Discord,
    Telegram,
    Linear,
    Google,
    Canva,
    Composio,
    Webhook,
}

impl ConnectorKind {
    pub const ALL: [Self; 9] = [
        Self::Github,
        Self::Slack,
        Self::Discord,
        Self::Telegram,
        Self::Linear,
        Self::Google,
        Self::Canva,
        Self::Composio,
        Self::Webhook,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Slack => "slack",
            Self::Discord => "discord",
            Self::Telegram => "telegram",
            Self::Linear => "linear",
            Self::Google => "google",
            Self::Canva => "canva",
            Self::Composio => "composio",
            Self::Webhook => "webhook",
        }
    }

    pub const fn skill_name(self) -> &'static str {
        match self {
            Self::Github => "connector-github",
            Self::Slack => "connector-slack",
            Self::Discord => "connector-discord",
            Self::Telegram => "connector-telegram",
            Self::Linear => "connector-linear",
            Self::Google => "connector-google",
            Self::Canva => "connector-canva",
            Self::Composio => "connector-composio",
            Self::Webhook => "connector-webhook",
        }
    }
}

impl fmt::Display for ConnectorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ConnectorKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "github" | "gh" => Ok(Self::Github),
            "slack" => Ok(Self::Slack),
            "discord" => Ok(Self::Discord),
            "telegram" | "tg" => Ok(Self::Telegram),
            "linear" => Ok(Self::Linear),
            "google" | "workspace" | "google-workspace" => Ok(Self::Google),
            "canva" => Ok(Self::Canva),
            "composio" => Ok(Self::Composio),
            "webhook" | "webhooks" => Ok(Self::Webhook),
            other => Err(format!(
                "invalid connector kind '{other}' (expected: github, slack, discord, telegram, linear, google, canva, composio, webhook)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhoCanAskPolicy {
    pub owner_id: String,
    #[serde(default)]
    pub bot_members: Vec<String>,
    #[serde(default)]
    pub allowed_role_ids: Vec<String>,
    #[serde(default)]
    pub shared_account_ids: Vec<String>,
}

impl Default for WhoCanAskPolicy {
    fn default() -> Self {
        Self {
            owner_id: "owner".to_string(),
            bot_members: Vec::new(),
            allowed_role_ids: Vec::new(),
            shared_account_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskAuthDecision {
    AllowOwner,
    AllowMember,
    AllowRole,
    AllowSharedAccount,
    DeclineReadOnlyContext,
}

impl AskAuthDecision {
    pub const fn is_allowed(self) -> bool {
        !matches!(self, Self::DeclineReadOnlyContext)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorBinding {
    pub id: String,
    pub bot_slug: String,
    pub kind: ConnectorKind,
    pub workspace_id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
    #[serde(default)]
    pub auth_mode: String,
    #[serde(default)]
    pub members: Vec<String>,
    #[serde(default)]
    pub allowed_role_ids: Vec<String>,
    #[serde(default)]
    pub google_enabled: bool,
    #[serde(default)]
    pub mentions_known: bool,
    #[serde(default)]
    pub skill_bound: bool,
    #[serde(default)]
    pub config_json: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalConversationLink {
    pub source: String,
    pub external_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub bot_slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leave_line: Option<String>,
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub mentions_known: bool,
    #[serde(default)]
    pub consecutive_bot_turns: u32,
    pub seen_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxStatus {
    Pending,
    Sending,
    Delivered,
    Quarantined,
    Failed,
}

impl OutboxStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Sending => "sending",
            Self::Delivered => "delivered",
            Self::Quarantined => "quarantined",
            Self::Failed => "failed",
        }
    }
}

impl FromStr for OutboxStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pending" | "queued" => Ok(Self::Pending),
            "sending" => Ok(Self::Sending),
            "delivered" => Ok(Self::Delivered),
            "quarantined" => Ok(Self::Quarantined),
            "failed" => Ok(Self::Failed),
            other => Err(format!("invalid outbox status '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorReplyOutboxItem {
    pub id: String,
    pub source: String,
    pub external_id: String,
    pub bot_slug: String,
    pub payload_json: String,
    pub status: OutboxStatus,
    pub attempts: u32,
    pub max_attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_http_status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub next_retry_at: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaveThreadMessageOrigin {
    AskedInThread,
    OwnerLocal,
    AutomationRun,
    AgentMail,
    AnotherBot,
    Unidentifiable,
    MemorySource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaveThreadMessageRecord {
    pub origin: LeaveThreadMessageOrigin,
    #[serde(default)]
    pub leave_eligible: bool,
    #[serde(default)]
    pub sender_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaveThreadTurnRecord {
    pub turn_id: String,
    pub running: bool,
    pub source: String,
    pub external_id: String,
    pub messages: Vec<LeaveThreadMessageRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaveThreadVerdict {
    Allowed,
    RefusedStale,
    RefusedMixed,
    RefusedMentionsUnknown,
}

impl LeaveThreadVerdict {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Allowed => "ok",
            Self::RefusedStale => "leave_refused_stale",
            Self::RefusedMixed => "leave_refused_mixed",
            Self::RefusedMentionsUnknown => "leave_refused_mentions_unknown",
        }
    }
}

// =====================================================================
// Deliverable 2: Universal Signed Webhook Engine & Rattle webhook_ledger_fsm
// =====================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebhookAdapter {
    Standard,
    Github,
    Sentry,
    Linear,
    Pagerduty,
    Stripe,
}

impl WebhookAdapter {
    pub const ALL: [Self; 6] = [
        Self::Standard,
        Self::Github,
        Self::Sentry,
        Self::Linear,
        Self::Pagerduty,
        Self::Stripe,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Github => "github",
            Self::Sentry => "sentry",
            Self::Linear => "linear",
            Self::Pagerduty => "pagerduty",
            Self::Stripe => "stripe",
        }
    }
}

impl fmt::Display for WebhookAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WebhookAdapter {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "standard" | "standard-webhooks" => Ok(Self::Standard),
            "github" | "gh" => Ok(Self::Github),
            "sentry" => Ok(Self::Sentry),
            "linear" => Ok(Self::Linear),
            "pagerduty" | "pd" => Ok(Self::Pagerduty),
            "stripe" => Ok(Self::Stripe),
            other => Err(format!(
                "invalid webhook adapter '{other}' (expected: standard, github, sentry, linear, pagerduty, stripe)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookCallState {
    Received,
    Queued,
    Ignored,
    Paused,
    Delivered,
    Cancelled,
    WaitingCapacity,
    Started,
    Folded,
    Refused,
    Missed,
    Unavailable,
    Completed,
    Failed,
    Unverifiable,
}

impl WebhookCallState {
    pub const ALL: [Self; 15] = [
        Self::Received,
        Self::Queued,
        Self::Ignored,
        Self::Paused,
        Self::Delivered,
        Self::Cancelled,
        Self::WaitingCapacity,
        Self::Started,
        Self::Folded,
        Self::Refused,
        Self::Missed,
        Self::Unavailable,
        Self::Completed,
        Self::Failed,
        Self::Unverifiable,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Received => "received",
            Self::Queued => "queued",
            Self::Ignored => "ignored",
            Self::Paused => "paused",
            Self::Delivered => "delivered",
            Self::Cancelled => "cancelled",
            Self::WaitingCapacity => "waiting_capacity",
            Self::Started => "started",
            Self::Folded => "folded",
            Self::Refused => "refused",
            Self::Missed => "missed",
            Self::Unavailable => "unavailable",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Unverifiable => "unverifiable",
        }
    }
}

impl fmt::Display for WebhookCallState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WebhookCallState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "received" => Ok(Self::Received),
            "queued" => Ok(Self::Queued),
            "ignored" => Ok(Self::Ignored),
            "paused" => Ok(Self::Paused),
            "delivered" => Ok(Self::Delivered),
            "cancelled" | "canceled" => Ok(Self::Cancelled),
            "waiting_capacity" => Ok(Self::WaitingCapacity),
            "started" => Ok(Self::Started),
            "folded" => Ok(Self::Folded),
            "refused" => Ok(Self::Refused),
            "missed" => Ok(Self::Missed),
            "unavailable" => Ok(Self::Unavailable),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "unverifiable" => Ok(Self::Unverifiable),
            other => Err(format!("invalid webhook call state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookHookState {
    Pending,
    Live,
    Paused,
    Deleted,
}

impl WebhookHookState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Live => "live",
            Self::Paused => "paused",
            Self::Deleted => "deleted",
        }
    }
}

impl FromStr for WebhookHookState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pending" => Ok(Self::Pending),
            "live" => Ok(Self::Live),
            "paused" => Ok(Self::Paused),
            "deleted" => Ok(Self::Deleted),
            other => Err(format!("invalid webhook hook state '{other}'")),
        }
    }
}

/// Public webhook hook metadata. Intentionally excludes secret keys and ingress URLs
/// so CLI and list APIs never print them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookHookRecord {
    pub hook_id: String,
    pub bot_slug: String,
    pub name: String,
    pub adapter: WebhookAdapter,
    pub state: WebhookHookState,
    pub rev: u64,
    pub epoch: u64,
    pub key_generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_key_expires_at: Option<String>,
    pub rule_json: String,
    pub hourly_cap: u32,
    pub refusal_burst_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_notice: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookCallRecord {
    pub call_id: String,
    pub hook_id: String,
    pub bot_slug: String,
    pub state: WebhookCallState,
    pub epoch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub envelope_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub received_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookNoticeKind {
    RefusalBurst,
    CapReached,
}

// =====================================================================
// Deliverable 3: Look-Around & Tool-Free Nightly Memory Tidy-Up
// =====================================================================

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LookAroundCadence {
    #[default]
    Every4h,
    Every2h,
    TwiceDaily,
    Mornings,
}

impl LookAroundCadence {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Every4h => "every-4h",
            Self::Every2h => "every-2h",
            Self::TwiceDaily => "twice-daily",
            Self::Mornings => "mornings",
        }
    }

    pub const fn local_hours(self) -> &'static [u32] {
        match self {
            Self::Every4h => &[8, 12, 16, 20],
            Self::Every2h => &[8, 10, 12, 14, 16, 18, 20],
            Self::TwiceDaily => &[8, 13],
            Self::Mornings => &[8],
        }
    }
}

impl FromStr for LookAroundCadence {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "every-4h" | "4h" => Ok(Self::Every4h),
            "every-2h" | "2h" => Ok(Self::Every2h),
            "twice-daily" => Ok(Self::TwiceDaily),
            "mornings" | "daily" => Ok(Self::Mornings),
            other => Err(format!(
                "invalid look-around cadence '{other}' (expected: every-4h, every-2h, twice-daily, mornings)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookAroundConfig {
    pub on: bool,
    pub every: LookAroundCadence,
    pub weekdays_only: bool,
    #[serde(default)]
    pub focus: String,
    #[serde(default)]
    pub commands: Vec<String>,
}

impl Default for LookAroundConfig {
    fn default() -> Self {
        Self {
            on: false,
            every: LookAroundCadence::Every4h,
            weekdays_only: true,
            focus: String::new(),
            commands: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotSuggestionStatus {
    Pending,
    Accepted,
    Dismissed,
}

impl BotSuggestionStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Dismissed => "dismissed",
        }
    }
}

impl FromStr for BotSuggestionStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pending" => Ok(Self::Pending),
            "accepted" => Ok(Self::Accepted),
            "dismissed" => Ok(Self::Dismissed),
            other => Err(format!("invalid suggestion status '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSuggestion {
    pub id: String,
    pub bot_slug: String,
    pub source: String,
    pub title: String,
    pub why: String,
    pub ask: String,
    pub status: BotSuggestionStatus,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TidyUpCadence {
    #[default]
    Night,
    Week,
}

impl TidyUpCadence {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Night => "night",
            Self::Week => "week",
        }
    }
}

impl FromStr for TidyUpCadence {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "night" | "nightly" => Ok(Self::Night),
            "week" | "weekly" => Ok(Self::Week),
            other => Err(format!(
                "invalid tidy-up cadence '{other}' (expected: night, week)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryOpsLogRow {
    pub id: u64,
    pub bot_slug: String,
    pub op: String,
    pub line_sha256: String,
    pub normalized_fact: String,
    pub source: String,
    pub removed_at_ms: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MemoryHistoryAuthor {
    Chat,
    Kept,
    Owner,
    Bot,
    Undo,
    TidyUp,
}

impl MemoryHistoryAuthor {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Kept => "kept",
            Self::Owner => "owner",
            Self::Bot => "bot",
            Self::Undo => "undo",
            Self::TidyUp => "tidy-up",
        }
    }
}

impl FromStr for MemoryHistoryAuthor {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "chat" => Ok(Self::Chat),
            "kept" => Ok(Self::Kept),
            "owner" => Ok(Self::Owner),
            "bot" => Ok(Self::Bot),
            "undo" => Ok(Self::Undo),
            "tidy-up" | "tidy_up" => Ok(Self::TidyUp),
            other => Err(format!("invalid memory history author '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryHistoryRecord {
    pub id: String,
    pub bot_slug: String,
    pub author: MemoryHistoryAuthor,
    pub op: String,
    pub fact_text: String,
    pub undoable: bool,
    pub secret_redacted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_at: Option<String>,
    pub expires_at: String,
    pub created_at: String,
}

// =====================================================================
// Deliverable 4: Per-Person Home Chat, Inline HTML Visuals & Slack Cards
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotHomeChat {
    pub id: String,
    pub bot_slug: String,
    pub person_id: String,
    pub title: String,
    pub is_active: bool,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisualDirective {
    pub file: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderedInlineVisual {
    pub file: String,
    pub title: String,
    pub srcdoc: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackCardValidationIssue {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlackCard {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_text: Option<String>,
    #[serde(default)]
    pub blocks: Vec<SlackCardBlock>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SlackCardBlock {
    Text {
        text: String,
        #[serde(default)]
        muted: bool,
    },
    Fields {
        fields: Vec<String>,
    },
    Table {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Chart {
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        categories: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        series: Option<BTreeMap<String, Vec<f64>>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        segments: Option<BTreeMap<String, f64>>,
    },
    Image {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
    },
    Divider,
    Links {
        links: Vec<SlackCardLink>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackCardLink {
    pub label: String,
    pub url: String,
}
