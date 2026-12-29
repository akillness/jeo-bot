use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginLifecycleState {
    #[default]
    Discovered,
    Verified,
    Enabled,
    Active,
    Disabled,
    Quarantined,
    Revoked,
}

impl PluginLifecycleState {
    pub const ALL: [Self; 7] = [
        Self::Discovered,
        Self::Verified,
        Self::Enabled,
        Self::Active,
        Self::Disabled,
        Self::Quarantined,
        Self::Revoked,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Verified => "verified",
            Self::Enabled => "enabled",
            Self::Active => "active",
            Self::Disabled => "disabled",
            Self::Quarantined => "quarantined",
            Self::Revoked => "revoked",
        }
    }
}

impl fmt::Display for PluginLifecycleState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PluginLifecycleState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "discovered" => Ok(Self::Discovered),
            "verified" => Ok(Self::Verified),
            "enabled" => Ok(Self::Enabled),
            "active" => Ok(Self::Active),
            "disabled" => Ok(Self::Disabled),
            "quarantined" => Ok(Self::Quarantined),
            "revoked" => Ok(Self::Revoked),
            other => Err(format!("invalid plugin lifecycle state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginExecutionTier {
    #[default]
    Data,
    Declarative,
    #[serde(rename = "sandboxed-ui")]
    SandboxedUi,
    #[serde(rename = "trusted-worker")]
    TrustedWorker,
}

impl PluginExecutionTier {
    pub const ALL: [Self; 4] = [
        Self::Data,
        Self::Declarative,
        Self::SandboxedUi,
        Self::TrustedWorker,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Declarative => "declarative",
            Self::SandboxedUi => "sandboxed-ui",
            Self::TrustedWorker => "trusted-worker",
        }
    }
}

impl fmt::Display for PluginExecutionTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PluginExecutionTier {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "data" => Ok(Self::Data),
            "declarative" => Ok(Self::Declarative),
            "sandboxed-ui" | "sandboxed_ui" => Ok(Self::SandboxedUi),
            "trusted-worker" | "trusted_worker" => Ok(Self::TrustedWorker),
            other => Err(format!("invalid plugin execution tier '{other}'")),
        }
    }
}

/// Closed 15-variant plugin capability enum matching Plugins v2 specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PluginCapability {
    #[serde(rename = "workspace:read")]
    WorkspaceRead,
    #[serde(rename = "workspace:write")]
    WorkspaceWrite,
    #[serde(rename = "agent:read")]
    AgentRead,
    #[serde(rename = "agent:launch")]
    AgentLaunch,
    #[serde(rename = "terminal:send")]
    TerminalSend,
    #[serde(rename = "terminal:read")]
    TerminalRead,
    #[serde(rename = "notifications:show")]
    NotificationsShow,
    #[serde(rename = "storage:own")]
    StorageOwn,
    #[serde(rename = "secrets:own")]
    SecretsOwn,
    #[serde(rename = "settings:own")]
    SettingsOwn,
    #[serde(rename = "appearance:write")]
    AppearanceWrite,
    #[serde(rename = "workspace:create")]
    WorkspaceCreate,
    #[serde(rename = "automation:read")]
    AutomationRead,
    #[serde(rename = "automation:write")]
    AutomationWrite,
    #[serde(rename = "history:read")]
    HistoryRead,
}

impl PluginCapability {
    pub const ALL: [Self; 15] = [
        Self::WorkspaceRead,
        Self::WorkspaceWrite,
        Self::AgentRead,
        Self::AgentLaunch,
        Self::TerminalSend,
        Self::TerminalRead,
        Self::NotificationsShow,
        Self::StorageOwn,
        Self::SecretsOwn,
        Self::SettingsOwn,
        Self::AppearanceWrite,
        Self::WorkspaceCreate,
        Self::AutomationRead,
        Self::AutomationWrite,
        Self::HistoryRead,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WorkspaceRead => "workspace:read",
            Self::WorkspaceWrite => "workspace:write",
            Self::AgentRead => "agent:read",
            Self::AgentLaunch => "agent:launch",
            Self::TerminalSend => "terminal:send",
            Self::TerminalRead => "terminal:read",
            Self::NotificationsShow => "notifications:show",
            Self::StorageOwn => "storage:own",
            Self::SecretsOwn => "secrets:own",
            Self::SettingsOwn => "settings:own",
            Self::AppearanceWrite => "appearance:write",
            Self::WorkspaceCreate => "workspace:create",
            Self::AutomationRead => "automation:read",
            Self::AutomationWrite => "automation:write",
            Self::HistoryRead => "history:read",
        }
    }
}

impl fmt::Display for PluginCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PluginCapability {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "workspace:read" => Ok(Self::WorkspaceRead),
            "workspace:write" => Ok(Self::WorkspaceWrite),
            "agent:read" => Ok(Self::AgentRead),
            "agent:launch" => Ok(Self::AgentLaunch),
            "terminal:send" => Ok(Self::TerminalSend),
            "terminal:read" => Ok(Self::TerminalRead),
            "notifications:show" => Ok(Self::NotificationsShow),
            "storage:own" => Ok(Self::StorageOwn),
            "secrets:own" => Ok(Self::SecretsOwn),
            "settings:own" => Ok(Self::SettingsOwn),
            "appearance:write" => Ok(Self::AppearanceWrite),
            "workspace:create" => Ok(Self::WorkspaceCreate),
            "automation:read" => Ok(Self::AutomationRead),
            "automation:write" => Ok(Self::AutomationWrite),
            "history:read" => Ok(Self::HistoryRead),
            other => Err(format!("unknown plugin capability '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginHookEvent {
    BeforeTurn,
    AfterTurn,
    BeforeTool,
    AfterTool,
    OnItemChange,
    OnWorkerEvent,
    OnSessionEvent,
    OnSkillRoute,
}

impl PluginHookEvent {
    pub const ALL: [Self; 8] = [
        Self::BeforeTurn,
        Self::AfterTurn,
        Self::BeforeTool,
        Self::AfterTool,
        Self::OnItemChange,
        Self::OnWorkerEvent,
        Self::OnSessionEvent,
        Self::OnSkillRoute,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeTurn => "before_turn",
            Self::AfterTurn => "after_turn",
            Self::BeforeTool => "before_tool",
            Self::AfterTool => "after_tool",
            Self::OnItemChange => "on_item_change",
            Self::OnWorkerEvent => "on_worker_event",
            Self::OnSessionEvent => "on_session_event",
            Self::OnSkillRoute => "on_skill_route",
        }
    }
}

impl fmt::Display for PluginHookEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PluginHookEvent {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "before_turn" => Ok(Self::BeforeTurn),
            "after_turn" => Ok(Self::AfterTurn),
            "before_tool" => Ok(Self::BeforeTool),
            "after_tool" => Ok(Self::AfterTool),
            "on_item_change" => Ok(Self::OnItemChange),
            "on_worker_event" => Ok(Self::OnWorkerEvent),
            "on_session_event" => Ok(Self::OnSessionEvent),
            "on_skill_route" => Ok(Self::OnSkillRoute),
            other => Err(format!("invalid plugin hook event '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginHookOnError {
    #[default]
    Pass,
    Deny,
}

impl PluginHookOnError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Deny => "deny",
        }
    }
}

impl FromStr for PluginHookOnError {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pass" => Ok(Self::Pass),
            "deny" => Ok(Self::Deny),
            other => Err(format!(
                "invalid plugin hook onError '{other}' (expected: pass, deny)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRegistryRecord {
    pub plugin_key: String,
    pub publisher: String,
    pub plugin_id: String,
    pub version: String,
    pub manifest_version: u32,
    pub plugin_api: String,
    pub execution_tier: PluginExecutionTier,
    pub content_sha256: String,
    pub state: PluginLifecycleState,
    #[serde(default)]
    pub capabilities: Vec<PluginCapability>,
    #[serde(default)]
    pub hooks_json: String,
    #[serde(default)]
    pub extensions_json: String,
    pub install_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quarantine_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_reason: Option<String>,
    pub installed_at: String,
    pub updated_at: String,
}
