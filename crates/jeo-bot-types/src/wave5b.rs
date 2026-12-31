//! Wave 5B shared domain types:
//! - 3-tier `JeoBts` Superagent Host (`HostDelegateResult`, `HostTopologySnapshot`)
//! - File-hash stale memory detection (`MemoryFileHashRecord`, `MemoryStaleReport`)
//! - Read-only host-scoped `/mcp` catalog (`McpCatalogEntry`, `McpCatalogReport`)
//! - Orca-style Connect Offer cards, Google Suite, Canva, Composio broker & per-bot grants
//! - Per-bot Skill Installer (`folder | url | doc`)
//! - Milestones & Bot Chats
//! - Dynamic trigger options & multi-repo workspace takeover

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::str::FromStr;

// =====================================================================
// B1: 3-Tier JeoBts Superagent Host Control Plane & SuperagentOS Primitives
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDelegateResult {
    pub dry_run: bool,
    pub to_bot: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mail_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestone_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_id: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyHostInfo {
    pub name: String,
    pub schema_version: i64,
    pub uds_path: String,
    pub socket_exists: bool,
    pub active_peer_tokens: usize,
    pub pending_capture_requests: usize,
    pub rattle_crates: usize,
    pub rattle_compiler_executed: bool,
    pub registered_repos: usize,
    pub milestones_total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologySubAgentNode {
    pub id: String,
    pub kind: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub liveness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyBotNode {
    pub slug: String,
    pub name: String,
    pub status: String,
    pub paused: bool,
    pub access_mode: String,
    pub unread_needs_you_count: usize,
    pub assigned_connectors_count: usize,
    pub installed_skills_count: usize,
    pub stale_memory_count: usize,
    pub active_chats_count: usize,
    #[serde(default)]
    pub assigned_worktrees: Vec<String>,
    #[serde(default)]
    pub sub_agents: Vec<TopologySubAgentNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostTopologySnapshot {
    pub host: TopologyHostInfo,
    pub bots: Vec<TopologyBotNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryFileHashRecord {
    pub memory_key: String,
    pub bot_slug: String,
    pub file_path: String,
    pub sha256: String,
    pub checked_at: String,
    pub is_stale: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStaleEntry {
    pub memory_key: String,
    pub bot_slug: String,
    pub file_path: String,
    pub expected_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_sha256: Option<String>,
    pub stale: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub checked_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStaleReport {
    pub total_bound: usize,
    pub stale_count: usize,
    pub entries: Vec<MemoryStaleEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpScopeBudget {
    pub max_servers: usize,
    pub used_servers: usize,
    pub write_policy: String,
    pub max_write_tools: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpCatalogEntry {
    pub server_name: String,
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub write_policy: String,
    pub enabled: bool,
    #[serde(default)]
    pub tools: Vec<Value>,
    #[serde(default)]
    pub tools_discovered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_budget: Option<McpScopeBudget>,
    pub secret_exposed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpCatalogReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    pub write_policy: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_budget: Option<McpScopeBudget>,
    pub servers: Vec<McpCatalogEntry>,
    pub secret_exposed: bool,
}

// =====================================================================
// B2: Connector Hub, Google Suite, Canva, Composio & Per-Bot Grants
// =====================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectOfferStatus {
    NotConnected,
    NeedsSetup,
    PendingAuth,
    Connected,
    Expired,
    RateLimited,
}

impl ConnectOfferStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotConnected => "not_connected",
            Self::NeedsSetup => "needs_setup",
            Self::PendingAuth => "pending_auth",
            Self::Connected => "connected",
            Self::Expired => "expired",
            Self::RateLimited => "rate_limited",
        }
    }
}

impl fmt::Display for ConnectOfferStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectOfferStep {
    pub id: String,
    pub title: String,
    pub status: String,
    pub need_user: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectOfferAction {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectOfferCard {
    pub service: String,
    pub status: ConnectOfferStatus,
    pub acting_identity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_slug: Option<String>,
    pub steps: Vec<ConnectOfferStep>,
    pub actions: Vec<ConnectOfferAction>,
    pub secret_exposed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleSuiteSetupState {
    pub services: Vec<String>,
    pub api_ids: Vec<String>,
    pub key_imported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    pub terms_accepted: bool,
    pub terms_need_user: bool,
    pub completed: bool,
    pub status: String,
    pub privsep_descriptors: Vec<String>,
    pub trigger_hooks: Vec<String>,
    pub secret_exposed: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvaConnectorConfig {
    pub configured: bool,
    pub mode: String,
    pub remote_mcp_url: String,
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_handle: Option<String>,
    pub secret_exposed: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComposioConnectionState {
    KeyNeeded,
    AuthConfigNeeded,
    ConnectReady,
    Connected,
    RateLimited,
}

impl ComposioConnectionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KeyNeeded => "key_needed",
            Self::AuthConfigNeeded => "auth_config_needed",
            Self::ConnectReady => "connect_ready",
            Self::Connected => "connected",
            Self::RateLimited => "rate_limited",
        }
    }
}

impl fmt::Display for ComposioConnectionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ComposioConnectionState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "key_needed" => Ok(Self::KeyNeeded),
            "auth_config_needed" => Ok(Self::AuthConfigNeeded),
            "connect_ready" => Ok(Self::ConnectReady),
            "connected" => Ok(Self::Connected),
            "rate_limited" => Ok(Self::RateLimited),
            other => Err(format!("invalid composio state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposioConnectionRecord {
    pub id: String,
    pub app_slug: String,
    pub bot_slug: String,
    pub user_id: String,
    #[serde(default)]
    pub trigger_slugs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_config_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_account_id: Option<String>,
    pub state: ComposioConnectionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_hook_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposioEventRouteResult {
    pub routed: bool,
    pub trigger_slug: String,
    pub user_id: String,
    #[serde(default)]
    pub matched_bots: Vec<String>,
    #[serde(default)]
    pub mail_ids: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotConnectorGrant {
    pub bot_slug: String,
    pub connector_id: String,
    pub scope_json: String,
    pub acting_identity: String,
    pub enabled: bool,
    pub updated_at: String,
}

// =====================================================================
// B3: Per-Bot Skill Installer Engine
// =====================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BotSkillSourceType {
    Folder,
    Url,
    Doc,
    Builtin,
}

impl BotSkillSourceType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Url => "url",
            Self::Doc => "doc",
            Self::Builtin => "builtin",
        }
    }
}

impl FromStr for BotSkillSourceType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "folder" => Ok(Self::Folder),
            "url" => Ok(Self::Url),
            "doc" => Ok(Self::Doc),
            "builtin" => Ok(Self::Builtin),
            other => Err(format!("invalid bot skill source type '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BotSkillVettedStatus {
    #[serde(rename = "no_known_pattern_found", alias = "vetted")]
    Vetted,
    #[serde(rename = "blocked")]
    Blocked,
    #[serde(rename = "warning")]
    Warning,
}

impl BotSkillVettedStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vetted => "no_known_pattern_found",
            Self::Blocked => "blocked",
            Self::Warning => "warning",
        }
    }
}

impl FromStr for BotSkillVettedStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "no_known_pattern_found" | "vetted" => Ok(Self::Vetted),
            "blocked" => Ok(Self::Blocked),
            "warning" => Ok(Self::Warning),
            other => Err(format!("invalid vetted status '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillLintItem {
    pub severity: String,
    pub class: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillMcpSpec {
    pub name: String,
    pub transport: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillPendingStep {
    pub index: usize,
    pub command: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSkillPreview {
    pub bot_slug: String,
    pub skill_name: String,
    pub title: String,
    pub description: String,
    pub source_type: BotSkillSourceType,
    pub source_ref: String,
    pub sha256: String,
    pub file_count: usize,
    pub total_bytes: usize,
    pub toon_bytes: usize,
    pub vetted_status: BotSkillVettedStatus,
    pub fsm_state: String,
    pub blocking_findings: Vec<SkillLintItem>,
    pub warnings: Vec<SkillLintItem>,
    pub mcp_specs: Vec<SkillMcpSpec>,
    pub required_secrets: Vec<String>,
    pub pending_steps: Vec<SkillPendingStep>,
    pub auto_generated_toon: bool,
    pub secret_exposed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSkillRecord {
    pub bot_slug: String,
    pub skill_name: String,
    pub source_type: BotSkillSourceType,
    pub source_ref: String,
    pub sha256: String,
    pub vetted_status: BotSkillVettedStatus,
    pub enabled: bool,
    pub pinned: bool,
    pub pending_steps_json: String,
    #[serde(default)]
    pub pending_mcp_specs_json: String,
    pub install_path: String,
    pub installed_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSkillInstallResult {
    pub record: BotSkillRecord,
    pub preview: BotSkillPreview,
    pub capture_request_ids: Vec<String>,
    pub approval_ids: Vec<String>,
    pub shell_steps_executed: bool,
}

// =====================================================================
// B4: Milestones & Bot Chats
// =====================================================================

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MilestoneStatus {
    #[default]
    Planned,
    Active,
    AtRisk,
    Blocked,
    Done,
    Archived,
}

impl MilestoneStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Active => "active",
            Self::AtRisk => "at_risk",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Archived => "archived",
        }
    }
}

impl fmt::Display for MilestoneStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MilestoneStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "planned" => Ok(Self::Planned),
            "active" => Ok(Self::Active),
            "at_risk" => Ok(Self::AtRisk),
            "blocked" => Ok(Self::Blocked),
            "done" => Ok(Self::Done),
            "archived" => Ok(Self::Archived),
            other => Err(format!(
                "invalid milestone status '{other}' (expected: planned, active, at_risk, blocked, done, archived)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MilestoneLinkType {
    Item,
    Task,
    Goal,
    Workspace,
    Pr,
    Bot,
    Automation,
}

impl MilestoneLinkType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Item => "item",
            Self::Task => "task",
            Self::Goal => "goal",
            Self::Workspace => "workspace",
            Self::Pr => "pr",
            Self::Bot => "bot",
            Self::Automation => "automation",
        }
    }
}

impl fmt::Display for MilestoneLinkType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MilestoneLinkType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "item" => Ok(Self::Item),
            "task" => Ok(Self::Task),
            "goal" => Ok(Self::Goal),
            "workspace" | "worktree" => Ok(Self::Workspace),
            "pr" => Ok(Self::Pr),
            "bot" => Ok(Self::Bot),
            "automation" => Ok(Self::Automation),
            other => Err(format!(
                "invalid milestone link type '{other}' (expected: item, task, goal, workspace, pr, bot, automation)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneRecord {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub status: MilestoneStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_bot_slug: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneLinkRecord {
    pub milestone_id: String,
    pub link_type: MilestoneLinkType,
    pub link_ref: String,
    pub weight: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneLinkRollup {
    pub link: MilestoneLinkRecord,
    pub resolved_status: String,
    pub completion_pct: u32,
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneDetail {
    pub milestone: MilestoneRecord,
    pub progress_pct: u32,
    pub total_links: usize,
    pub completed_links: usize,
    pub blocked_links: usize,
    pub derived_health: String,
    pub links: Vec<MilestoneLinkRollup>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BotChatKind {
    #[default]
    Home,
    Thread,
    Job,
}

impl BotChatKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Thread => "thread",
            Self::Job => "job",
        }
    }
}

impl FromStr for BotChatKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "home" => Ok(Self::Home),
            "thread" => Ok(Self::Thread),
            "job" => Ok(Self::Job),
            other => Err(format!(
                "invalid bot chat kind '{other}' (expected: home, thread, job)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotChatRecord {
    pub id: String,
    pub bot_slug: String,
    pub kind: BotChatKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub is_active: bool,
    pub reload_soul_memory: bool,
    pub created_at: String,
    pub last_activity_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewHomeChatResult {
    pub chat: BotChatRecord,
    pub archived_chat_ids: Vec<String>,
    pub reload_soul_memory: bool,
}

// =====================================================================
// B5: Dynamic Trigger Options & Multi-Repo Workspace Takeover
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicTriggerOption {
    pub source: String,
    pub event: String,
    pub supports_owner_events: bool,
    pub allowed_filters: Vec<String>,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerRoutingOptions {
    pub chat_target: Vec<String>,
    pub results_to: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicTriggerOptionsReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    pub available: Vec<DynamicTriggerOption>,
    pub unavailable: Vec<DynamicTriggerOption>,
    pub routing_options: TriggerRoutingOptions,
    pub trigger_options: Vec<super::TriggerOptionInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredRepoRecord {
    pub id: String,
    pub path: String,
    pub name: String,
    pub default_branch: String,
    pub added_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreePsEntry {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub dirty: bool,
    pub dirty_file_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_bot_slug: Option<String>,
    pub sub_agent_state: String,
    #[serde(default)]
    pub live_workers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeDiffResult {
    pub worktree_id: String,
    pub worktree_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub diff: String,
    pub bytes: usize,
    pub truncated: bool,
}
