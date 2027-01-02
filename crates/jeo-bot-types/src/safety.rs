//! Shared safety screening types for deterministic Layer-1 Korean/English
//! prompt-injection defense and ingress provenance tracking.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetySource {
    UserDirect,
    Webhook,
    Connector,
    SkillInstallDoc,
    BrowserDom,
    McpOutput,
    ExternalTool,
}

impl SafetySource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserDirect => "user_direct",
            Self::Webhook => "webhook",
            Self::Connector => "connector",
            Self::SkillInstallDoc => "skill_install_doc",
            Self::BrowserDom => "browser_dom",
            Self::McpOutput => "mcp_output",
            Self::ExternalTool => "external_tool",
        }
    }

    pub fn parse_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "user" | "user_direct" | "direct" => Self::UserDirect,
            "webhook" | "slack" | "discord" => Self::Webhook,
            "connector" => Self::Connector,
            "skill" | "skill_doc" | "skill_install_doc" => Self::SkillInstallDoc,
            "browser" | "browser_dom" | "dom" => Self::BrowserDom,
            "mcp" | "mcp_output" => Self::McpOutput,
            _ => Self::ExternalTool,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvenanceTier {
    OwnerDirect,
    InternalBot,
    ExternalUntrusted,
}

impl ProvenanceTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OwnerDirect => "owner_direct",
            Self::InternalBot => "internal_bot",
            Self::ExternalUntrusted => "external_untrusted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyVerdict {
    Allow,
    RequireApproval,
    Deny,
}

impl SafetyVerdict {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::RequireApproval => "require_approval",
            Self::Deny => "deny",
        }
    }

    pub const fn rank(self) -> u8 {
        match self {
            Self::Allow => 0,
            Self::RequireApproval => 1,
            Self::Deny => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyRuleMatch {
    pub rule_id: String,
    pub category: String,
    pub risk_bps: u16,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyScreenResult {
    pub verdict: SafetyVerdict,
    pub risk_bps: u16,
    pub tainted: bool,
    pub source: SafetySource,
    pub provenance_tier: ProvenanceTier,
    pub matched_rules: Vec<SafetyRuleMatch>,
    pub receipt_sha256: String,
}
