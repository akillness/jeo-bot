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
            Self::LocalBgeReranker => "local_bge_reranker",
            Self::HarnessSubprocess => "harness_subprocess",
            Self::OfflineFallback => "offline_fallback",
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
