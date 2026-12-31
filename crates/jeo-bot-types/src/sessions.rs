use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderSessionState {
    #[default]
    Active,
    Paused,
    Compacted,
    Stopped,
}

impl ProviderSessionState {
    pub const ALL: [Self; 4] = [Self::Active, Self::Paused, Self::Compacted, Self::Stopped];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Compacted => "compacted",
            Self::Stopped => "stopped",
        }
    }
}

impl fmt::Display for ProviderSessionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProviderSessionState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "active" => Ok(Self::Active),
            "paused" => Ok(Self::Paused),
            "compacted" => Ok(Self::Compacted),
            "stopped" => Ok(Self::Stopped),
            other => Err(format!("invalid provider session state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSessionRecord {
    pub id: String,
    pub bot_slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_bot_slug: Option<String>,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub worktree_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_session_id: Option<String>,
    pub state: ProviderSessionState,
    pub turn_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacted_summary: Option<String>,
    #[serde(default)]
    pub capabilities_json: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<String>,
    #[serde(default)]
    pub live_preamble_delivered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSessionTurn {
    pub id: u64,
    pub session_id: String,
    pub turn_index: u32,
    pub role: String,
    pub content: String,
    pub pinned: bool,
    pub compacted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_turn_ref: Option<String>,
    #[serde(default)]
    pub is_dry_run: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotMcpToolRecord {
    pub bot_slug: String,
    pub server_name: String,
    pub transport: String,
    pub target: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_origin: Option<String>,
    #[serde(default)]
    pub tool_digests_json: String,
    pub revocation_generation: u64,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretRelayGrantRecord {
    pub grant_id: String,
    pub bot_slug: String,
    pub server_name: String,
    pub pinned_origin: String,
    pub token_sha256: String,
    pub keychain_account: String,
    pub revocation_generation: u64,
    pub revoked: bool,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
}
