//! Wave 5A shared domain types:
//! - Split-privilege UDS Host/Cell (`peer_acl_fsm`, `PeerRole`, `PeerTokenRecord`)
//! - Multi-format `Artifact Builder` (`ArtifactFormat`, `ArtifactRecord`, `ArtifactVersionRecord`)
//! - Managed `Your files` Vault (`SpaceFileRecord`)
//! - Backup / Telemetry / Self-Update / DB encryption status types

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerSessionState {
    Unauthenticated,
    Authenticated,
    Scoped,
    Denied,
    Revoked,
    Closed,
}

impl PeerSessionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unauthenticated => "unauthenticated",
            Self::Authenticated => "authenticated",
            Self::Scoped => "scoped",
            Self::Denied => "denied",
            Self::Revoked => "revoked",
            Self::Closed => "closed",
        }
    }
}

impl fmt::Display for PeerSessionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PeerSessionState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "unauthenticated" => Ok(Self::Unauthenticated),
            "authenticated" => Ok(Self::Authenticated),
            "scoped" => Ok(Self::Scoped),
            "denied" => Ok(Self::Denied),
            "revoked" => Ok(Self::Revoked),
            "closed" => Ok(Self::Closed),
            other => Err(format!("invalid peer session state '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerTransitionDecision {
    Allow,
    RejectTerminal,
    RejectInvalidTransition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerRpcDecision {
    Allow,
    DenyUidMismatch,
    DenyInvalidToken,
    DenyRevoked,
    DenyMethodNotAllowed,
    DenyInvalidState,
    DenyPayloadTooLarge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerRole {
    Readonly,
    Worker,
    Connector,
}

impl PeerRole {
    pub const ALL: [Self; 3] = [Self::Readonly, Self::Worker, Self::Connector];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Readonly => "readonly",
            Self::Worker => "worker",
            Self::Connector => "connector",
        }
    }
}

impl fmt::Display for PeerRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PeerRole {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "readonly" | "read-only" => Ok(Self::Readonly),
            "worker" => Ok(Self::Worker),
            "connector" => Ok(Self::Connector),
            other => Err(format!(
                "invalid peer role '{other}' (expected: readonly, worker, connector)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerTokenRecord {
    pub id: String,
    pub token_sha256: String,
    pub role: PeerRole,
    pub scope: String,
    pub space_slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    pub label: String,
    pub revoked: bool,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerTokenSummary {
    pub id: String,
    pub token_digest_prefix: String,
    pub role: PeerRole,
    pub scope: String,
    pub space_slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    pub label: String,
    pub revoked: bool,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
}

impl From<PeerTokenRecord> for PeerTokenSummary {
    fn from(r: PeerTokenRecord) -> Self {
        let prefix: String = r.token_sha256.chars().take(12).collect();
        Self {
            id: r.id,
            token_digest_prefix: prefix,
            role: r.role,
            scope: r.scope,
            space_slug: r.space_slug,
            bot_slug: r.bot_slug,
            label: r.label,
            revoked: r.revoked,
            created_at: r.created_at,
            expires_at: r.expires_at,
            revoked_at: r.revoked_at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtifactFormat {
    Html,
    Markdown,
    Svg,
    Code,
    Csv,
    Json,
}

impl ArtifactFormat {
    pub const ALL: [Self; 6] = [
        Self::Html,
        Self::Markdown,
        Self::Svg,
        Self::Code,
        Self::Csv,
        Self::Json,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Markdown => "markdown",
            Self::Svg => "svg",
            Self::Code => "code",
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }

    pub const fn file_ext(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Markdown => "md",
            Self::Svg => "svg",
            Self::Code => "txt",
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }

    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Html => "text/html; charset=utf-8",
            Self::Markdown => "text/markdown; charset=utf-8",
            Self::Svg => "image/svg+xml",
            Self::Code => "text/plain; charset=utf-8",
            Self::Csv => "text/csv; charset=utf-8",
            Self::Json => "application/json; charset=utf-8",
        }
    }
}

impl fmt::Display for ArtifactFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ArtifactFormat {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "html" => Ok(Self::Html),
            "markdown" | "md" => Ok(Self::Markdown),
            "svg" => Ok(Self::Svg),
            "code" | "text" | "txt" => Ok(Self::Code),
            "csv" => Ok(Self::Csv),
            "json" => Ok(Self::Json),
            other => Err(format!(
                "invalid artifact format '{other}' (expected: html, markdown, svg, code, csv, json)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub id: String,
    pub space_slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    pub title: String,
    pub format: ArtifactFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub current_version: u32,
    pub content_sha256: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactVersionRecord {
    pub artifact_id: String,
    pub version: u32,
    pub content: String,
    pub content_sha256: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub actor: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactDetail {
    pub artifact: ArtifactRecord,
    pub version: ArtifactVersionRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandboxed_srcdoc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceFileRecord {
    pub id: String,
    pub space_slug: String,
    pub rel_path: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerCaptureRequestRecord {
    pub id: String,
    pub peer_id: String,
    pub role: String,
    pub kind: String,
    pub scope: String,
    pub space_slug: String,
    pub reason: String,
    pub status: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupFileEntry {
    pub rel_path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub version: u32,
    pub created_at: String,
    pub schema_version: i64,
    pub encrypted: bool,
    pub files: Vec<BackupFileEntry>,
    #[serde(default)]
    pub excluded_files: Vec<String>,
    #[serde(default)]
    pub skipped_files: Vec<String>,
    pub manifest_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupVerifyReport {
    pub ok: bool,
    pub path: String,
    pub encrypted: bool,
    pub file_count: usize,
    pub schema_version: i64,
    pub manifest_sha256: String,
    pub db_integrity: String,
    #[serde(default)]
    pub excluded_files: Vec<String>,
    #[serde(default)]
    pub skipped_files: Vec<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfUpdateManifest {
    pub version: String,
    pub target: String,
    pub sha256: String,
    pub url: String,
    pub signature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfUpdateStatus {
    pub current_version: String,
    pub target: String,
    pub update_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    pub signature_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_sha256: Option<String>,
    pub rollback_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryStatus {
    pub sink_path: String,
    pub sink_exists: bool,
    pub sink_bytes: u64,
    pub sink_lines: usize,
    pub activity_entries: u64,
    pub redaction_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbEncryptionStatus {
    pub db_path: String,
    pub db_exists: bool,
    pub sqlcipher_compiled: bool,
    pub db_header_plaintext_sqlite: bool,
    #[serde(default)]
    pub kg_db_encrypted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cipher_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journal_mode: Option<String>,
    pub vault_backend: String,
    pub luks_helper_path: String,
    pub note: String,
}
