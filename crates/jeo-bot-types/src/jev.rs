//! Pure data contracts and backend traits for JEV (System-1) decision clients and rerankers.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevBackendKind {
    Api,
    LocalQevGateway,
    LocalDirectLlama,
    GeminiDecision,
    Ollama,
    LmStudio,
    LocalBgeEmbed,
    LocalBgeReranker,
    HarnessSubprocess,
    OfflineFallback,
}

impl JevBackendKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::LocalQevGateway => "local_qev_gateway",
            Self::LocalDirectLlama => "local_direct_llama",
            Self::GeminiDecision => "gemini_decision",
            Self::Ollama => "ollama",
            Self::LmStudio => "lm_studio",
            Self::LocalBgeEmbed => "local_bge_embed",
            Self::LocalBgeReranker => "local_bge_reranker",
            Self::HarnessSubprocess => "harness_subprocess",
            Self::OfflineFallback => "offline_fallback",
        }
    }

    pub fn is_decision_backend(self) -> bool {
        !matches!(self, Self::LocalBgeEmbed | Self::LocalBgeReranker)
    }

    pub const fn default_url(self) -> &'static str {
        match self {
            Self::Api => "https://api.typesafe.ai/v1/systemone",
            Self::LocalQevGateway => "http://127.0.0.1:8017/v1/systemone",
            Self::LocalDirectLlama => "http://127.0.0.1:8080/v1/systemone",
            Self::GeminiDecision => "https://generativelanguage.googleapis.com/v1beta",
            Self::Ollama => "http://127.0.0.1:11434/api/chat",
            Self::LmStudio => "http://127.0.0.1:1234/v1/chat/completions",
            Self::LocalBgeEmbed => "http://127.0.0.1:18018/v1/embeddings",
            Self::LocalBgeReranker => "http://127.0.0.1:18019/v1/rerank",
            Self::HarnessSubprocess | Self::OfflineFallback => "",
        }
    }

    pub const fn default_model(self) -> &'static str {
        match self {
            Self::Api => "jev-1",
            Self::LocalQevGateway => "qev-0.8b",
            Self::LocalDirectLlama => "qev-0.8b",
            Self::GeminiDecision => "gemini-2.5-flash",
            Self::Ollama => "llama3.2",
            Self::LmStudio => "default",
            Self::LocalBgeEmbed => "bge-m3",
            Self::LocalBgeReranker => "bge-reranker-v2-m3",
            Self::HarnessSubprocess | Self::OfflineFallback => "offline",
        }
    }

    pub fn parse_strict(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "api" | "typesafe" | "typesafe_api" => Some(Self::Api),
            "local_qev_gateway" | "local-qev-gateway" | "qev-gateway" | "qev" => {
                Some(Self::LocalQevGateway)
            }
            "local_direct_llama" | "local-direct-llama" | "llama" | "llama-cpp" => {
                Some(Self::LocalDirectLlama)
            }
            "gemini_decision" | "gemini-decision" | "gemini" => Some(Self::GeminiDecision),
            "ollama" => Some(Self::Ollama),
            "lm_studio" | "lm-studio" | "lmstudio" => Some(Self::LmStudio),
            "local_bge_embed" | "local-bge-embed" | "bge-embed" => Some(Self::LocalBgeEmbed),
            "local_bge_reranker" | "local-bge-reranker" | "bge-reranker" => {
                Some(Self::LocalBgeReranker)
            }
            "harness_subprocess" | "harness-subprocess" => Some(Self::HarnessSubprocess),
            "offline_fallback" | "offline-fallback" | "offline" => Some(Self::OfflineFallback),
            _ => None,
        }
    }
}

impl std::str::FromStr for JevBackendKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_strict(s).ok_or_else(|| {
            "invalid JEV backend (expected: api, local_qev_gateway, local_direct_llama, gemini_decision, ollama, lm_studio, local_bge_embed, local_bge_reranker, harness_subprocess, offline_fallback)"
                .to_string()
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevReviewOnError {
    #[default]
    Pass,
    Deny,
}

impl JevReviewOnError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Deny => "deny",
        }
    }
}

impl fmt::Display for JevReviewOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for JevReviewOnError {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pass" | "allow" | "open" => Ok(Self::Pass),
            "deny" | "block" | "closed" => Ok(Self::Deny),
            _ => Err("invalid review_on_error policy (expected: pass, deny)".to_string()),
        }
    }
}

impl fmt::Display for JevBackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevAttestationTier {
    OfflineFallback,
    Mock,
    Unvalidated,
    LocalCalibrated,
    Validated,
}

impl JevAttestationTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OfflineFallback => "offline_fallback",
            Self::Mock => "mock",
            Self::Unvalidated => "unvalidated",
            Self::LocalCalibrated => "local_calibrated",
            Self::Validated => "validated",
        }
    }
}

impl fmt::Display for JevAttestationTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevPriorityLane {
    P0 = 0,
    P1 = 1,
    P2 = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JevOperation {
    Review,
    GateTool,
    DecideAction,
    Moderate,
    RouteSkills,
    RouteModel,
    Rerank,
    PruneContext,
    EvaluateRun,
    ManageMemory,
    CalibrateJudge,
}

impl JevOperation {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Review => "review",
            Self::GateTool => "gate-tool",
            Self::DecideAction => "decide-action",
            Self::Moderate => "moderate",
            Self::RouteSkills => "route-skills",
            Self::RouteModel => "route-model",
            Self::Rerank => "rerank",
            Self::PruneContext => "prune-context",
            Self::EvaluateRun => "evaluate-run",
            Self::ManageMemory => "manage-memory",
            Self::CalibrateJudge => "calibrate-judge",
        }
    }

    pub const fn is_security_gated(self) -> bool {
        matches!(
            self,
            Self::Review | Self::GateTool | Self::DecideAction | Self::Moderate
        )
    }

    pub fn parse_strict(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "review" => Some(Self::Review),
            "gate-tool" => Some(Self::GateTool),
            "decide-action" => Some(Self::DecideAction),
            "moderate" => Some(Self::Moderate),
            "route-skills" => Some(Self::RouteSkills),
            "route-model" => Some(Self::RouteModel),
            "rerank" => Some(Self::Rerank),
            "prune-context" => Some(Self::PruneContext),
            "evaluate-run" => Some(Self::EvaluateRun),
            "manage-memory" => Some(Self::ManageMemory),
            "calibrate-judge" => Some(Self::CalibrateJudge),
            _ => None,
        }
    }
}

impl fmt::Display for JevOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum JevQuestion {
    Noul {
        instructions: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        criteria: Option<serde_json::Value>,
    },
    Choice {
        instructions: String,
        criteria: BTreeMap<String, Option<String>>,
    },
    Score {
        instructions: String,
        criteria: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemOneRequest {
    pub state: serde_json::Value,
    pub model: String,
    pub questions: BTreeMap<String, JevQuestion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum JevAnswer {
    Noul {
        probability: f64,
        answer: String,
        confidence: f64,
    },
    Choice {
        choice: String,
        probabilities: BTreeMap<String, f64>,
        confidence: f64,
    },
    Score {
        score: f64,
        #[serde(default)]
        normalized_score: f64,
        level: String,
        #[serde(default)]
        legend: BTreeMap<String, String>,
        #[serde(default)]
        probabilities: BTreeMap<String, f64>,
        confidence: f64,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevGateVerdict {
    Permit,
    ProposalOnly,
    NeedsConfirm,
    Reject,
    Unavailable,
}

impl JevGateVerdict {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Permit => "permit",
            Self::ProposalOnly => "proposal_only",
            Self::NeedsConfirm => "needs_confirm",
            Self::Reject => "reject",
            Self::Unavailable => "unavailable",
        }
    }
}

impl fmt::Display for JevGateVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct JevCallContext<'a> {
    pub op: JevOperation,
    pub lane: JevPriorityLane,
    pub deadline: Instant,
    pub session_id: &'a str,
    pub no_cache: bool,
    pub enforce_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JevRawResponse {
    pub backend: JevBackendKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_model: Option<String>,
    pub tier: JevAttestationTier,
    pub answers: BTreeMap<String, JevAnswer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raw_extra_answer_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub raw_extra_answers: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub usage: JevUsage,
    pub latency_ms: u64,
    #[serde(default)]
    pub cached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevHealthStatus {
    pub ok: bool,
    pub backend: JevBackendKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_model: Option<String>,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RerankScore {
    pub index: usize,
    pub logit: f64,
    pub probability: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JevError {
    InvalidConfig(String),
    SsrfRejected(String),
    StateTooLarge {
        actual_chars: usize,
        max_chars: usize,
    },
    ChoiceCapExceeded {
        question: String,
        count: usize,
        cap: usize,
    },
    BulkheadShed {
        lane: JevPriorityLane,
        reason: String,
    },
    CircuitOpen {
        backend: JevBackendKind,
        retry_after_secs: u64,
    },
    DeadlineExceeded {
        timeout_ms: u64,
    },
    HttpStatus {
        status: u16,
        body_excerpt: String,
    },
    MalformedResponse(String),
    Transport(String),
    Unavailable(String),
}

impl fmt::Display for JevError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid JEV config: {msg}"),
            Self::SsrfRejected(msg) => write!(f, "JEV SSRF policy rejected endpoint: {msg}"),
            Self::StateTooLarge {
                actual_chars,
                max_chars,
            } => write!(
                f,
                "JEV state too large ({actual_chars} chars > max {max_chars})"
            ),
            Self::ChoiceCapExceeded {
                question,
                count,
                cap,
            } => write!(
                f,
                "JEV choice cap exceeded for '{question}' ({count} > cap {cap})"
            ),
            Self::BulkheadShed { lane, reason } => {
                write!(f, "JEV bulkhead shed request on lane {lane:?}: {reason}")
            }
            Self::CircuitOpen {
                backend,
                retry_after_secs,
            } => write!(
                f,
                "JEV circuit open for backend {backend} (retry after {retry_after_secs}s)"
            ),
            Self::DeadlineExceeded { timeout_ms } => {
                write!(f, "JEV deadline exceeded ({timeout_ms}ms)")
            }
            Self::HttpStatus {
                status,
                body_excerpt,
            } => write!(f, "JEV HTTP status {status}: {body_excerpt}"),
            Self::MalformedResponse(msg) => write!(f, "malformed JEV response: {msg}"),
            Self::Transport(msg) => write!(f, "JEV transport error: {msg}"),
            Self::Unavailable(msg) => write!(f, "JEV backend unavailable: {msg}"),
        }
    }
}

impl std::error::Error for JevError {}

pub trait JevClient: Send + Sync {
    fn kind(&self) -> JevBackendKind;
    fn driver_name(&self) -> &'static str;
    fn cache_scope(&self) -> String {
        self.driver_name().to_string()
    }
    fn choice_cap(&self) -> usize;
    fn max_state_chars(&self) -> usize;
    fn supports_batch(&self) -> bool;
    fn attestation_eligible(&self) -> bool;
    fn probe_health(&self, timeout: Duration) -> JevHealthStatus;
    fn decide(
        &self,
        state: &serde_json::Value,
        questions: &BTreeMap<String, JevQuestion>,
        ctx: &JevCallContext<'_>,
    ) -> Result<JevRawResponse, JevError>;
}

pub trait RerankClient: Send + Sync {
    fn rerank(
        &self,
        query: &str,
        documents: &[String],
        deadline: Instant,
    ) -> Result<Vec<RerankScore>, JevError>;
}

pub trait EmbeddingProvider: Send + Sync {
    fn model_id(&self) -> &str;
    fn dim(&self) -> usize;
    fn embed(&self, text: &str, deadline: Instant) -> Result<Vec<f32>, JevError>;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevRuntimeMode {
    #[default]
    Off,
    Shadow,
    Advisory,
    Enforce,
}

impl JevRuntimeMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Shadow => "shadow",
            Self::Advisory => "advisory",
            Self::Enforce => "enforce",
        }
    }
}

impl fmt::Display for JevRuntimeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for JevRuntimeMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "shadow" => Ok(Self::Shadow),
            "advisory" => Ok(Self::Advisory),
            "enforce" => Ok(Self::Enforce),
            other => Err(format!(
                "invalid JEV mode '{other}' (expected: off, shadow, advisory, enforce)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuaConfigFile {
    #[serde(default = "default_cua_config_version")]
    pub version: u32,
    /// Disabled by default; explicit opt-in required.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_cua_allowed_actions")]
    pub allowed_actions: Vec<String>,
    #[serde(default = "default_cua_max_actions_per_min")]
    pub max_actions_per_min: u32,
    #[serde(default = "default_cua_max_steps")]
    pub max_steps: u32,
    #[serde(default = "default_cua_max_repeats")]
    pub max_repeats: u32,
    #[serde(default = "default_cua_true")]
    pub require_jev_p0_enforce: bool,
    #[serde(default = "default_cua_true")]
    pub require_hitl_for_sensitive: bool,
}

const fn default_cua_config_version() -> u32 {
    1
}

const fn default_cua_max_actions_per_min() -> u32 {
    30
}

const fn default_cua_max_steps() -> u32 {
    16
}

const fn default_cua_max_repeats() -> u32 {
    3
}

const fn default_cua_true() -> bool {
    true
}

fn default_cua_allowed_actions() -> Vec<String> {
    [
        "screenshot",
        "wait",
        "screen_info",
        "move",
        "scroll",
        "click",
        "double_click",
        "drag",
        "type",
        "keypress",
        "paste",
        "navigate",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

impl Default for CuaConfigFile {
    fn default() -> Self {
        Self {
            version: default_cua_config_version(),
            enabled: false,
            allowed_actions: default_cua_allowed_actions(),
            max_actions_per_min: default_cua_max_actions_per_min(),
            max_steps: default_cua_max_steps(),
            max_repeats: default_cua_max_repeats(),
            require_jev_p0_enforce: default_cua_true(),
            require_hitl_for_sensitive: default_cua_true(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevBackendEndpointConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevConfigFile {
    #[serde(default = "default_jev_config_version")]
    pub version: u32,
    #[serde(default)]
    pub mode: JevRuntimeMode,
    #[serde(default)]
    pub op_modes: BTreeMap<String, JevRuntimeMode>,
    #[serde(default = "default_qev_gateway_url")]
    pub qev_gateway_url: String,
    #[serde(default = "default_bge_embed_url")]
    pub bge_embed_url: String,
    #[serde(default = "default_bge_reranker_url")]
    pub bge_reranker_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attested_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibrated_tpr_bps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibrated_tnr_bps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<JevBackendKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub backend_configs: BTreeMap<JevBackendKind, JevBackendEndpointConfig>,
    #[serde(default)]
    pub review_on_error: JevReviewOnError,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback_backends: Vec<JevBackendKind>,
    #[serde(default)]
    pub cua: CuaConfigFile,
}

const fn default_jev_config_version() -> u32 {
    1
}

fn default_qev_gateway_url() -> String {
    "http://127.0.0.1:8017/v1/systemone".to_string()
}

fn default_bge_embed_url() -> String {
    "http://127.0.0.1:18018/v1/embeddings".to_string()
}

fn default_bge_reranker_url() -> String {
    "http://127.0.0.1:18019/v1/rerank".to_string()
}

impl Default for JevConfigFile {
    fn default() -> Self {
        Self {
            version: default_jev_config_version(),
            mode: JevRuntimeMode::Off,
            op_modes: BTreeMap::new(),
            qev_gateway_url: default_qev_gateway_url(),
            bge_embed_url: default_bge_embed_url(),
            bge_reranker_url: default_bge_reranker_url(),
            attested_model: None,
            calibrated_tpr_bps: None,
            calibrated_tnr_bps: None,
            backend: None,
            backend_url: None,
            backend_model: None,
            api_key_env: None,
            backend_configs: BTreeMap::new(),
            review_on_error: JevReviewOnError::Pass,
            fallback_backends: Vec::new(),
            cua: CuaConfigFile::default(),
        }
    }
}

impl JevConfigFile {
    pub fn mode_for_op(&self, op: JevOperation) -> JevRuntimeMode {
        self.op_modes.get(op.as_str()).copied().unwrap_or(self.mode)
    }

    /// Return the isolated endpoint configuration for `kind`.
    /// Never leaks another backend's URL, model, or API key env var across switches or fallbacks (S-M8).
    pub fn endpoint_config_for(&self, kind: JevBackendKind) -> JevBackendEndpointConfig {
        let mut out = if let Some(cfg) = self.backend_configs.get(&kind) {
            cfg.clone()
        } else if self.backend == Some(kind) {
            JevBackendEndpointConfig {
                url: self.backend_url.clone(),
                model: self.backend_model.clone(),
                api_key_env: self.api_key_env.clone(),
            }
        } else {
            JevBackendEndpointConfig::default()
        };
        if out.url.as_deref().is_none_or(|s| s.trim().is_empty()) {
            out.url = match kind {
                JevBackendKind::LocalQevGateway => Some(self.qev_gateway_url.clone()),
                JevBackendKind::LocalBgeEmbed => Some(self.bge_embed_url.clone()),
                JevBackendKind::LocalBgeReranker => Some(self.bge_reranker_url.clone()),
                other => {
                    let d = other.default_url();
                    (!d.is_empty()).then(|| d.to_string())
                }
            };
        }
        if out.model.as_deref().is_none_or(|s| s.trim().is_empty()) {
            let d = kind.default_model();
            if !d.is_empty() && d != "offline" {
                out.model = Some(d.to_string());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jev_types_roundtrip_and_ordering() {
        assert!(JevAttestationTier::OfflineFallback < JevAttestationTier::Mock);
        assert!(JevAttestationTier::Mock < JevAttestationTier::Unvalidated);
        assert!(JevAttestationTier::Unvalidated < JevAttestationTier::LocalCalibrated);
        assert!(JevAttestationTier::LocalCalibrated < JevAttestationTier::Validated);
        assert!(JevPriorityLane::P0 < JevPriorityLane::P1);
        assert!(JevPriorityLane::P1 < JevPriorityLane::P2);

        let mut criteria = BTreeMap::new();
        criteria.insert("allow".to_string(), Some("safe action".to_string()));
        criteria.insert("deny".to_string(), None);
        let q = JevQuestion::Choice {
            instructions: "pick one".to_string(),
            criteria,
        };
        let encoded = serde_json::to_string(&q).expect("serialize");
        assert!(encoded.contains("\"type\":\"choice\""));
        let decoded: JevQuestion = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, q);

        let err = JevError::CircuitOpen {
            backend: JevBackendKind::LocalQevGateway,
            retry_after_secs: 30,
        };
        assert!(err.to_string().contains("local_qev_gateway"));
        let _: &dyn std::error::Error = &err;
    }
}
