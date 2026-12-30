//! Shared Wave 4.5A domain contracts:
//! - D1: 3-layer `hatch-safety` prompt-injection screening & Sentinel approvals
//! - D2: Safe OS `SandboxDriver` (Seatbelt / Bubblewrap) & honest Security Posture
//! - D3: Host-only Credential Capture & Vault metadata (ZERO raw secrets!)
//! - D4: Hash-chained Activity Log, Upcoming queue, Spaces v1, and declarative Goals
//! - D5: Sandboxed Browser Tool & persistent per-Space Browser Profiles

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

// ---------------------------------------------------------------------------
// D1 — `hatch-safety` & Sentinel Approvals
// ---------------------------------------------------------------------------

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SafetyVerdict {
    #[default]
    Allow,
    QuarantineFence,
    RequireApproval,
    Deny,
}

impl SafetyVerdict {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::QuarantineFence => "quarantine_fence",
            Self::RequireApproval => "require_approval",
            Self::Deny => "deny",
        }
    }

    pub const fn stricter(self, other: Self) -> Self {
        if (self as u8) >= (other as u8) {
            self
        } else {
            other
        }
    }
}

impl fmt::Display for SafetyVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetySource {
    User,
    Webhook,
    Connector,
    Mcp,
    Browser,
    #[default]
    Unknown,
}

impl SafetySource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Webhook => "webhook",
            Self::Connector => "connector",
            Self::Mcp => "mcp",
            Self::Browser => "browser",
            Self::Unknown => "unknown",
        }
    }

    pub const fn is_untrusted_ingress(self) -> bool {
        matches!(
            self,
            Self::Webhook | Self::Connector | Self::Mcp | Self::Browser
        )
    }
}

impl fmt::Display for SafetySource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SafetySource {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "user" | "direct" | "owner" => Ok(Self::User),
            "webhook" | "webhooks" => Ok(Self::Webhook),
            "connector" | "connectors" | "channel" | "email" | "slack" | "discord" | "telegram"
            | "github" | "linear" | "google" => Ok(Self::Connector),
            "mcp" | "external_tool" | "tool" => Ok(Self::Mcp),
            "browser" | "dom" | "web" => Ok(Self::Browser),
            "unknown" => Ok(Self::Unknown),
            other => Err(format!(
                "invalid safety source '{other}' (expected: user, webhook, connector, mcp, browser, unknown)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyRuleMatch {
    pub rule_id: String,
    pub category: String,
    pub severity_bps: u16,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyScreenResult {
    pub verdict: SafetyVerdict,
    pub risk_bps: u16,
    pub source: SafetySource,
    pub provenance_tier: String,
    pub tainted: bool,
    pub canary_leaked: bool,
    pub matched_rules: Vec<SafetyRuleMatch>,
    pub sanitized_text: String,
    pub fenced_text: String,
    pub layer1_latency_us: u64,
    #[serde(default)]
    pub layer2_used: bool,
    #[serde(default)]
    pub layer2_backend: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer2_injection_bps: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer2_similarity_bps: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibration_gate_passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_id: Option<String>,
    pub receipt_sha256: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalScope {
    #[default]
    Once,
    Session,
    Space,
    #[serde(alias = "15m")]
    Timed15m,
}

impl ApprovalScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Session => "session",
            Self::Space => "space",
            Self::Timed15m => "15m",
        }
    }
}

impl fmt::Display for ApprovalScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ApprovalScope {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "once" => Ok(Self::Once),
            "session" => Ok(Self::Session),
            "space" => Ok(Self::Space),
            "15m" | "timed15m" | "timed_15m" => Ok(Self::Timed15m),
            other => Err(format!(
                "invalid approval scope '{other}' (expected: once, session, space, 15m)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecisionStatus {
    #[default]
    Pending,
    Approved,
    Denied,
    Expired,
    Revoked,
}

impl ApprovalDecisionStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
        }
    }
}

impl fmt::Display for ApprovalDecisionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ApprovalDecisionStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pending" => Ok(Self::Pending),
            "approved" => Ok(Self::Approved),
            "denied" => Ok(Self::Denied),
            "expired" => Ok(Self::Expired),
            "revoked" => Ok(Self::Revoked),
            other => Err(format!("invalid approval status '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentinelApprovalRecord {
    pub id: String,
    pub category: String,
    pub action: String,
    pub resource: String,
    #[serde(default)]
    pub resource_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub provenance_tier: String,
    pub tainted: bool,
    pub risk_bps: u16,
    pub summary: String,
    pub scope: ApprovalScope,
    pub status: ApprovalDecisionStatus,
    pub consumed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_hash: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnTaintRecord {
    pub session_id: String,
    pub provenance_tier: String,
    pub source: String,
    pub tainted: bool,
    pub risk_bps: u16,
    pub reason: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnifiedApprovalItem {
    pub id: String,
    pub source_kind: String,
    pub category: String,
    pub title: String,
    pub status: String,
    pub provenance_tier: String,
    pub tainted: bool,
    pub risk_bps: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub enforced: bool,
    pub created_at: String,
}

// ---------------------------------------------------------------------------
// D2 — OS SandboxDriver & Security Posture
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    Off,
    Advisory,
    #[default]
    Auto,
    Enforce,
}

impl SandboxMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Advisory => "advisory",
            Self::Auto => "auto",
            Self::Enforce => "enforce",
        }
    }
}

impl fmt::Display for SandboxMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SandboxMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "disabled" => Ok(Self::Off),
            "advisory" => Ok(Self::Advisory),
            "auto" => Ok(Self::Auto),
            "enforce" => Ok(Self::Enforce),
            other => Err(format!(
                "invalid sandbox mode '{other}' (expected: off, advisory, auto, enforce)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxEgressPolicy {
    Allow,
    #[default]
    LoopbackOnly,
    Deny,
}

impl SandboxEgressPolicy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::LoopbackOnly => "loopback_only",
            Self::Deny => "deny",
        }
    }
}

impl fmt::Display for SandboxEgressPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SandboxEgressPolicy {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "allow" => Ok(Self::Allow),
            "loopback" | "loopback_only" | "loopback-only" => Ok(Self::LoopbackOnly),
            "deny" | "off" | "none" => Ok(Self::Deny),
            other => Err(format!(
                "invalid egress policy '{other}' (expected: allow, loopback_only, deny)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxDriverKind {
    Seatbelt,
    Bubblewrap,
    #[default]
    None,
}

impl SandboxDriverKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Seatbelt => "seatbelt",
            Self::Bubblewrap => "bwrap",
            Self::None => "none",
        }
    }
}

impl fmt::Display for SandboxDriverKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityControlEntry {
    pub control: String,
    pub enforcement: String,
    pub layer: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityPostureReport {
    pub os: String,
    pub arch: String,
    pub sandbox_mode: SandboxMode,
    pub runtime_sandbox_mode: SandboxMode,
    pub runtime_egress_mode: SandboxEgressPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_mode: Option<SandboxMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_egress: Option<SandboxEgressPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_config_error: Option<String>,
    pub active_driver: SandboxDriverKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_binary: Option<String>,
    pub driver_available: bool,
    pub egress_mode: SandboxEgressPolicy,
    pub forbid_unsafe_code: bool,
    pub rattle_compiler_executed: bool,
    pub rattle_note: String,
    pub enforced_controls: Vec<SecurityControlEntry>,
    pub prompt_instructed_controls: Vec<SecurityControlEntry>,
}

// ---------------------------------------------------------------------------
// D3 — Vault Metadata (ZERO raw secrets ever stored here!)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultEntryMetadata {
    pub id: String,
    pub space_slug: String,
    pub scope: String,
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_pin: Option<String>,
    pub storage_backend: String,
    pub revocation_generation: u64,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultStatusSummary {
    pub storage_backend: String,
    pub vault_file_exists: bool,
    pub vault_file_mode_ok: bool,
    #[serde(default)]
    pub vault_key_mode_ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_key_mode_octal: Option<String>,
    pub key_source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_warning: Option<String>,
    pub keychain_touched: bool,
    pub active_entries: usize,
    pub revoked_entries: usize,
    pub entries: Vec<VaultEntryMetadata>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialCaptureReceipt {
    pub handle: String,
    pub entry: VaultEntryMetadata,
    pub secret_echoed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_warning: Option<String>,
}

// ---------------------------------------------------------------------------
// D4 — Hash-Chained Activity Log, Upcoming, Spaces v1 & Goals
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityLogEntry {
    pub seq: i64,
    pub prev_hash: String,
    pub entry_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    pub actor: String,
    pub category: String,
    pub action: String,
    pub provenance_tier: String,
    pub safety_verdict: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_hash: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityChainVerification {
    pub ok: bool,
    pub entries_checked: usize,
    #[serde(default)]
    pub external_head_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_bad_seq: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpcomingEntry {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduled_for: Option<String>,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceRecord {
    pub slug: String,
    pub display_name: String,
    pub workspace_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_bot: Option<String>,
    pub access_mode: String,
    pub kg_namespace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_profile_id: Option<String>,
    pub sandbox_mode: SandboxMode,
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalStatus {
    #[default]
    Active,
    Paused,
    Completed,
    Archived,
}

impl GoalStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Archived => "archived",
        }
    }
}

impl fmt::Display for GoalStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for GoalStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "active" | "open" | "working" => Ok(Self::Active),
            "paused" | "waiting" => Ok(Self::Paused),
            "completed" | "done" => Ok(Self::Completed),
            "archived" | "canceled" => Ok(Self::Archived),
            other => Err(format!(
                "invalid goal status '{other}' (expected: active, paused, completed, archived)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalCriterion {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalMilestone {
    pub title: String,
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalRecord {
    pub slug: String,
    pub space_slug: String,
    pub title: String,
    pub status: GoalStatus,
    pub progress_pct: u8,
    #[serde(default)]
    pub objective: String,
    #[serde(default)]
    pub criteria: Vec<GoalCriterion>,
    #[serde(default)]
    pub milestones: Vec<GoalMilestone>,
    #[serde(default)]
    pub item_ids: Vec<String>,
    pub file_path: String,
    #[serde(default)]
    pub file_sha256: String,
    pub created_at: String,
    pub updated_at: String,
}

// ---------------------------------------------------------------------------
// D5 — Sandboxed Browser Tool & Isolated Per-Space Profiles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserProfileRecord {
    pub id: String,
    pub space_slug: String,
    pub profile_dir: String,
    pub mode_octal: String,
    pub reset_count: u64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSessionRecord {
    pub id: String,
    pub space_slug: String,
    pub profile_id: String,
    pub last_url: String,
    pub engine: String,
    pub safety_verdict: SafetyVerdict,
    pub tainted: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserActionKind {
    Navigate,
    Snapshot,
    Click,
    Scroll,
    Fill,
    Submit,
    AuthClick,
    Upload,
    PasswordEntry,
}

impl BrowserActionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Navigate => "navigate",
            Self::Snapshot => "snapshot",
            Self::Click => "click",
            Self::Scroll => "scroll",
            Self::Fill => "fill",
            Self::Submit => "submit",
            Self::AuthClick => "auth_click",
            Self::Upload => "upload",
            Self::PasswordEntry => "password_entry",
        }
    }

    pub const fn is_mutating(self) -> bool {
        matches!(self, Self::Submit | Self::AuthClick | Self::Upload)
    }
}

impl fmt::Display for BrowserActionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for BrowserActionKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "navigate" | "goto" => Ok(Self::Navigate),
            "snapshot" | "read" => Ok(Self::Snapshot),
            "click" => Ok(Self::Click),
            "scroll" => Ok(Self::Scroll),
            "fill" | "type" => Ok(Self::Fill),
            "submit" => Ok(Self::Submit),
            "auth_click" | "auth-click" => Ok(Self::AuthClick),
            "upload" => Ok(Self::Upload),
            "password_entry" | "password-entry" | "password" => Ok(Self::PasswordEntry),
            other => Err(format!(
                "invalid browser action '{other}' (expected: navigate, snapshot, click, scroll, fill, submit, auth_click, upload, password_entry)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserCredentialCaptureRequired {
    pub space_slug: String,
    pub origin: String,
    pub field: String,
    pub reason: String,
    pub capture_endpoint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSnapshotResult {
    pub session_id: String,
    pub profile_id: String,
    pub space_slug: String,
    pub url: String,
    pub engine: String,
    pub title: String,
    pub text: String,
    pub password_field_detected: bool,
    pub tainted: bool,
    pub safety: SafetyScreenResult,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_capture_required: Option<BrowserCredentialCaptureRequired>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserActionResult {
    pub status: String,
    pub action: BrowserActionKind,
    pub space_slug: String,
    pub allowed: bool,
    #[serde(default)]
    pub executed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    pub tainted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_capture_required: Option<BrowserCredentialCaptureRequired>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety: Option<SafetyScreenResult>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserStatusSummary {
    pub browser_binary_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_binary_path: Option<String>,
    pub unavailable_reason: Option<String>,
    pub profiles: Vec<BrowserProfileRecord>,
    pub recent_sessions: Vec<BrowserSessionRecord>,
}
