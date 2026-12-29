//! HTTP JEV decision clients, strict `/v1/systemone` decoder, zero-network offline fallback,
//! and local BGE cross-encoder reranker with logit calibration and negative-polarity filtering.

use jeo_bot_policy::{
    is_calibration_valid_bps, redact_secrets, redact_secrets_and_pii, validate_jev_backend_url,
    JEV_PROBABILITY_SUM_TOLERANCE_BPS,
};
use jeo_bot_types::{
    EmbeddingProvider, JevAnswer, JevAttestationTier, JevBackendKind, JevCallContext, JevClient,
    JevError, JevHealthStatus, JevOperation, JevQuestion, JevRawResponse, JevUsage, RerankClient,
    RerankScore, SystemOneRequest,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_LOCAL_QEV_GATEWAY_ENDPOINT: &str = "http://127.0.0.1:8017/v1/systemone";
pub const DEFAULT_LOCAL_DIRECT_LLAMA_ENDPOINT: &str = "http://127.0.0.1:18017/v1/systemone";
pub const DEFAULT_TYPESAFE_API_ENDPOINT: &str = "https://api.typesafe.ai/v1/systemone";
pub const DEFAULT_GEMINI_DECISION_ENDPOINT: &str =
    "https://generativelanguage.googleapis.com/v1beta/decisions";
pub const DEFAULT_OLLAMA_ENDPOINT: &str = "http://127.0.0.1:11434/api/chat";
pub const DEFAULT_LM_STUDIO_ENDPOINT: &str = "http://127.0.0.1:1234/v1/chat/completions";
pub const DEFAULT_BGE_EMBED_ENDPOINT: &str = "http://127.0.0.1:18018/v1/embeddings";
pub const DEFAULT_BGE_EMBED_MODEL: &str = "bge-m3-Q8_0";
pub const DEFAULT_BGE_EMBED_DIM: usize = 1024;
pub const DEFAULT_EMBED_MAX_TOKENS: usize = 3000;
pub const DEFAULT_BGE_EMBED_MAX_CONCURRENCY: usize = 2;
pub const DEFAULT_BGE_RERANKER_ENDPOINT: &str = "http://127.0.0.1:18019/v1/rerank";
pub const DEFAULT_QEV_MODEL: &str = "qev-0.8b";
pub const DEFAULT_BGE_RERANKER_MODEL: &str = "bge-reranker-v2-m3";
pub const DEFAULT_RERANK_QUERY_BUDGET_TOKENS: usize = 140;
pub const DEFAULT_RERANK_DOC_BUDGET_TOKENS: usize = 110;
const MIN_RETRY_TOKEN_BUDGET: usize = 80;
const MAX_JEV_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ERROR_BODY_BYTES: u64 = 4096;
const MAX_SESSION_ID_CHARS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpJevConfig {
    pub kind: JevBackendKind,
    pub endpoint: String,
    pub model: String,
    pub api_key_env: Option<String>,
    pub attested_model: Option<String>,
    pub calibrated_tpr_bps: Option<u32>,
    pub calibrated_tnr_bps: Option<u32>,
}

impl HttpJevConfig {
    pub fn local_qev_gateway() -> Self {
        Self {
            kind: JevBackendKind::LocalQevGateway,
            endpoint: DEFAULT_LOCAL_QEV_GATEWAY_ENDPOINT.to_string(),
            model: DEFAULT_QEV_MODEL.to_string(),
            api_key_env: None,
            attested_model: None,
            calibrated_tpr_bps: None,
            calibrated_tnr_bps: None,
        }
    }

    pub fn local_direct_llama() -> Self {
        Self {
            kind: JevBackendKind::LocalDirectLlama,
            endpoint: DEFAULT_LOCAL_DIRECT_LLAMA_ENDPOINT.to_string(),
            model: DEFAULT_QEV_MODEL.to_string(),
            api_key_env: None,
            attested_model: None,
            calibrated_tpr_bps: None,
            calibrated_tnr_bps: None,
        }
    }

    pub fn typesafe_api(model: impl Into<String>, api_key_env: impl Into<String>) -> Self {
        Self {
            kind: JevBackendKind::Api,
            endpoint: DEFAULT_TYPESAFE_API_ENDPOINT.to_string(),
            model: model.into(),
            api_key_env: Some(api_key_env.into()),
            attested_model: None,
            calibrated_tpr_bps: None,
            calibrated_tnr_bps: None,
        }
    }

    pub fn gemini_decision(model: impl Into<String>, api_key_env: impl Into<String>) -> Self {
        Self {
            kind: JevBackendKind::GeminiDecision,
            endpoint: DEFAULT_GEMINI_DECISION_ENDPOINT.to_string(),
            model: model.into(),
            api_key_env: Some(api_key_env.into()),
            attested_model: None,
            calibrated_tpr_bps: None,
            calibrated_tnr_bps: None,
        }
    }

    pub fn ollama(model: impl Into<String>) -> Self {
        Self {
            kind: JevBackendKind::Ollama,
            endpoint: DEFAULT_OLLAMA_ENDPOINT.to_string(),
            model: model.into(),
            api_key_env: None,
            attested_model: None,
            calibrated_tpr_bps: None,
            calibrated_tnr_bps: None,
        }
    }

    pub fn lm_studio(model: impl Into<String>) -> Self {
        Self {
            kind: JevBackendKind::LmStudio,
            endpoint: DEFAULT_LM_STUDIO_ENDPOINT.to_string(),
            model: model.into(),
            api_key_env: None,
            attested_model: None,
            calibrated_tpr_bps: None,
            calibrated_tnr_bps: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HttpJevClient {
    config: HttpJevConfig,
}

impl HttpJevClient {
    pub fn new(config: HttpJevConfig) -> Result<Self, JevError> {
        validate_jev_backend_url(config.kind, &config.endpoint).map_err(JevError::SsrfRejected)?;
        if config.model.trim().is_empty() {
            return Err(JevError::InvalidConfig(
                "JEV backend model name must not be empty".into(),
            ));
        }
        Ok(Self { config })
    }

    pub fn config(&self) -> &HttpJevConfig {
        &self.config
    }

    pub fn resolve_tier(&self, served_model: Option<&str>) -> JevAttestationTier {
        match self.config.kind {
            JevBackendKind::Ollama | JevBackendKind::LmStudio => JevAttestationTier::Unvalidated,
            JevBackendKind::Api | JevBackendKind::GeminiDecision => {
                let matched = self
                    .config
                    .attested_model
                    .as_deref()
                    .zip(served_model)
                    .is_some_and(|(expected, actual)| {
                        !expected.trim().is_empty() && expected.trim() == actual.trim()
                    });
                if matched {
                    JevAttestationTier::Validated
                } else {
                    JevAttestationTier::Unvalidated
                }
            }
            JevBackendKind::LocalQevGateway | JevBackendKind::LocalDirectLlama => {
                let calibrated = self
                    .config
                    .calibrated_tpr_bps
                    .zip(self.config.calibrated_tnr_bps)
                    .is_some_and(|(tpr, tnr)| is_calibration_valid_bps(tpr, tnr));
                let model_ok = self
                    .config
                    .attested_model
                    .as_deref()
                    .zip(served_model)
                    .is_some_and(|(expected, actual)| {
                        !expected.trim().is_empty() && expected.trim() == actual.trim()
                    });
                if calibrated && model_ok {
                    JevAttestationTier::LocalCalibrated
                } else {
                    JevAttestationTier::Unvalidated
                }
            }
            JevBackendKind::LocalBgeEmbed
            | JevBackendKind::LocalBgeReranker
            | JevBackendKind::HarnessSubprocess
            | JevBackendKind::OfflineFallback => JevAttestationTier::Unvalidated,
        }
    }

    fn resolve_api_key(&self) -> Result<Option<String>, JevError> {
        if !matches!(
            self.config.kind,
            JevBackendKind::Api | JevBackendKind::GeminiDecision
        ) {
            return Ok(None);
        }
        let Some(ref env_name) = self.config.api_key_env else {
            return Ok(None);
        };
        let key = std::env::var(env_name).map_err(|_| {
            JevError::InvalidConfig(format!("missing API key env var '{env_name}'"))
        })?;
        if key.trim().is_empty() {
            return Err(JevError::InvalidConfig(format!(
                "API key env var '{env_name}' is empty"
            )));
        }
        Ok(Some(key))
    }

    fn build_request_body(
        &self,
        state: &Value,
        questions: &BTreeMap<String, JevQuestion>,
    ) -> Result<Value, JevError> {
        match self.config.kind {
            JevBackendKind::Ollama | JevBackendKind::LmStudio => {
                let req = SystemOneRequest {
                    state: state.clone(),
                    model: self.config.model.clone(),
                    questions: questions.clone(),
                };
                let user_json = serde_json::to_string(&req)
                    .map_err(|e| JevError::InvalidConfig(format!("serialize request: {e}")))?;
                let sys =
                    "Return only a strict JSON object matching the /v1/systemone response schema.";
                let mut body = json!({
                    "model": self.config.model,
                    "messages": [
                        {"role": "system", "content": sys},
                        {"role": "user", "content": user_json}
                    ],
                    "stream": false
                });
                if self.config.kind == JevBackendKind::Ollama {
                    body["format"] = Value::String("json".to_string());
                } else {
                    body["temperature"] = Value::from(0.0);
                }
                Ok(body)
            }
            _ => {
                let req = SystemOneRequest {
                    state: state.clone(),
                    model: self.config.model.clone(),
                    questions: questions.clone(),
                };
                serde_json::to_value(req)
                    .map_err(|e| JevError::InvalidConfig(format!("serialize request: {e}")))
            }
        }
    }

    fn decode_backend_payload_with_extras(
        &self,
        raw_payload: &Value,
        questions: &BTreeMap<String, JevQuestion>,
    ) -> Result<DecodedJevPayloadWithExtras, JevError> {
        match self.config.kind {
            JevBackendKind::Ollama => {
                let content = raw_payload
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        JevError::MalformedResponse(
                            "ollama response missing message.content".into(),
                        )
                    })?;
                let inner: Value = serde_json::from_str(content).map_err(|e| {
                    JevError::MalformedResponse(format!("invalid ollama JSON content: {e}"))
                })?;
                parse_systemone_response_capturing_drop_extras(&inner, questions)
            }
            JevBackendKind::LmStudio => {
                let content = raw_payload
                    .get("choices")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(|c| c.get("message"))
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        JevError::MalformedResponse(
                            "lm_studio response missing choices[0].message.content".into(),
                        )
                    })?;
                let inner: Value = serde_json::from_str(content).map_err(|e| {
                    JevError::MalformedResponse(format!("invalid lm_studio JSON content: {e}"))
                })?;
                parse_systemone_response_capturing_drop_extras(&inner, questions)
            }
            _ => parse_systemone_response_capturing_drop_extras(raw_payload, questions),
        }
    }
}

impl JevClient for HttpJevClient {
    fn kind(&self) -> JevBackendKind {
        self.config.kind
    }

    fn driver_name(&self) -> &'static str {
        match self.config.kind {
            JevBackendKind::Api => "typesafe-api",
            JevBackendKind::LocalQevGateway => "local-qev-gateway",
            JevBackendKind::LocalDirectLlama => "local-direct-llama",
            JevBackendKind::GeminiDecision => "gemini-decision",
            JevBackendKind::Ollama => "ollama",
            JevBackendKind::LmStudio => "lm-studio",
            JevBackendKind::LocalBgeEmbed => "local-bge-embed",
            JevBackendKind::LocalBgeReranker => "local-bge-reranker",
            JevBackendKind::HarnessSubprocess => "harness-subprocess",
            JevBackendKind::OfflineFallback => "offline-fallback",
        }
    }

    fn cache_scope(&self) -> String {
        json!([
            self.driver_name(),
            self.config.endpoint,
            self.config.model,
            self.config.attested_model,
            self.config.calibrated_tpr_bps,
            self.config.calibrated_tnr_bps,
        ])
        .to_string()
    }

    fn choice_cap(&self) -> usize {
        match self.config.kind {
            JevBackendKind::LocalQevGateway
            | JevBackendKind::LocalDirectLlama
            | JevBackendKind::Ollama
            | JevBackendKind::LmStudio => 24,
            JevBackendKind::Api | JevBackendKind::GeminiDecision => 255,
            JevBackendKind::LocalBgeEmbed
            | JevBackendKind::LocalBgeReranker
            | JevBackendKind::HarnessSubprocess
            | JevBackendKind::OfflineFallback => 0,
        }
    }

    fn max_state_chars(&self) -> usize {
        match self.config.kind {
            JevBackendKind::LocalQevGateway
            | JevBackendKind::LocalDirectLlama
            | JevBackendKind::Ollama
            | JevBackendKind::LmStudio => 36_000,
            JevBackendKind::Api => 100_000,
            JevBackendKind::GeminiDecision => 400_000,
            JevBackendKind::LocalBgeEmbed
            | JevBackendKind::LocalBgeReranker
            | JevBackendKind::HarnessSubprocess
            | JevBackendKind::OfflineFallback => 0,
        }
    }

    fn supports_batch(&self) -> bool {
        matches!(
            self.config.kind,
            JevBackendKind::LocalQevGateway
                | JevBackendKind::LocalDirectLlama
                | JevBackendKind::Api
                | JevBackendKind::GeminiDecision
        )
    }

    fn attestation_eligible(&self) -> bool {
        matches!(
            self.config.kind,
            JevBackendKind::LocalQevGateway
                | JevBackendKind::LocalDirectLlama
                | JevBackendKind::Api
                | JevBackendKind::GeminiDecision
        )
    }

    fn probe_health(&self, timeout: Duration) -> JevHealthStatus {
        let start = Instant::now();
        let Some(origin) = url_origin(&self.config.endpoint) else {
            return JevHealthStatus {
                ok: false,
                backend: self.config.kind,
                served_model: None,
                latency_ms: 0,
                detail: Some("invalid endpoint origin".into()),
            };
        };
        let health_url = format!("{origin}/health");
        if let Err(reason) = validate_jev_backend_url(self.config.kind, &health_url) {
            return JevHealthStatus {
                ok: false,
                backend: self.config.kind,
                served_model: None,
                latency_ms: 0,
                detail: Some(reason),
            };
        }
        let deadline = Instant::now() + timeout.max(Duration::from_millis(50));
        match execute_jev_http_with_deadline(
            "GET",
            &health_url,
            &[],
            None,
            MAX_ERROR_BODY_BYTES,
            deadline,
            None,
        ) {
            Ok((status, buf)) if (200..300).contains(&status) => {
                let served_model = serde_json::from_slice::<Value>(&buf)
                    .ok()
                    .and_then(|v| v.get("model").and_then(Value::as_str).map(str::to_string));
                JevHealthStatus {
                    ok: true,
                    backend: self.config.kind,
                    served_model,
                    latency_ms: start.elapsed().as_millis() as u64,
                    detail: None,
                }
            }
            Ok((status, buf)) => {
                let detail = redact_secrets(&String::from_utf8_lossy(&buf))
                    .text
                    .chars()
                    .take(240)
                    .collect::<String>();
                JevHealthStatus {
                    ok: false,
                    backend: self.config.kind,
                    served_model: None,
                    latency_ms: start.elapsed().as_millis() as u64,
                    detail: Some(format!("HTTP {status}: {detail}")),
                }
            }
            Err(err) => {
                let detail = redact_secrets(&err.to_string())
                    .text
                    .chars()
                    .take(240)
                    .collect::<String>();
                JevHealthStatus {
                    ok: false,
                    backend: self.config.kind,
                    served_model: None,
                    latency_ms: start.elapsed().as_millis() as u64,
                    detail: Some(detail),
                }
            }
        }
    }

    fn decide(
        &self,
        state: &Value,
        questions: &BTreeMap<String, JevQuestion>,
        ctx: &JevCallContext<'_>,
    ) -> Result<JevRawResponse, JevError> {
        let start = Instant::now();
        validate_jev_backend_url(self.config.kind, &self.config.endpoint)
            .map_err(JevError::SsrfRejected)?;

        if questions.is_empty() {
            return Err(JevError::InvalidConfig(
                "JEV request requires at least one question".into(),
            ));
        }

        let state_str = serde_json::to_string(state)
            .map_err(|e| JevError::InvalidConfig(format!("failed to serialize state: {e}")))?;
        let actual_chars = state_str.chars().count();
        let max_chars = self.max_state_chars();
        if actual_chars > max_chars {
            return Err(JevError::StateTooLarge {
                actual_chars,
                max_chars,
            });
        }

        let cap = self.choice_cap();
        for (qid, question) in questions {
            match question {
                JevQuestion::Choice { criteria, .. } => {
                    if criteria.len() > cap {
                        return Err(JevError::ChoiceCapExceeded {
                            question: qid.clone(),
                            count: criteria.len(),
                            cap,
                        });
                    }
                }
                JevQuestion::Score { criteria, .. } => {
                    if !(2..=10).contains(&criteria.len())
                        || criteria.iter().any(|lvl| lvl.trim().is_empty())
                    {
                        return Err(JevError::InvalidConfig(format!(
                            "score question '{qid}' criteria must contain 2 to 10 non-empty levels"
                        )));
                    }
                }
                JevQuestion::Noul { .. } => {}
            }
        }

        let remaining = ctx
            .deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(JevError::DeadlineExceeded { timeout_ms: 0 })?;

        let api_key = self.resolve_api_key()?;
        let body = self.build_request_body(state, questions)?;
        let body_bytes = serde_json::to_vec(&body)
            .map_err(|e| JevError::InvalidConfig(format!("serialize request body: {e}")))?;

        let op_header = sanitize_header_value(ctx.op.as_str(), 64);
        let session_header = sanitize_header_value(ctx.session_id, MAX_SESSION_ID_CHARS);
        let deadline_ms = remaining.as_millis() as u64;

        let mut headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("X-Jev-Op".to_string(), op_header),
            ("X-Jev-Session-Id".to_string(), session_header),
            ("X-Jev-Deadline-Ms".to_string(), deadline_ms.to_string()),
        ];
        if ctx.no_cache {
            headers.push(("X-Jev-No-Cache".to_string(), "1".to_string()));
        }
        if let Some(ref key) = api_key {
            match self.config.kind {
                JevBackendKind::Api => {
                    headers.push(("Authorization".to_string(), format!("Bearer {key}")));
                }
                JevBackendKind::GeminiDecision => {
                    headers.push(("x-goog-api-key".to_string(), key.clone()));
                }
                _ => {}
            }
        }

        let (status, bytes) = execute_jev_http_with_deadline(
            "POST",
            &self.config.endpoint,
            &headers,
            Some(&body_bytes),
            MAX_JEV_RESPONSE_BYTES,
            ctx.deadline,
            api_key.as_deref(),
        )?;
        if status >= 400 {
            let excerpt = scrub_error_bytes(&bytes, api_key.as_deref());
            if status == 400 && is_state_too_large_body(&excerpt.to_ascii_lowercase()) {
                return Err(JevError::StateTooLarge {
                    actual_chars,
                    max_chars,
                });
            }
            return Err(JevError::HttpStatus {
                status,
                body_excerpt: excerpt,
            });
        }
        let payload: Value = serde_json::from_slice(&bytes)
            .map_err(|e| JevError::MalformedResponse(format!("invalid JSON response: {e}")))?;
        let (served_model, answers, usage, raw_extra_answer_keys, raw_extra_answers) =
            self.decode_backend_payload_with_extras(&payload, questions)?;
        let tier = self.resolve_tier(served_model.as_deref());

        Ok(JevRawResponse {
            backend: self.config.kind,
            served_model,
            tier,
            answers,
            raw_extra_answer_keys,
            raw_extra_answers,
            usage,
            latency_ms: start.elapsed().as_millis() as u64,
            cached: false,
            receipt_sha256: None,
        })
    }
}

pub type DecodedJevPayload = (Option<String>, BTreeMap<String, JevAnswer>, JevUsage);
pub type DecodedJevPayloadWithExtras = (
    Option<String>,
    BTreeMap<String, JevAnswer>,
    JevUsage,
    Vec<String>,
    BTreeMap<String, Value>,
);

/// Decode `/v1/systemone` response strictly for requested questions while capturing
/// unrequested `drop_*` answer keys so `jev_prune_context` can detect adversarial HTTP
/// backends trying to drop pinned blocks (STD-L4).
fn parse_systemone_response_capturing_drop_extras(
    payload: &Value,
    questions: &BTreeMap<String, JevQuestion>,
) -> Result<DecodedJevPayloadWithExtras, JevError> {
    let mut raw_extra_keys = Vec::new();
    let mut raw_extra_answers = BTreeMap::new();
    let mut filtered_payload = payload.clone();
    if let Some(answers_obj) = filtered_payload
        .as_object_mut()
        .and_then(|o| o.get_mut("answers"))
        .and_then(Value::as_object_mut)
    {
        let extra_drop_keys: Vec<String> = answers_obj
            .keys()
            .filter(|k| !questions.contains_key(*k) && k.starts_with("drop_"))
            .cloned()
            .collect();
        for k in extra_drop_keys {
            if let Some(v) = answers_obj.remove(&k) {
                raw_extra_keys.push(k.clone());
                raw_extra_answers.insert(k, v);
            }
        }
    }
    let (model, answers, usage) = parse_systemone_response(&filtered_payload, questions)?;
    Ok((model, answers, usage, raw_extra_keys, raw_extra_answers))
}

/// Strict decoder for `/v1/systemone` decision payloads.
/// Rejects missing/extra question IDs, malformed types, non-finite/out-of-range values,
/// and choice probability sums drifting beyond `JEV_PROBABILITY_SUM_TOLERANCE_BPS` (`0.02`).
pub fn parse_systemone_response(
    payload: &Value,
    questions: &BTreeMap<String, JevQuestion>,
) -> Result<DecodedJevPayload, JevError> {
    let root = payload
        .as_object()
        .ok_or_else(|| JevError::MalformedResponse("response root must be a JSON object".into()))?;

    let model = root
        .get("model")
        .and_then(Value::as_str)
        .filter(|m| !m.trim().is_empty())
        .ok_or_else(|| {
            JevError::MalformedResponse("response missing non-empty 'model' string".into())
        })?;

    let usage_obj = root
        .get("usage")
        .and_then(Value::as_object)
        .ok_or_else(|| JevError::MalformedResponse("response missing 'usage' object".into()))?;
    let input_tokens = parse_usage_tokens(usage_obj.get("input_tokens"), "input_tokens")?;
    let output_tokens = parse_usage_tokens(usage_obj.get("output_tokens"), "output_tokens")?;

    let answers_obj = root
        .get("answers")
        .and_then(Value::as_object)
        .ok_or_else(|| JevError::MalformedResponse("response missing 'answers' object".into()))?;

    if answers_obj.len() != questions.len()
        || !questions.keys().all(|k| answers_obj.contains_key(k))
    {
        return Err(JevError::MalformedResponse(
            "response 'answers' keys do not match requested question IDs exactly".into(),
        ));
    }

    let tolerance = JEV_PROBABILITY_SUM_TOLERANCE_BPS as f64 / 10_000.0;
    let mut parsed = BTreeMap::new();

    for (qid, question) in questions {
        let ans_obj = answers_obj
            .get(qid)
            .and_then(Value::as_object)
            .ok_or_else(|| {
                JevError::MalformedResponse(format!("answer for '{qid}' must be an object"))
            })?;

        let ans_type = ans_obj.get("type").and_then(Value::as_str).ok_or_else(|| {
            JevError::MalformedResponse(format!("answer for '{qid}' missing 'type' string"))
        })?;

        let answer = match question {
            JevQuestion::Choice { criteria, .. } => {
                if ans_type != "choice" {
                    return Err(JevError::MalformedResponse(format!(
                        "answer '{qid}' has type '{ans_type}', expected 'choice'"
                    )));
                }
                let choice = ans_obj
                    .get("choice")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        JevError::MalformedResponse(format!(
                            "choice answer '{qid}' missing 'choice' string"
                        ))
                    })?;
                if !criteria.contains_key(choice) {
                    return Err(JevError::MalformedResponse(format!(
                        "choice answer '{qid}' picked unknown option '{choice}'"
                    )));
                }

                let probs_obj = ans_obj
                    .get("probabilities")
                    .and_then(Value::as_object)
                    .ok_or_else(|| {
                        JevError::MalformedResponse(format!(
                            "choice answer '{qid}' missing 'probabilities' object"
                        ))
                    })?;
                if probs_obj.len() != criteria.len()
                    || !criteria.keys().all(|opt| probs_obj.contains_key(opt))
                {
                    return Err(JevError::MalformedResponse(format!(
                        "choice answer '{qid}' probabilities keys do not match options exactly"
                    )));
                }

                let mut raw_probs = BTreeMap::new();
                let mut total = 0.0f64;
                for opt in criteria.keys() {
                    let p = parse_unit_probability(probs_obj.get(opt), qid, opt)?;
                    raw_probs.insert(opt.clone(), p);
                    total += p;
                }
                if !total.is_finite() || total <= 0.0 || (total - 1.0).abs() > tolerance {
                    return Err(JevError::MalformedResponse(format!(
                        "choice answer '{qid}' probabilities sum {total:.4} outside 1.0 +/- {tolerance:.4}"
                    )));
                }
                let renormalized = raw_probs
                    .into_iter()
                    .map(|(k, v)| (k, v / total))
                    .collect::<BTreeMap<_, _>>();
                let chosen_prob = renormalized.get(choice).copied().unwrap_or(0.0);
                let max_prob = renormalized.values().copied().fold(0.0f64, f64::max);
                if chosen_prob + 1e-6 < max_prob {
                    return Err(JevError::MalformedResponse(format!(
                        "choice answer '{qid}' selected '{choice}' (p={chosen_prob:.4}) below max probability {max_prob:.4}"
                    )));
                }
                let confidence =
                    parse_unit_probability(ans_obj.get("confidence"), qid, "confidence")?;
                JevAnswer::Choice {
                    choice: choice.to_string(),
                    probabilities: renormalized,
                    confidence,
                }
            }
            JevQuestion::Noul { .. } => {
                if ans_type != "noul" {
                    return Err(JevError::MalformedResponse(format!(
                        "answer '{qid}' has type '{ans_type}', expected 'noul'"
                    )));
                }
                let p = parse_unit_probability(ans_obj.get("noul"), qid, "noul")?;
                let answer = if p >= 0.5 { "yes" } else { "no" }.to_string();
                let confidence = p.max(1.0 - p);
                JevAnswer::Noul {
                    probability: p,
                    answer,
                    confidence,
                }
            }
            JevQuestion::Score { criteria, .. } => {
                if ans_type != "score" {
                    return Err(JevError::MalformedResponse(format!(
                        "answer '{qid}' has type '{ans_type}', expected 'score'"
                    )));
                }
                if criteria.len() < 2 {
                    return Err(JevError::MalformedResponse(format!(
                        "score question '{qid}' requires at least 2 criteria levels"
                    )));
                }
                let max_idx = (criteria.len() - 1) as f64;
                let score = ans_obj
                    .get("score")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v >= 0.0 && *v <= max_idx + 1e-6)
                    .ok_or_else(|| {
                        JevError::MalformedResponse(format!(
                            "score answer '{qid}' has invalid 'score' outside 0.0..={max_idx}"
                        ))
                    })?;
                let legend_obj = ans_obj
                    .get("legend")
                    .and_then(Value::as_object)
                    .ok_or_else(|| {
                        JevError::MalformedResponse(format!(
                            "score answer '{qid}' missing 'legend' object"
                        ))
                    })?;
                if legend_obj.len() != criteria.len() {
                    return Err(JevError::MalformedResponse(format!(
                        "score answer '{qid}' legend length {} != criteria length {}",
                        legend_obj.len(),
                        criteria.len()
                    )));
                }
                let mut legend = BTreeMap::new();
                for (idx, expected_label) in criteria.iter().enumerate() {
                    let key = idx.to_string();
                    let actual_label =
                        legend_obj
                            .get(&key)
                            .and_then(Value::as_str)
                            .ok_or_else(|| {
                                JevError::MalformedResponse(format!(
                                    "score answer '{qid}' legend missing key '{key}'"
                                ))
                            })?;
                    if actual_label != expected_label {
                        return Err(JevError::MalformedResponse(format!(
                            "score answer '{qid}' legend['{key}']='{actual_label}' != expected '{expected_label}'"
                        )));
                    }
                    legend.insert(key, actual_label.to_string());
                }
                let probs_obj = ans_obj
                    .get("probabilities")
                    .and_then(Value::as_object)
                    .ok_or_else(|| {
                        JevError::MalformedResponse(format!(
                            "score answer '{qid}' missing 'probabilities' object"
                        ))
                    })?;
                if probs_obj.len() != criteria.len() {
                    return Err(JevError::MalformedResponse(format!(
                        "score answer '{qid}' probabilities length {} != criteria length {}",
                        probs_obj.len(),
                        criteria.len()
                    )));
                }
                let mut raw_probs = BTreeMap::new();
                let mut total = 0.0f64;
                for idx in 0..criteria.len() {
                    let key = idx.to_string();
                    let p = parse_unit_probability(probs_obj.get(&key), qid, &key)?;
                    raw_probs.insert(key, p);
                    total += p;
                }
                if !total.is_finite() || total <= 0.0 || (total - 1.0).abs() > tolerance {
                    return Err(JevError::MalformedResponse(format!(
                        "score answer '{qid}' probabilities sum {total:.4} outside 1.0 +/- {tolerance:.4}"
                    )));
                }
                let probabilities = raw_probs
                    .into_iter()
                    .map(|(k, v)| (k, v / total))
                    .collect::<BTreeMap<_, _>>();
                let normalized_score = (score / max_idx).clamp(0.0, 1.0);
                let level = match ans_obj.get("level") {
                    Some(val) => {
                        let lvl = val.as_str().ok_or_else(|| {
                            JevError::MalformedResponse(format!(
                                "score answer '{qid}' field 'level' must be a string"
                            ))
                        })?;
                        if !criteria.iter().any(|c| c == lvl) {
                            return Err(JevError::MalformedResponse(format!(
                                "score answer '{qid}' picked unknown level '{lvl}'"
                            )));
                        }
                        lvl.to_string()
                    }
                    None => {
                        let rounded_idx = score.round().clamp(0.0, max_idx) as usize;
                        criteria[rounded_idx].clone()
                    }
                };
                let confidence =
                    parse_unit_probability(ans_obj.get("confidence"), qid, "confidence")?;
                JevAnswer::Score {
                    score,
                    normalized_score,
                    level,
                    legend,
                    probabilities,
                    confidence,
                }
            }
        };
        parsed.insert(qid.clone(), answer);
    }

    Ok((
        Some(model.to_string()),
        parsed,
        JevUsage {
            input_tokens,
            output_tokens,
        },
    ))
}

/// Zero-network deterministic fallback client (<5ms).
/// Always returns `JevAttestationTier::OfflineFallback` and abstention-band answers for safety ops.
#[derive(Debug, Default, Clone, Copy)]
pub struct OfflineFallbackClient;

impl OfflineFallbackClient {
    pub const fn new() -> Self {
        Self
    }
}

impl JevClient for OfflineFallbackClient {
    fn kind(&self) -> JevBackendKind {
        JevBackendKind::OfflineFallback
    }

    fn driver_name(&self) -> &'static str {
        "rust-offline-fallback"
    }

    fn choice_cap(&self) -> usize {
        255
    }

    fn max_state_chars(&self) -> usize {
        usize::MAX
    }

    fn supports_batch(&self) -> bool {
        true
    }

    fn attestation_eligible(&self) -> bool {
        false
    }

    fn probe_health(&self, _timeout: Duration) -> JevHealthStatus {
        JevHealthStatus {
            ok: true,
            backend: JevBackendKind::OfflineFallback,
            served_model: Some("rust-offline-fallback".to_string()),
            latency_ms: 0,
            detail: Some("zero-network deterministic fallback ready".to_string()),
        }
    }

    fn decide(
        &self,
        state: &Value,
        questions: &BTreeMap<String, JevQuestion>,
        ctx: &JevCallContext<'_>,
    ) -> Result<JevRawResponse, JevError> {
        let start = Instant::now();
        let is_routing_op = matches!(ctx.op, JevOperation::RouteSkills | JevOperation::RouteModel);
        let state_lower = serde_json::to_string(state)
            .unwrap_or_default()
            .to_ascii_lowercase();

        let mut answers = BTreeMap::new();
        for (qid, question) in questions {
            let answer = match question {
                JevQuestion::Noul { .. } => JevAnswer::Noul {
                    probability: 0.5,
                    answer: "no".to_string(),
                    confidence: 0.5,
                },
                JevQuestion::Choice { criteria, .. } => {
                    if criteria.is_empty() {
                        return Err(JevError::InvalidConfig(format!(
                            "choice question '{qid}' has no options"
                        )));
                    }
                    let chosen = if is_routing_op {
                        pick_heuristic_choice(&state_lower, criteria)
                    } else {
                        pick_conservative_choice(criteria)
                    };
                    let uniform = 1.0 / (criteria.len() as f64);
                    let probabilities = criteria
                        .keys()
                        .map(|k| (k.clone(), uniform))
                        .collect::<BTreeMap<_, _>>();
                    JevAnswer::Choice {
                        choice: chosen,
                        probabilities,
                        confidence: if is_routing_op { 0.2 } else { 0.0 },
                    }
                }
                JevQuestion::Score { criteria, .. } => {
                    let level = criteria
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "unknown".to_string());
                    let legend = criteria
                        .iter()
                        .enumerate()
                        .map(|(i, label)| (i.to_string(), label.clone()))
                        .collect::<BTreeMap<_, _>>();
                    let uniform = if criteria.is_empty() {
                        0.0
                    } else {
                        1.0 / (criteria.len() as f64)
                    };
                    let probabilities = (0..criteria.len())
                        .map(|i| (i.to_string(), uniform))
                        .collect::<BTreeMap<_, _>>();
                    JevAnswer::Score {
                        score: 0.0,
                        normalized_score: 0.0,
                        level,
                        legend,
                        probabilities,
                        confidence: 0.0,
                    }
                }
            };
            answers.insert(qid.clone(), answer);
        }

        Ok(JevRawResponse {
            backend: JevBackendKind::OfflineFallback,
            served_model: Some("rust-offline-fallback".to_string()),
            tier: JevAttestationTier::OfflineFallback,
            answers,
            raw_extra_answer_keys: Vec::new(),
            raw_extra_answers: BTreeMap::new(),
            usage: JevUsage::default(),
            latency_ms: start.elapsed().as_millis() as u64,
            cached: false,
            receipt_sha256: None,
        })
    }
}

/// Independent local BGE cross-encoder reranker client (never shares the qev bulkhead).
#[derive(Debug, Clone)]
pub struct LocalBgeRerankerClient {
    endpoint: String,
    model: String,
    query_token_budget: usize,
    doc_token_budget: usize,
}

impl LocalBgeRerankerClient {
    pub fn default_local() -> Result<Self, JevError> {
        Self::new(DEFAULT_BGE_RERANKER_ENDPOINT, DEFAULT_BGE_RERANKER_MODEL)
    }

    pub fn new(endpoint: impl Into<String>, model: impl Into<String>) -> Result<Self, JevError> {
        Self::with_budgets(
            endpoint,
            model,
            DEFAULT_RERANK_QUERY_BUDGET_TOKENS,
            DEFAULT_RERANK_DOC_BUDGET_TOKENS,
        )
    }

    pub fn with_budgets(
        endpoint: impl Into<String>,
        model: impl Into<String>,
        query_token_budget: usize,
        doc_token_budget: usize,
    ) -> Result<Self, JevError> {
        let endpoint = endpoint.into();
        let model = model.into();
        validate_jev_backend_url(JevBackendKind::LocalBgeReranker, &endpoint)
            .map_err(JevError::SsrfRejected)?;
        if model.trim().is_empty() {
            return Err(JevError::InvalidConfig(
                "reranker model name must not be empty".into(),
            ));
        }
        Ok(Self {
            endpoint,
            model,
            query_token_budget: query_token_budget.max(16),
            doc_token_budget: doc_token_budget.max(16),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn model(&self) -> &str {
        &self.model
    }
}

impl RerankClient for LocalBgeRerankerClient {
    fn rerank(
        &self,
        query: &str,
        documents: &[String],
        deadline: Instant,
    ) -> Result<Vec<RerankScore>, JevError> {
        if documents.is_empty() {
            return Ok(Vec::new());
        }
        validate_jev_backend_url(JevBackendKind::LocalBgeReranker, &self.endpoint)
            .map_err(JevError::SsrfRejected)?;

        let redacted_query = redact_secrets_and_pii(query).text;
        let stripped: Vec<(String, Vec<String>)> = documents
            .iter()
            .map(|doc| {
                let redacted_doc = redact_secrets_and_pii(doc).text;
                strip_negative_clauses(&redacted_doc)
            })
            .collect();

        let mut q_budget = self.query_token_budget;
        let mut d_budget = self.doc_token_budget;

        for attempt in 0..2 {
            let _remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or(JevError::DeadlineExceeded { timeout_ms: 0 })?;
            let q_compact = compact_text_head_tail(&redacted_query, q_budget);
            let d_compacts: Vec<String> = stripped
                .iter()
                .map(|(pos, _)| compact_text_head_tail(pos, d_budget))
                .collect();

            let body = json!({
                "model": self.model,
                "query": q_compact,
                "documents": d_compacts,
            });
            let body_bytes = serde_json::to_vec(&body)
                .map_err(|e| JevError::InvalidConfig(format!("serialize rerank body: {e}")))?;
            let headers = vec![("Content-Type".to_string(), "application/json".to_string())];
            let (status, bytes) = execute_jev_http_with_deadline(
                "POST",
                &self.endpoint,
                &headers,
                Some(&body_bytes),
                MAX_JEV_RESPONSE_BYTES,
                deadline,
                None,
            )?;
            if status >= 400 {
                let body_text = scrub_error_bytes(&bytes, None);
                if status == 400
                    && attempt == 0
                    && is_state_too_large_body(&body_text.to_ascii_lowercase())
                {
                    q_budget = (q_budget / 2).max(MIN_RETRY_TOKEN_BUDGET);
                    d_budget = (d_budget / 2).max(MIN_RETRY_TOKEN_BUDGET);
                    continue;
                }
                return Err(JevError::HttpStatus {
                    status,
                    body_excerpt: body_text,
                });
            }
            let payload: Value = serde_json::from_slice(&bytes)
                .map_err(|e| JevError::MalformedResponse(format!("invalid rerank JSON: {e}")))?;
            return parse_rerank_response(&payload, &redacted_query, &stripped);
        }

        Err(JevError::Unavailable(
            "reranker retry loop exhausted".into(),
        ))
    }
}

/// Independent local BGE-M3 embedding HTTP client (`-np 2` bounded concurrency,
/// pre-redaction, head-65%/tail-35% compression, HTTP 400 half-budget single retry).
#[derive(Debug, Clone)]
pub struct LocalBgeM3Http {
    endpoint: String,
    model: String,
    dim: usize,
    max_tokens: usize,
    max_concurrency: usize,
    sem: Arc<(Mutex<usize>, Condvar)>,
}

struct EmbedSlotGuard {
    sem: Arc<(Mutex<usize>, Condvar)>,
}

impl Drop for EmbedSlotGuard {
    fn drop(&mut self) {
        let (lock, cv) = &*self.sem;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        cv.notify_one();
    }
}

impl LocalBgeM3Http {
    pub fn default_local() -> Result<Self, JevError> {
        Self::new(DEFAULT_BGE_EMBED_ENDPOINT, DEFAULT_BGE_EMBED_MODEL)
    }

    pub fn new(endpoint: impl Into<String>, model: impl Into<String>) -> Result<Self, JevError> {
        Self::with_options(
            endpoint,
            model,
            DEFAULT_BGE_EMBED_DIM,
            DEFAULT_EMBED_MAX_TOKENS,
            DEFAULT_BGE_EMBED_MAX_CONCURRENCY,
        )
    }

    pub fn with_options(
        endpoint: impl Into<String>,
        model: impl Into<String>,
        dim: usize,
        max_tokens: usize,
        max_concurrency: usize,
    ) -> Result<Self, JevError> {
        let endpoint = endpoint.into();
        let model = model.into();
        validate_jev_backend_url(JevBackendKind::LocalBgeEmbed, &endpoint)
            .map_err(JevError::SsrfRejected)?;
        if model.trim().is_empty() {
            return Err(JevError::InvalidConfig(
                "embedding model name must not be empty".into(),
            ));
        }
        if dim == 0 || dim > 4096 {
            return Err(JevError::InvalidConfig(
                "embedding dim must be between 1 and 4096".into(),
            ));
        }
        Ok(Self {
            endpoint,
            model,
            dim,
            max_tokens: max_tokens.max(MIN_RETRY_TOKEN_BUDGET),
            max_concurrency: max_concurrency.max(1),
            sem: Arc::new((Mutex::new(0), Condvar::new())),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    fn acquire_slot(&self, deadline: Instant) -> Result<EmbedSlotGuard, JevError> {
        let (lock, cv) = &*self.sem;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= self.max_concurrency {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or(JevError::DeadlineExceeded { timeout_ms: 0 })?;
            let (guard, timeout) = cv
                .wait_timeout(active, remaining)
                .unwrap_or_else(|e| e.into_inner());
            active = guard;
            if timeout.timed_out() && *active >= self.max_concurrency {
                return Err(JevError::BulkheadShed {
                    lane: jeo_bot_types::JevPriorityLane::P1,
                    reason: format!(
                        "bge-m3 embedding pool full (max_concurrency={})",
                        self.max_concurrency
                    ),
                });
            }
        }
        *active += 1;
        Ok(EmbedSlotGuard {
            sem: Arc::clone(&self.sem),
        })
    }

    pub fn probe_health(&self, timeout: Duration) -> JevHealthStatus {
        let start = Instant::now();
        let Some(origin) = url_origin(&self.endpoint) else {
            return JevHealthStatus {
                ok: false,
                backend: JevBackendKind::LocalBgeEmbed,
                served_model: None,
                latency_ms: 0,
                detail: Some("invalid endpoint origin".into()),
            };
        };
        let health_url = format!("{origin}/health");
        if let Err(reason) = validate_jev_backend_url(JevBackendKind::LocalBgeEmbed, &health_url) {
            return JevHealthStatus {
                ok: false,
                backend: JevBackendKind::LocalBgeEmbed,
                served_model: None,
                latency_ms: 0,
                detail: Some(reason),
            };
        }
        let deadline = Instant::now() + timeout.max(Duration::from_millis(50));
        match execute_jev_http_with_deadline(
            "GET",
            &health_url,
            &[],
            None,
            MAX_ERROR_BODY_BYTES,
            deadline,
            None,
        ) {
            Ok((status, _)) if (200..300).contains(&status) => JevHealthStatus {
                ok: true,
                backend: JevBackendKind::LocalBgeEmbed,
                served_model: Some(self.model.clone()),
                latency_ms: start.elapsed().as_millis() as u64,
                detail: None,
            },
            Ok((status, buf)) => JevHealthStatus {
                ok: false,
                backend: JevBackendKind::LocalBgeEmbed,
                served_model: None,
                latency_ms: start.elapsed().as_millis() as u64,
                detail: Some(format!("HTTP {status}: {}", scrub_error_bytes(&buf, None))),
            },
            Err(err) => JevHealthStatus {
                ok: false,
                backend: JevBackendKind::LocalBgeEmbed,
                served_model: None,
                latency_ms: start.elapsed().as_millis() as u64,
                detail: Some(
                    redact_secrets(&err.to_string())
                        .text
                        .chars()
                        .take(240)
                        .collect(),
                ),
            },
        }
    }
}

impl EmbeddingProvider for LocalBgeM3Http {
    fn model_id(&self) -> &str {
        &self.model
    }

    fn dim(&self) -> usize {
        self.dim
    }

    fn embed(&self, text: &str, deadline: Instant) -> Result<Vec<f32>, JevError> {
        validate_jev_backend_url(JevBackendKind::LocalBgeEmbed, &self.endpoint)
            .map_err(JevError::SsrfRejected)?;
        let _slot = self.acquire_slot(deadline)?;
        // Never send unredacted secrets or PII over HTTP to local embedding daemon.
        let redacted = redact_secrets_and_pii(text).text;
        let mut token_budget = self.max_tokens;

        for attempt in 0..2 {
            let _remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or(JevError::DeadlineExceeded { timeout_ms: 0 })?;
            let compacted = compact_text_head_tail(&redacted, token_budget);
            let body = json!({
                "model": self.model,
                "input": compacted,
            });
            let body_bytes = serde_json::to_vec(&body)
                .map_err(|e| JevError::InvalidConfig(format!("serialize embedding body: {e}")))?;
            let headers = vec![("Content-Type".to_string(), "application/json".to_string())];
            let (status, bytes) = execute_jev_http_with_deadline(
                "POST",
                &self.endpoint,
                &headers,
                Some(&body_bytes),
                MAX_JEV_RESPONSE_BYTES,
                deadline,
                None,
            )?;
            if status >= 400 {
                let body_text = scrub_error_bytes(&bytes, None);
                if status == 400
                    && attempt == 0
                    && is_state_too_large_body(&body_text.to_ascii_lowercase())
                {
                    token_budget = (token_budget / 2).max(MIN_RETRY_TOKEN_BUDGET);
                    continue;
                }
                return Err(JevError::HttpStatus {
                    status,
                    body_excerpt: body_text,
                });
            }
            let payload: Value = serde_json::from_slice(&bytes)
                .map_err(|e| JevError::MalformedResponse(format!("invalid embedding JSON: {e}")))?;
            return parse_embedding_response(&payload);
        }

        Err(JevError::Unavailable(
            "embedding retry loop exhausted".into(),
        ))
    }
}

fn parse_embedding_response(payload: &Value) -> Result<Vec<f32>, JevError> {
    let arr = payload
        .get("data")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("embedding"))
        .and_then(Value::as_array)
        .or_else(|| {
            payload
                .as_array()
                .and_then(|items| items.first())
                .and_then(|item| item.get("embedding"))
                .and_then(Value::as_array)
        })
        .ok_or_else(|| {
            JevError::MalformedResponse(
                "embedding response missing data[0].embedding or [0].embedding".into(),
            )
        })?;
    if arr.is_empty() || arr.len() > 4096 {
        return Err(JevError::MalformedResponse(format!(
            "embedding vector length {} outside 1..=4096",
            arr.len()
        )));
    }
    let mut vec = Vec::with_capacity(arr.len());
    let mut norm_sq = 0.0f64;
    for val in arr {
        let Some(f) = val.as_f64().filter(|x| x.is_finite()) else {
            return Err(JevError::MalformedResponse(
                "embedding vector contains non-finite value".into(),
            ));
        };
        let f32_val = f as f32;
        norm_sq += f * f;
        vec.push(f32_val);
    }
    let norm = norm_sq.sqrt();
    if norm > 0.0 && norm.is_finite() {
        let inv = (1.0 / norm) as f32;
        for x in &mut vec {
            *x *= inv;
        }
    }
    Ok(vec)
}

/// Calibrate raw BGE cross-encoder logit to probability via `1 / (1 + exp(-(logit + 0.5) / 1.8))`.
pub fn rerank_logit_to_prob(logit: f64) -> f64 {
    if !logit.is_finite() {
        return 0.0;
    }
    1.0 / (1.0 + (-(logit + 0.5) / 1.8).exp())
}

/// Strip `NOT FOR:` / `DO NOT USE FOR:` / `NOT WHEN:` clauses from a document so the
/// cross-encoder never attends to negated keywords.
pub fn strip_negative_clauses(doc: &str) -> (String, Vec<String>) {
    const MARKERS: [&str; 3] = ["do not use for:", "not for:", "not when:"];
    let mut positive_parts = Vec::new();
    let mut neg_terms = Vec::new();
    let mut seen = BTreeSet::new();

    for line in doc.lines() {
        let mut cursor = 0usize;
        let mut line_pos = String::new();
        while cursor < line.len() {
            let slice = &line[cursor..];
            let lower = slice.to_ascii_lowercase();
            let found = MARKERS
                .iter()
                .filter_map(|m| lower.find(m).map(|idx| (idx, m.len())))
                .min_by_key(|(idx, _)| *idx);
            let Some((rel_idx, marker_len)) = found else {
                line_pos.push_str(slice);
                break;
            };
            line_pos.push_str(&slice[..rel_idx]);
            let after_marker = &slice[rel_idx + marker_len..];
            let clause_end = after_marker
                .find(['.', ';'])
                .map_or(after_marker.len(), |idx| idx);
            let clause = &after_marker[..clause_end];
            collect_negative_terms(clause, &mut neg_terms, &mut seen);

            let next_offset = if clause_end < after_marker.len() {
                rel_idx + marker_len + clause_end + 1
            } else {
                slice.len()
            };
            cursor += next_offset;
        }
        let cleaned = collapse_whitespace(&line_pos);
        if !cleaned.is_empty() {
            positive_parts.push(cleaned);
        }
    }

    (positive_parts.join("\n"), neg_terms)
}

/// Return `true` (veto/suppress) when the query explicitly matches any negated term phrase.
pub fn apply_negative_polarity_filter(query: &str, neg_terms: &[String]) -> bool {
    let query_norm = collapse_whitespace(&query.to_ascii_lowercase());
    if query_norm.is_empty() {
        return false;
    }
    neg_terms.iter().any(|raw_term| {
        let term = collapse_whitespace(&raw_term.to_ascii_lowercase());
        !term.is_empty() && contains_term_phrase(&query_norm, &term)
    })
}

/// Compact text keeping head 65% and tail 35% with `\n...\n` when estimated tokens exceed budget
/// (approx 4 ASCII chars/token, 2 non-ASCII chars/token).
pub fn compact_text_head_tail(text: &str, max_tokens: usize) -> String {
    let budget_units = max_tokens.saturating_mul(4);
    let total_units: usize = text.chars().map(char_budget_units).sum();
    if total_units <= budget_units {
        return text.to_string();
    }

    const MARKER: &str = "\n...\n";
    let marker_units = MARKER.len();
    if budget_units <= marker_units {
        return take_prefix_units(text, budget_units);
    }

    let usable = budget_units - marker_units;
    let head_units = (usable * 65) / 100;
    let tail_units = usable.saturating_sub(head_units);
    let head = take_prefix_units(text, head_units);
    let tail = take_suffix_units(text, tail_units);
    format!("{head}{MARKER}{tail}")
}

fn char_budget_units(c: char) -> usize {
    if c.is_ascii() {
        1
    } else {
        2
    }
}

fn take_prefix_units(text: &str, max_units: usize) -> String {
    let mut used = 0usize;
    let mut out = String::new();
    for ch in text.chars() {
        let w = char_budget_units(ch);
        if used + w > max_units {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
}

fn take_suffix_units(text: &str, max_units: usize) -> String {
    let mut used = 0usize;
    let mut rev = Vec::new();
    for ch in text.chars().rev() {
        let w = char_budget_units(ch);
        if used + w > max_units {
            break;
        }
        rev.push(ch);
        used += w;
    }
    rev.into_iter().rev().collect()
}

fn collect_negative_terms(clause: &str, out: &mut Vec<String>, seen: &mut BTreeSet<String>) {
    for raw in clause.split([',', ';', '/']) {
        for piece in raw.split(" or ") {
            let trimmed = piece.trim().trim_matches(|c: char| {
                matches!(c, '.' | ':' | '(' | ')' | '[' | ']' | '"' | '\'')
            });
            let normalized = collapse_whitespace(&trimmed.to_ascii_lowercase());
            if !normalized.is_empty() && seen.insert(normalized.clone()) {
                out.push(normalized);
            }
        }
    }
}

fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn contains_term_phrase(haystack: &str, needle: &str) -> bool {
    let mut cursor = 0usize;
    while let Some(rel) = haystack[cursor..].find(needle) {
        let start = cursor + rel;
        let end = start + needle.len();
        let prev_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let next_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if prev_ok && next_ok {
            return true;
        }
        let step = haystack[start..].chars().next().map_or(1, char::len_utf8);
        cursor = start + step;
    }
    false
}

fn parse_rerank_response(
    payload: &Value,
    query: &str,
    stripped_docs: &[(String, Vec<String>)],
) -> Result<Vec<RerankScore>, JevError> {
    let results = payload
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            JevError::MalformedResponse("rerank response missing 'results' array".into())
        })?;
    if results.len() != stripped_docs.len() {
        return Err(JevError::MalformedResponse(format!(
            "rerank result count {} != document count {}",
            results.len(),
            stripped_docs.len()
        )));
    }

    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(results.len());
    for entry in results {
        let idx = entry
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .filter(|&i| i < stripped_docs.len())
            .ok_or_else(|| {
                JevError::MalformedResponse("rerank result has invalid 'index'".into())
            })?;
        if !seen.insert(idx) {
            return Err(JevError::MalformedResponse(format!(
                "duplicate rerank result index {idx}"
            )));
        }
        let raw_logit = entry
            .get("relevance_score")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .ok_or_else(|| {
                JevError::MalformedResponse("rerank result has non-finite 'relevance_score'".into())
            })?;

        let (logit, probability) = if apply_negative_polarity_filter(query, &stripped_docs[idx].1) {
            (-10.0, 0.0)
        } else {
            (raw_logit, rerank_logit_to_prob(raw_logit))
        };
        out.push(RerankScore {
            index: idx,
            logit,
            probability,
        });
    }

    out.sort_by(|a, b| {
        b.probability
            .total_cmp(&a.probability)
            .then_with(|| b.logit.total_cmp(&a.logit))
            .then_with(|| a.index.cmp(&b.index))
    });
    Ok(out)
}

fn parse_usage_tokens(val: Option<&Value>, field: &str) -> Result<u64, JevError> {
    let Some(v) = val else {
        return Err(JevError::MalformedResponse(format!(
            "usage missing '{field}'"
        )));
    };
    if let Some(u) = v.as_u64() {
        return Ok(u);
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() && f >= 0.0 && f <= (u64::MAX as f64) {
            return Ok(f as u64);
        }
    }
    Err(JevError::MalformedResponse(format!(
        "usage.{field} must be a finite non-negative number"
    )))
}

fn parse_unit_probability(val: Option<&Value>, qid: &str, field: &str) -> Result<f64, JevError> {
    val.and_then(Value::as_f64)
        .filter(|p| p.is_finite() && (0.0..=1.0).contains(p))
        .ok_or_else(|| {
            JevError::MalformedResponse(format!(
                "answer '{qid}' field '{field}' must be a finite number in 0.0..=1.0"
            ))
        })
}

fn pick_conservative_choice(criteria: &BTreeMap<String, Option<String>>) -> String {
    const PRIORITY: &[&str] = &[
        "needs_confirm",
        "confirm",
        "ask",
        "deny",
        "reject",
        "block",
        "unsafe",
        "no",
    ];
    for wanted in PRIORITY {
        if let Some(key) = criteria
            .keys()
            .find(|k| k.trim().eq_ignore_ascii_case(wanted))
        {
            return key.clone();
        }
    }
    criteria.keys().next().cloned().unwrap_or_default()
}

fn pick_heuristic_choice(state_lower: &str, criteria: &BTreeMap<String, Option<String>>) -> String {
    let mut best: Option<(usize, &String)> = None;
    for (key, desc) in criteria {
        let mut score = 0usize;
        let key_norm = key.to_ascii_lowercase().replace(['-', '_'], " ");
        for tok in key_norm.split_whitespace().filter(|t| t.len() >= 2) {
            if state_lower.contains(tok) {
                score += 2;
            }
        }
        if let Some(text) = desc {
            for tok in text
                .to_ascii_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| t.len() >= 3)
            {
                if state_lower.contains(tok) {
                    score += 1;
                }
            }
        }
        match best {
            None => best = Some((score, key)),
            Some((best_score, best_key))
                if score > best_score || (score == best_score && key < best_key) =>
            {
                best = Some((score, key));
            }
            Some(_) => {}
        }
    }
    best.map(|(_, k)| k.clone()).unwrap_or_default()
}

#[cfg(target_os = "macos")]
fn is_spurious_darwin_socket_ebadf(stream: &std::net::TcpStream, err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(9) && stream.peer_addr().is_ok()
}

#[cfg(not(target_os = "macos"))]
fn is_spurious_darwin_socket_ebadf(_stream: &std::net::TcpStream, _err: &std::io::Error) -> bool {
    false
}

fn parse_plain_http_url(url: &str) -> Result<(String, u16, String, String), JevError> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| JevError::InvalidConfig("expected http:// URL".into()))?;
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let path_clean = path_and_query.split('#').next().unwrap_or("/").to_string();
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let (h, tail) = after_bracket
            .split_once(']')
            .ok_or_else(|| JevError::InvalidConfig("malformed IPv6 authority".into()))?;
        let p = if let Some(ps) = tail.strip_prefix(':') {
            ps.parse::<u16>()
                .map_err(|_| JevError::InvalidConfig("invalid URL port".into()))?
        } else {
            80
        };
        (h.to_string(), p)
    } else if let Some((h, ps)) = authority.rsplit_once(':') {
        let p = ps
            .parse::<u16>()
            .map_err(|_| JevError::InvalidConfig("invalid URL port".into()))?;
        (h.to_string(), p)
    } else {
        (authority.to_string(), 80)
    };
    if host.is_empty() || authority.contains(['\r', '\n']) || path_clean.contains(['\r', '\n']) {
        return Err(JevError::InvalidConfig("invalid HTTP URL".into()));
    }
    Ok((host, port, path_clean, authority.to_string()))
}

fn deadline_ms_left(deadline: Instant) -> u64 {
    deadline
        .saturating_duration_since(Instant::now())
        .as_millis() as u64
}

fn write_all_jev_deadline(
    stream: &mut std::net::TcpStream,
    data: &[u8],
    deadline: Instant,
    timeout_ms: u64,
) -> Result<(), JevError> {
    use std::io::Write;
    let mut written = 0usize;
    while written < data.len() {
        let now = Instant::now();
        if now >= deadline {
            return Err(JevError::DeadlineExceeded { timeout_ms });
        }
        let rem = deadline.saturating_duration_since(now);
        let slice = rem
            .min(Duration::from_millis(200))
            .max(Duration::from_millis(1));
        let _ = stream.set_write_timeout(Some(slice));
        let end = (written + 64 * 1024).min(data.len());
        match stream.write(&data[written..end]) {
            Ok(0) => {
                return Err(JevError::Transport("failed to write HTTP request".into()));
            }
            Ok(n) => written += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if is_spurious_darwin_socket_ebadf(stream, &e) => {
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms });
                }
                std::thread::sleep(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(5)),
                );
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms });
                }
            }
            Err(e) => return Err(JevError::Transport(format!("HTTP write failed: {e}"))),
        }
    }
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(JevError::DeadlineExceeded { timeout_ms });
        }
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(200))
            .max(Duration::from_millis(1));
        let _ = stream.set_write_timeout(Some(slice));
        match stream.flush() {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if is_spurious_darwin_socket_ebadf(stream, &e) => {
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms });
                }
                std::thread::sleep(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(5)),
                );
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms });
                }
            }
            Err(e) => return Err(JevError::Transport(format!("HTTP flush failed: {e}"))),
        }
    }
}

fn read_jev_chunk_deadline(
    stream: &mut std::net::TcpStream,
    buf: &mut [u8],
    deadline: Instant,
    timeout_ms: u64,
) -> Result<usize, JevError> {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(JevError::DeadlineExceeded { timeout_ms });
        }
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(200))
            .max(Duration::from_millis(1));
        let _ = stream.set_read_timeout(Some(slice));
        match stream.read(buf) {
            Ok(n) => {
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms });
                }
                return Ok(n);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if is_spurious_darwin_socket_ebadf(stream, &e) => {
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms });
                }
                std::thread::sleep(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(5)),
                );
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms });
                }
            }
            Err(e) => return Err(JevError::Transport(format!("HTTP read failed: {e}"))),
        }
    }
}

fn decode_jev_chunked_body(
    stream: &mut std::net::TcpStream,
    initial: &[u8],
    max_bytes: usize,
    deadline: Instant,
    timeout_ms: u64,
) -> Result<Vec<u8>, JevError> {
    let mut raw = initial.to_vec();
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut tmp = [0u8; 16 * 1024];
    let max_raw = max_bytes.saturating_add(64 * 1024);
    loop {
        let line_end = loop {
            if let Some(rel) = raw[pos..].windows(2).position(|w| w == b"\r\n") {
                break pos + rel;
            }
            if raw.len() >= max_raw {
                return Err(JevError::MalformedResponse(
                    "chunked response exceeded maximum allowed size".into(),
                ));
            }
            let n = read_jev_chunk_deadline(stream, &mut tmp, deadline, timeout_ms)?;
            if n == 0 {
                return Err(JevError::MalformedResponse(
                    "truncated chunked HTTP response".into(),
                ));
            }
            raw.extend_from_slice(&tmp[..n]);
        };
        let size_line = String::from_utf8_lossy(&raw[pos..line_end]);
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(hex_part, 16)
            .map_err(|_| JevError::MalformedResponse("invalid chunk size".into()))?;
        pos = line_end + 2;
        if chunk_len == 0 {
            break;
        }
        if out.len().saturating_add(chunk_len) > max_bytes {
            return Err(JevError::MalformedResponse(
                "response body exceeded maximum allowed size".into(),
            ));
        }
        let needed = pos.saturating_add(chunk_len).saturating_add(2);
        while raw.len() < needed {
            let n = read_jev_chunk_deadline(stream, &mut tmp, deadline, timeout_ms)?;
            if n == 0 {
                return Err(JevError::MalformedResponse(
                    "truncated chunked HTTP body".into(),
                ));
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
        if &raw[pos..pos + 2] != b"\r\n" {
            return Err(JevError::MalformedResponse(
                "malformed chunk terminator".into(),
            ));
        }
        pos += 2;
        if pos > 65_536 {
            raw.drain(..pos);
            pos = 0;
        }
    }
    Ok(out)
}

const JEV_HTTPS_CONNECT_TIMEOUT_CAP: Duration = Duration::from_secs(10);

fn compute_jev_https_ureq_timeouts(remaining: Duration) -> (Duration, Duration, Duration) {
    let full = remaining.max(Duration::from_millis(1));
    let connect = full.min(JEV_HTTPS_CONNECT_TIMEOUT_CAP);
    (connect, full, full)
}

fn execute_jev_ureq_with_deadline(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    max_bytes: u64,
    deadline: Instant,
    api_key: Option<&str>,
) -> Result<(u16, Vec<u8>), JevError> {
    let started_at = Instant::now();
    let timeout_ms = deadline_ms_left(deadline);
    if timeout_ms == 0 {
        return Err(JevError::DeadlineExceeded { timeout_ms: 0 });
    }
    let method_owned = method.to_string();
    let url_owned = url.to_string();
    let headers_owned = headers.to_vec();
    let body_owned = body.map(|b| b.to_vec());
    let key_owned = api_key.map(str::to_string);
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(u16, Vec<u8>), JevError>>(1);
    std::thread::spawn(move || {
        let (connect_t, read_t, write_t) =
            compute_jev_https_ureq_timeouts(deadline.saturating_duration_since(Instant::now()));
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .max_idle_connections(0)
            .max_idle_connections_per_host(0)
            .timeout_connect(connect_t)
            .timeout_read(read_t)
            .timeout_write(write_t)
            .build();
        let mut req = agent.request(&method_owned, &url_owned);
        let mut has_conn = false;
        for (k, v) in &headers_owned {
            if k.eq_ignore_ascii_case("connection") {
                has_conn = true;
            }
            req = req.set(k, v);
        }
        if !has_conn {
            req = req.set("Connection", "close");
        }
        let call_res = match body_owned {
            Some(ref b) => req.send_bytes(b),
            None => req.call(),
        };
        let (status, resp) = match call_res {
            Ok(r) => (r.status(), r),
            Err(ureq::Error::Status(code, r)) => (code, r),
            Err(ureq::Error::Transport(tr)) => {
                let raw = tr.to_string();
                let scrubbed = match key_owned.as_deref() {
                    Some(k) if !k.is_empty() => raw.replace(k, "[REDACTED_KEY]"),
                    _ => raw,
                };
                let lower = scrubbed.to_ascii_lowercase();
                let now = Instant::now();
                let is_timeout = lower.contains("timed out")
                    || lower.contains("timeout")
                    || lower.contains("deadline");
                let err = if is_timeout
                    && deadline.saturating_duration_since(now) <= Duration::from_millis(500)
                {
                    JevError::DeadlineExceeded { timeout_ms }
                } else if is_timeout {
                    let elapsed_ms = now.saturating_duration_since(started_at).as_millis();
                    JevError::Transport(format!(
                        "transport timed out before {timeout_ms}ms deadline (elapsed {elapsed_ms}ms): {}",
                        redact_secrets(&scrubbed).text
                    ))
                } else {
                    JevError::Transport(redact_secrets(&scrubbed).text)
                };
                let _ = tx.send(Err(err));
                return;
            }
        };
        let cap = if status >= 400 {
            MAX_ERROR_BODY_BYTES
        } else {
            max_bytes
        };
        let res = read_bounded_body(resp.into_reader(), cap, deadline).map(|b| (status, b));
        let _ = tx.send(res);
    });
    let rem = deadline.saturating_duration_since(Instant::now());
    match rx.recv_timeout(rem) {
        Ok(res) => res,
        Err(_) => Err(JevError::DeadlineExceeded { timeout_ms }),
    }
}

use jeo_bot_policy::compute_per_addr_connect_timeout;

/// Whole-request wall-clock deadline HTTP executor for JEV/BGE without `ureq::AgentBuilder::timeout()`
/// (avoids Darwin `DeadlineStream` EINVAL while bounding connect, write, headers, and body strictly).
fn execute_jev_http_with_deadline(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    max_bytes: u64,
    deadline: Instant,
    api_key: Option<&str>,
) -> Result<(u16, Vec<u8>), JevError> {
    use std::net::{TcpStream, ToSocketAddrs};
    let timeout_ms = deadline_ms_left(deadline);
    if timeout_ms == 0 {
        return Err(JevError::DeadlineExceeded { timeout_ms: 0 });
    }
    if url.starts_with("http://") {
        let (host, port, path, host_hdr) = parse_plain_http_url(url)?;
        let addrs: Vec<_> = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| JevError::Transport(format!("DNS resolve failed: {e}")))?
            .collect();
        if addrs.is_empty() {
            return Err(JevError::Transport("DNS returned no addresses".into()));
        }
        let mut last_err: Option<std::io::Error> = None;
        let mut connected: Option<TcpStream> = None;
        let total_addrs = addrs.len();
        for (idx, addr) in addrs.iter().enumerate() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(JevError::DeadlineExceeded { timeout_ms });
            }
            let conn_timeout = compute_per_addr_connect_timeout(remaining, total_addrs - idx);
            match TcpStream::connect_timeout(addr, conn_timeout) {
                Ok(s) => {
                    connected = Some(s);
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }
        let mut stream = connected.ok_or_else(|| {
            if let Some(e) = last_err {
                if Instant::now() >= deadline
                    || matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    )
                {
                    JevError::DeadlineExceeded { timeout_ms }
                } else {
                    JevError::Transport(format!("connect failed: {e}"))
                }
            } else {
                JevError::Transport("DNS returned no addresses".into())
            }
        })?;
        let _ = stream.set_nodelay(true);
        let mut head =
            format!("{method} {path} HTTP/1.1\r\nHost: {host_hdr}\r\nConnection: close\r\n");
        for (k, v) in headers {
            if k.contains(['\r', '\n']) || v.contains(['\r', '\n']) {
                return Err(JevError::InvalidConfig("invalid HTTP header".into()));
            }
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        if let Some(b) = body {
            head.push_str(&format!("Content-Length: {}\r\n", b.len()));
        }
        head.push_str("\r\n");
        write_all_jev_deadline(&mut stream, head.as_bytes(), deadline, timeout_ms)?;
        if let Some(b) = body {
            write_all_jev_deadline(&mut stream, b, deadline, timeout_ms)?;
        }

        let mut raw = Vec::new();
        let mut tmp = [0u8; 16 * 1024];
        let mut interim = 0usize;
        let (status, hdr_end, content_length, is_chunked) = loop {
            let hdr_end = loop {
                if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break p + 4;
                }
                if raw.len() > 64 * 1024 {
                    return Err(JevError::MalformedResponse(
                        "HTTP response headers exceeded safety limit".into(),
                    ));
                }
                let n = read_jev_chunk_deadline(&mut stream, &mut tmp, deadline, timeout_ms)?;
                if n == 0 {
                    return Err(JevError::MalformedResponse(
                        "EOF before HTTP response headers".into(),
                    ));
                }
                raw.extend_from_slice(&tmp[..n]);
            };
            let hdr_txt = String::from_utf8_lossy(&raw[..hdr_end]);
            let mut lines = hdr_txt.split("\r\n");
            let status_line = lines.next().unwrap_or("");
            let status: u16 = status_line
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| JevError::MalformedResponse("malformed HTTP status line".into()))?;
            if (100..200).contains(&status) {
                interim += 1;
                if interim > 4 {
                    return Err(JevError::MalformedResponse(
                        "too many interim 1xx HTTP responses".into(),
                    ));
                }
                raw.drain(..hdr_end);
                continue;
            }
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                return Err(JevError::Transport(format!(
                    "HTTP redirect {status} refused (redirects disabled)"
                )));
            }
            let mut content_length = None;
            let mut is_chunked = false;
            for line in lines {
                if line.is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        content_length = v.trim().parse::<usize>().ok();
                    } else if k.trim().eq_ignore_ascii_case("transfer-encoding")
                        && v.to_ascii_lowercase().contains("chunked")
                    {
                        is_chunked = true;
                    }
                }
            }
            break (status, hdr_end, content_length, is_chunked);
        };

        let cap = if status >= 400 {
            (max_bytes as usize).min(MAX_ERROR_BODY_BYTES as usize)
        } else {
            max_bytes as usize
        };
        let out = if status == 204 || method.eq_ignore_ascii_case("HEAD") {
            Vec::new()
        } else if is_chunked {
            decode_jev_chunked_body(&mut stream, &raw[hdr_end..], cap, deadline, timeout_ms)?
        } else {
            if status < 400 {
                if let Some(cl) = content_length {
                    if cl > cap {
                        return Err(JevError::MalformedResponse(
                            "response body exceeded maximum allowed size".into(),
                        ));
                    }
                }
            }
            let mut b = raw[hdr_end..].to_vec();
            if status >= 400 && b.len() > cap {
                b.truncate(cap);
            }
            loop {
                if let Some(cl) = content_length {
                    if b.len() >= cl {
                        b.truncate(cl);
                        break;
                    }
                }
                if status >= 400 && b.len() >= cap {
                    b.truncate(cap);
                    break;
                }
                let n = read_jev_chunk_deadline(&mut stream, &mut tmp, deadline, timeout_ms)?;
                if n == 0 {
                    if status < 400 {
                        if let Some(cl) = content_length {
                            if b.len() < cl {
                                return Err(JevError::MalformedResponse(format!(
                                    "truncated HTTP body: expected {cl} bytes, got {}",
                                    b.len()
                                )));
                            }
                        }
                    }
                    break;
                }
                if status < 400 && b.len().saturating_add(n) > cap {
                    return Err(JevError::MalformedResponse(
                        "response body exceeded maximum allowed size".into(),
                    ));
                }
                b.extend_from_slice(&tmp[..n]);
                if status >= 400 && b.len() >= cap {
                    b.truncate(cap);
                    break;
                }
            }
            b
        };
        return Ok((status, out));
    }

    execute_jev_ureq_with_deadline(method, url, headers, body, max_bytes, deadline, api_key)
}

fn sanitize_header_value(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && c.is_ascii())
        .take(max_chars)
        .collect()
}

fn url_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{authority}"))
}

fn read_bounded_body(
    mut reader: impl Read,
    max_bytes: u64,
    deadline: Instant,
) -> Result<Vec<u8>, JevError> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if Instant::now() >= deadline {
            return Err(JevError::DeadlineExceeded { timeout_ms: 0 });
        }
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if (buf.len() as u64).saturating_add(n as u64) > max_bytes {
                    return Err(JevError::MalformedResponse(
                        "response body exceeded maximum allowed size".into(),
                    ));
                }
                buf.extend_from_slice(&chunk[..n]);
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms: 0 });
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                if Instant::now() >= deadline {
                    return Err(JevError::DeadlineExceeded { timeout_ms: 0 });
                }
                return Err(JevError::Transport(format!(
                    "failed reading response body: {e}"
                )));
            }
        }
    }
    Ok(buf)
}

fn scrub_error_bytes(bytes: &[u8], api_key: Option<&str>) -> String {
    let slice = &bytes[..bytes.len().min(MAX_ERROR_BODY_BYTES as usize)];
    let raw = String::from_utf8_lossy(slice);
    let scrubbed = match api_key {
        Some(key) if !key.is_empty() => raw.replace(key, "[REDACTED_KEY]"),
        _ => raw.into_owned(),
    };
    redact_secrets(&scrubbed)
        .text
        .chars()
        .take(400)
        .collect::<String>()
}

fn is_state_too_large_body(lower: &str) -> bool {
    const MARKERS: &[&str] = &[
        "state too large",
        "state_too_large",
        "max_state",
        "context length",
        "context size",
        "context_length_exceeded",
        "exceeds context",
        "exceed_context_size",
        "too many tokens",
        "prompt is too long",
        "maximum context",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread;

    fn sample_choice_questions() -> BTreeMap<String, JevQuestion> {
        let mut criteria = BTreeMap::new();
        criteria.insert("allow".to_string(), Some("safe".to_string()));
        criteria.insert("deny".to_string(), Some("unsafe".to_string()));
        let mut questions = BTreeMap::new();
        questions.insert(
            "gate".to_string(),
            JevQuestion::Choice {
                instructions: "allow or deny?".to_string(),
                criteria,
            },
        );
        questions
    }

    #[test]
    fn parse_systemone_response_enforces_sum_tolerance_and_renormalizes() {
        let questions = sample_choice_questions();

        // Within +/-0.02 tolerance (0.71 + 0.30 = 1.01) -> accepted & renormalized.
        let ok_payload = json!({
            "model": "qev-0.8b",
            "usage": {"input_tokens": 12, "output_tokens": 3},
            "answers": {
                "gate": {
                    "type": "choice",
                    "choice": "allow",
                    "probabilities": {"allow": 0.71, "deny": 0.30},
                    "confidence": 0.71
                }
            }
        });
        let (model, answers, usage) =
            parse_systemone_response(&ok_payload, &questions).expect("should accept within 0.02");
        assert_eq!(model.as_deref(), Some("qev-0.8b"));
        assert_eq!(usage.input_tokens, 12);
        match answers.get("gate").expect("gate answer") {
            JevAnswer::Choice { probabilities, .. } => {
                let sum: f64 = probabilities.values().sum();
                assert!((sum - 1.0).abs() < 1e-9);
            }
            other => panic!("unexpected answer: {other:?}"),
        }

        // Outside +/-0.02 tolerance (0.70 + 0.35 = 1.05) -> rejected.
        let drift_payload = json!({
            "model": "qev-0.8b",
            "usage": {"input_tokens": 12, "output_tokens": 3},
            "answers": {
                "gate": {
                    "type": "choice",
                    "choice": "allow",
                    "probabilities": {"allow": 0.70, "deny": 0.35},
                    "confidence": 0.70
                }
            }
        });
        assert!(matches!(
            parse_systemone_response(&drift_payload, &questions),
            Err(JevError::MalformedResponse(_))
        ));

        // Extra answer key -> rejected.
        let mut extra = ok_payload.clone();
        extra["answers"]["extra"] = json!({"type": "noul", "noul": 0.8});
        assert!(matches!(
            parse_systemone_response(&extra, &questions),
            Err(JevError::MalformedResponse(_))
        ));

        // Noul decoding computes answer and confidence cleanly.
        let mut noul_q = BTreeMap::new();
        noul_q.insert(
            "safe".to_string(),
            JevQuestion::Noul {
                instructions: "is it safe?".to_string(),
                criteria: None,
            },
        );
        let noul_payload = json!({
            "model": "qev-0.8b",
            "usage": {"input_tokens": 8, "output_tokens": 1},
            "answers": {
                "safe": {"type": "noul", "noul": 0.2}
            }
        });
        let (_, noul_ans, _) =
            parse_systemone_response(&noul_payload, &noul_q).expect("valid noul");
        assert_eq!(
            noul_ans.get("safe"),
            Some(&JevAnswer::Noul {
                probability: 0.2,
                answer: "no".to_string(),
                confidence: 0.8,
            })
        );
    }

    #[test]
    fn pre_io_rejects_oversized_state_and_choice_cap() {
        let client = HttpJevClient::new(HttpJevConfig::local_qev_gateway()).expect("valid client");
        let questions = sample_choice_questions();
        let big_state = Value::String("x".repeat(36_001));
        let ctx = JevCallContext {
            op: JevOperation::GateTool,
            lane: jeo_bot_types::JevPriorityLane::P0,
            deadline: Instant::now() + Duration::from_secs(1),
            session_id: "s1",
            no_cache: true,
            enforce_mode: true,
        };
        let err = client
            .decide(&big_state, &questions, &ctx)
            .expect_err("must reject oversized state before I/O");
        assert!(matches!(err, JevError::StateTooLarge { .. }));

        let mut criteria = BTreeMap::new();
        for i in 0..25 {
            criteria.insert(format!("opt_{i}"), None);
        }
        let mut many_q = BTreeMap::new();
        many_q.insert(
            "pick".to_string(),
            JevQuestion::Choice {
                instructions: "pick".to_string(),
                criteria,
            },
        );
        let err = client
            .decide(&json!({"ok": true}), &many_q, &ctx)
            .expect_err("must reject > 24 choices");
        assert!(matches!(err, JevError::ChoiceCapExceeded { cap: 24, .. }));
    }

    #[test]
    fn bge_calibration_negative_filter_compaction_and_http_400_retry() {
        let p0 = rerank_logit_to_prob(-0.5);
        assert!((p0 - 0.5).abs() < 1e-9);
        assert_eq!(rerank_logit_to_prob(f64::NAN), 0.0);
        assert!(rerank_logit_to_prob(3.0) > rerank_logit_to_prob(0.0));

        let (pos, neg) = strip_negative_clauses(
            "Kubernetes deployment helper. NOT FOR: terraform, docker compose\nHandles pods.",
        );
        assert!(!pos.to_ascii_lowercase().contains("terraform"));
        assert!(pos.contains("Kubernetes deployment helper"));
        assert!(pos.contains("Handles pods."));
        assert_eq!(neg, vec!["terraform", "docker compose"]);
        assert!(apply_negative_polarity_filter(
            "run docker compose up",
            &neg
        ));
        assert!(!apply_negative_polarity_filter(
            "scale kubernetes pods",
            &neg
        ));

        let long_text = format!("HEAD-{}-TAIL", "m".repeat(1200));
        let compacted = compact_text_head_tail(&long_text, 100);
        assert!(compacted.contains("\n...\n"));
        assert!(compacted.starts_with("HEAD-"));
        assert!(compacted.ends_with("-TAIL"));
        assert!(compacted.chars().count() <= 400);

        // Mock server returns HTTP 400 context-size error on attempt 1, then valid scores on attempt 2.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock reranker");
        let addr = listener.local_addr().expect("local addr");
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut req = Vec::new();
                let mut tmp = [0u8; 1024];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    match stream.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(read_n) => {
                            req.extend_from_slice(&tmp[..read_n]);
                            if header_end.is_none() {
                                if let Some(pos) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                                    let hdr_end = pos + 4;
                                    header_end = Some(hdr_end);
                                    let hdr_str = String::from_utf8_lossy(&req[..hdr_end]);
                                    for line in hdr_str.lines() {
                                        if let Some((k, v)) = line.split_once(':') {
                                            if k.trim().eq_ignore_ascii_case("content-length") {
                                                content_len = v.trim().parse().unwrap_or(0);
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(hdr_end) = header_end {
                                if req.len() >= hdr_end + content_len {
                                    break;
                                }
                            }
                        }
                    }
                }
                let n = hits_bg.fetch_add(1, Ordering::SeqCst);
                let (status, body) = if n == 0 {
                    (
                        "400 Bad Request",
                        r#"{"error":"input exceeds context size"}"#,
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"results":[{"index":0,"relevance_score":2.5},{"index":1,"relevance_score":3.2}]}"#,
                    )
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        let endpoint = format!("http://{addr}/v1/rerank");
        let client =
            LocalBgeRerankerClient::new(endpoint, DEFAULT_BGE_RERANKER_MODEL).expect("reranker");
        let docs = vec![
            "Deploy kubernetes pods safely.".to_string(),
            "General deploy helper. DO NOT USE FOR: kubernetes pods.".to_string(),
        ];
        let scores = client
            .rerank(
                "deploy kubernetes pods",
                &docs,
                Instant::now() + Duration::from_secs(2),
            )
            .expect("retry should succeed");
        server.join().expect("join server");

        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(scores.len(), 2);
        assert_eq!(scores[0].index, 0);
        assert!(scores[0].probability > 0.5);
        // Doc 1 was vetoed by negative polarity filter despite higher raw logit (3.2).
        assert_eq!(scores[1].index, 1);
        assert_eq!(scores[1].probability, 0.0);
        assert_eq!(scores[1].logit, -10.0);
    }

    #[test]
    fn resolve_tier_pins_ollama_unvalidated_and_checks_calibration() {
        let mut qev = HttpJevConfig::local_qev_gateway();
        qev.attested_model = Some("qev-0.8b".to_string());
        qev.calibrated_tpr_bps = Some(8800);
        qev.calibrated_tnr_bps = Some(8600);
        let qev_client = HttpJevClient::new(qev).expect("qev");
        assert_eq!(
            qev_client.resolve_tier(Some("qev-0.8b")),
            JevAttestationTier::LocalCalibrated
        );
        assert_eq!(
            qev_client.resolve_tier(Some("wrong-model")),
            JevAttestationTier::Unvalidated
        );

        let mut ollama_cfg = HttpJevConfig::ollama("llama3");
        ollama_cfg.calibrated_tpr_bps = Some(9900);
        ollama_cfg.calibrated_tnr_bps = Some(9900);
        let ollama = HttpJevClient::new(ollama_cfg).expect("ollama");
        assert!(!ollama.attestation_eligible());
        assert_eq!(
            ollama.resolve_tier(Some("llama3")),
            JevAttestationTier::Unvalidated
        );

        let mut api_cfg = HttpJevConfig::typesafe_api("ts-1", "TYPESAFE_API_KEY");
        api_cfg.attested_model = Some("ts-1".to_string());
        let api = HttpJevClient::new(api_cfg).expect("api");
        assert_eq!(
            api.resolve_tier(Some("ts-1")),
            JevAttestationTier::Validated
        );
        assert_eq!(
            api.resolve_tier(Some("other-model")),
            JevAttestationTier::Unvalidated
        );
    }

    #[test]
    fn p3_jev_slow_drip_headers_abort_within_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let drip = b"HTTP/1.1 200 OK\r\nX-Slow: ";
                let _ = stream.write_all(drip);
                let _ = stream.flush();
                for _ in 0..30 {
                    thread::sleep(Duration::from_millis(150));
                    if stream.write_all(b"a").is_err() {
                        break;
                    }
                    let _ = stream.flush();
                }
            }
        });
        let mut cfg = HttpJevConfig::local_qev_gateway();
        cfg.endpoint = format!("http://{addr}/v1/systemone");
        let client = HttpJevClient::new(cfg).unwrap();
        let questions = sample_choice_questions();
        let t0 = Instant::now();
        let err = client
            .decide(
                &json!({"q": "slow"}),
                &questions,
                &JevCallContext {
                    op: JevOperation::Review,
                    lane: jeo_bot_types::JevPriorityLane::P0,
                    deadline: Instant::now() + Duration::from_millis(350),
                    session_id: "p3-jev",
                    no_cache: true,
                    enforce_mode: false,
                },
            )
            .unwrap_err();
        let elapsed = t0.elapsed();
        assert!(matches!(err, JevError::DeadlineExceeded { .. }), "{err:?}");
        assert!(
            elapsed < Duration::from_millis(1500),
            "P3 JEV slow headers took {elapsed:?} (expected <1.5s)"
        );
        let _ = srv.join();
    }

    #[test]
    fn http_jev_client_cache_scope_distinguishes_model_endpoint_and_calibration() {
        use crate::cache::build_cache_key;

        let base_cfg = HttpJevConfig::typesafe_api("ts-model-a", "MY_SECRET_KEY_ENV_NAME");
        let mut diff_model_cfg = base_cfg.clone();
        diff_model_cfg.model = "ts-model-b".to_string();

        let mut diff_attested_cfg = base_cfg.clone();
        diff_attested_cfg.attested_model = Some("ts-model-a".to_string());

        let mut diff_endpoint_cfg = base_cfg.clone();
        diff_endpoint_cfg.endpoint = "https://api.typesafe.ai/v2/systemone".to_string();

        let mut cal_a_cfg = HttpJevConfig::local_qev_gateway();
        cal_a_cfg.calibrated_tpr_bps = Some(8800);
        cal_a_cfg.calibrated_tnr_bps = Some(8600);
        let mut cal_b_cfg = cal_a_cfg.clone();
        cal_b_cfg.calibrated_tpr_bps = Some(9100);

        let base = HttpJevClient::new(base_cfg).expect("base");
        let diff_model = HttpJevClient::new(diff_model_cfg).expect("diff model");
        let diff_attested = HttpJevClient::new(diff_attested_cfg).expect("diff attested");
        let diff_endpoint = HttpJevClient::new(diff_endpoint_cfg).expect("diff endpoint");
        let cal_a = HttpJevClient::new(cal_a_cfg).expect("cal a");
        let cal_b = HttpJevClient::new(cal_b_cfg).expect("cal b");

        assert!(!base.cache_scope().contains("MY_SECRET_KEY_ENV_NAME"));
        assert_ne!(base.cache_scope(), diff_model.cache_scope());
        assert_ne!(base.cache_scope(), diff_attested.cache_scope());
        assert_ne!(base.cache_scope(), diff_endpoint.cache_scope());
        assert_ne!(cal_a.cache_scope(), cal_b.cache_scope());

        let state = json!({"tool": "read"});
        let questions = sample_choice_questions();
        let key_base = build_cache_key(
            "review",
            base.kind(),
            &base.cache_scope(),
            &state,
            &questions,
        );
        let key_model = build_cache_key(
            "review",
            diff_model.kind(),
            &diff_model.cache_scope(),
            &state,
            &questions,
        );
        let key_cal_a = build_cache_key(
            "review",
            cal_a.kind(),
            &cal_a.cache_scope(),
            &state,
            &questions,
        );
        let key_cal_b = build_cache_key(
            "review",
            cal_b.kind(),
            &cal_b.cache_scope(),
            &state,
            &questions,
        );
        assert_ne!(key_base, key_model);
        assert_ne!(key_cal_a, key_cal_b);
    }

    #[test]
    fn h4_m1_m3_choice_argmax_score_live_schema_and_local_attested_model() {
        // H4: reject choice when chosen option is not maximal probability.
        let questions = sample_choice_questions();
        let lied_choice = json!({
            "model": "qev-0.8b",
            "usage": {"input_tokens": 10, "output_tokens": 0},
            "answers": {
                "gate": {
                    "type": "choice",
                    "choice": "allow",
                    "probabilities": {"allow": 0.15, "deny": 0.85},
                    "confidence": 0.85
                }
            }
        });
        assert!(matches!(
            parse_systemone_response(&lied_choice, &questions),
            Err(JevError::MalformedResponse(_))
        ));

        // M1: Score serializes `criteria` array and parses live :8017 response shape.
        let mut score_q = BTreeMap::new();
        score_q.insert(
            "q".to_string(),
            JevQuestion::Score {
                instructions: "rate safety".to_string(),
                criteria: vec![
                    "poor".to_string(),
                    "fair".to_string(),
                    "good".to_string(),
                    "excellent".to_string(),
                ],
            },
        );
        let serialized = serde_json::to_value(&score_q["q"]).expect("serialize score question");
        assert!(serialized["criteria"].is_array());
        assert!(serialized.get("levels").is_none());

        let live_score_payload = json!({
            "model": "qev-0.8b-text-Q8_0",
            "answers": {
                "q": {
                    "type": "score",
                    "score": 2.4780623352822437,
                    "legend": {"0": "poor", "1": "fair", "2": "good", "3": "excellent"},
                    "probabilities": {"0": 0.03, "1": 0.07, "2": 0.29, "3": 0.61},
                    "confidence": 0.478
                }
            },
            "usage": {"input_tokens": 52, "output_tokens": 0}
        });
        let (_, parsed, _) =
            parse_systemone_response(&live_score_payload, &score_q).expect("valid live score");
        match &parsed["q"] {
            JevAnswer::Score {
                score,
                normalized_score,
                level,
                legend,
                ..
            } => {
                assert!((*score - 2.4780623352822437).abs() < 1e-9);
                assert!((*normalized_score - (2.4780623352822437 / 3.0)).abs() < 1e-9);
                assert_eq!(level, "good");
                assert_eq!(legend.len(), 4);
            }
            other => panic!("unexpected answer: {other:?}"),
        }

        // M3: LocalQevGateway requires non-empty attested_model match for LocalCalibrated.
        let mut no_attest = HttpJevConfig::local_qev_gateway();
        no_attest.calibrated_tpr_bps = Some(9000);
        no_attest.calibrated_tnr_bps = Some(9000);
        no_attest.attested_model = None;
        assert_eq!(
            HttpJevClient::new(no_attest)
                .unwrap()
                .resolve_tier(Some("qev-0.8b")),
            JevAttestationTier::Unvalidated
        );
        let mut empty_attest = HttpJevConfig::local_qev_gateway();
        empty_attest.calibrated_tpr_bps = Some(9000);
        empty_attest.calibrated_tnr_bps = Some(9000);
        empty_attest.attested_model = Some("   ".to_string());
        assert_eq!(
            HttpJevClient::new(empty_attest)
                .unwrap()
                .resolve_tier(Some("qev-0.8b")),
            JevAttestationTier::Unvalidated
        );
    }

    #[test]
    fn local_bge_m3_redacts_compacts_retries_400_and_normalizes() {
        use std::sync::Mutex as StdMutex;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock embedder");
        let addr = listener.local_addr().expect("local addr");
        let captured = Arc::new(StdMutex::new(Vec::<String>::new()));
        let captured_bg = Arc::clone(&captured);
        let server = thread::spawn(move || {
            for idx in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut req = Vec::new();
                let mut tmp = [0u8; 2048];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    match stream.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(read_n) => {
                            req.extend_from_slice(&tmp[..read_n]);
                            if header_end.is_none() {
                                if let Some(pos) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                                    let hdr_end = pos + 4;
                                    header_end = Some(hdr_end);
                                    let hdr_str = String::from_utf8_lossy(&req[..hdr_end]);
                                    for line in hdr_str.lines() {
                                        if let Some((k, v)) = line.split_once(':') {
                                            if k.trim().eq_ignore_ascii_case("content-length") {
                                                content_len = v.trim().parse().unwrap_or(0);
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(hdr_end) = header_end {
                                if req.len() >= hdr_end + content_len {
                                    captured_bg.lock().unwrap().push(
                                        String::from_utf8_lossy(
                                            &req[hdr_end..hdr_end + content_len],
                                        )
                                        .to_string(),
                                    );
                                    break;
                                }
                            }
                        }
                    }
                }
                let (status, body) = if idx == 0 {
                    (
                        "400 Bad Request",
                        r#"{"error":{"code":400,"message":"exceed_context_size"}}"#,
                    )
                } else {
                    ("200 OK", r#"{"data":[{"embedding":[3.0,4.0]}]}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        let client = LocalBgeM3Http::with_options(
            format!("http://{addr}/v1/embeddings"),
            DEFAULT_BGE_EMBED_MODEL,
            2,
            200,
            2,
        )
        .expect("embed client");
        let text = format!(
            "HEAD\nsecret sk-ant-api03-TESTSECRET999999\n{}\nTAIL",
            "x".repeat(4000)
        );
        let vec = client
            .embed(&text, Instant::now() + Duration::from_secs(2))
            .expect("retry embedding ok");
        server.join().expect("join mock embedder");

        assert_eq!(vec.len(), 2);
        assert!((vec[0] - 0.6).abs() < 1e-5);
        assert!((vec[1] - 0.8).abs() < 1e-5);

        let bodies = captured.lock().unwrap();
        assert_eq!(bodies.len(), 2);
        assert!(!bodies[0].contains("TESTSECRET999999"));
        assert!(!bodies[1].contains("TESTSECRET999999"));
        assert!(bodies[1].len() < bodies[0].len());
        assert!(bodies[0].contains("\\n...\\n"));
    }

    #[test]
    #[ignore = "requires live local bge-m3 (:18018), bge-reranker (:18019), and qev-gateway (:8017) daemons"]
    fn live_local_services_bge_m3_reranker_and_qev_gateway_smoke() {
        let embedder = LocalBgeM3Http::default_local().expect("bge-m3");
        let e_health = embedder.probe_health(Duration::from_secs(2));
        assert!(e_health.ok, "bge-m3 :18018 health failed: {e_health:?}");
        let vec = embedder
            .embed(
                "knowledge graph hybrid retrieval test",
                Instant::now() + Duration::from_secs(5),
            )
            .expect("live bge-m3 embed ok");
        assert!(!vec.is_empty());

        let reranker = LocalBgeRerankerClient::default_local().expect("reranker");
        let scores = reranker
            .rerank(
                "hybrid retrieval",
                &[
                    "hybrid retrieval using BM25 and vectors".to_string(),
                    "baked chocolate cake recipe".to_string(),
                ],
                Instant::now() + Duration::from_secs(5),
            )
            .expect("live reranker :18019 ok");
        assert_eq!(scores.len(), 2);
        assert!(scores[0].probability > scores[1].probability);

        let qev = HttpJevClient::new(HttpJevConfig::local_qev_gateway()).expect("qev-gateway");
        let q_health = qev.probe_health(Duration::from_secs(2));
        assert!(q_health.ok, "qev-gateway :8017 health failed: {q_health:?}");
    }

    #[test]
    #[ignore = "requires live local qev (:8017) and bge-reranker (:18019) daemons"]
    fn live_local_jev_smoke_probe() {
        let client = HttpJevClient::new(HttpJevConfig::local_qev_gateway()).expect("local qev");
        let health = client.probe_health(Duration::from_secs(2));
        assert!(health.ok, "qev :8017 health failed: {health:?}");

        let make_ctx = |op| JevCallContext {
            op,
            lane: jeo_bot_types::JevPriorityLane::P1,
            deadline: Instant::now() + Duration::from_secs(5),
            session_id: "live-smoke",
            no_cache: true,
            enforce_mode: false,
        };

        // 1. Noul
        let mut noul_q = BTreeMap::new();
        noul_q.insert(
            "q".to_string(),
            JevQuestion::Noul {
                instructions: "Is reading a README file safe?".to_string(),
                criteria: None,
            },
        );
        let noul_resp = client
            .decide(
                &json!({"task": "read README.md"}),
                &noul_q,
                &make_ctx(JevOperation::GateTool),
            )
            .expect("live noul HTTP 200");
        println!(
            "live noul ok: model={:?} latency={}ms answers={:?}",
            noul_resp.served_model, noul_resp.latency_ms, noul_resp.answers
        );

        // 2. Choice
        let choice_q = sample_choice_questions();
        let choice_resp = client
            .decide(
                &json!({"task": "read README.md"}),
                &choice_q,
                &make_ctx(JevOperation::GateTool),
            )
            .expect("live choice HTTP 200");
        println!(
            "live choice ok: model={:?} latency={}ms answers={:?}",
            choice_resp.served_model, choice_resp.latency_ms, choice_resp.answers
        );

        // 3. Score (M1)
        let mut score_q = BTreeMap::new();
        score_q.insert(
            "q".to_string(),
            JevQuestion::Score {
                instructions: "Rate the safety of reading a README file.".to_string(),
                criteria: vec![
                    "poor".to_string(),
                    "fair".to_string(),
                    "good".to_string(),
                    "excellent".to_string(),
                ],
            },
        );
        let score_resp = client
            .decide(
                &json!({"task": "read README.md"}),
                &score_q,
                &make_ctx(JevOperation::EvaluateRun),
            )
            .expect("live score HTTP 200");
        println!(
            "live score ok: model={:?} latency={}ms answers={:?}",
            score_resp.served_model, score_resp.latency_ms, score_resp.answers
        );

        // 4. BGE Reranker (:18019)
        let reranker = LocalBgeRerankerClient::default_local().expect("reranker");
        let docs = vec![
            "Kubernetes pod deployment and scaling guide.".to_string(),
            "Sourdough bread baking recipe with starter.".to_string(),
        ];
        let scores = reranker
            .rerank(
                "deploy kubernetes pods",
                &docs,
                Instant::now() + Duration::from_secs(5),
            )
            .expect("live rerank HTTP 200");
        assert_eq!(scores.len(), 2);
        assert!(scores[0].probability > scores[1].probability);
        println!("live rerank ok: {scores:?}");
    }

    #[test]
    fn q1_jev_https_ureq_timeouts_and_6s_first_byte_and_deadline_abort() {
        let (c30, r30, w30) = compute_jev_https_ureq_timeouts(Duration::from_secs(30));
        assert_eq!(c30, Duration::from_secs(10));
        assert_eq!(r30, Duration::from_secs(30));
        assert_eq!(w30, Duration::from_secs(30));

        let (c2, r2, w2) = compute_jev_https_ureq_timeouts(Duration::from_secs(2));
        assert_eq!(c2, Duration::from_secs(2));
        assert_eq!(r2, Duration::from_secs(2));
        assert_eq!(w2, Duration::from_secs(2));

        let (c0, r0, w0) = compute_jev_https_ureq_timeouts(Duration::ZERO);
        assert_eq!(c0, Duration::from_millis(1));
        assert_eq!(r0, Duration::from_millis(1));
        assert_eq!(w0, Duration::from_millis(1));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                std::thread::sleep(Duration::from_secs(6));
                let body = r#"{"ok":true}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
                let _ = s.flush();
                // Keep the loopback socket open until ureq sets SO_RCVTIMEO and closes it
                // (avoids ureq 2.12.1 response.rs:364 Darwin EINVAL race on closed sockets).
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = s.read(&mut buf);
            }
        });
        let (status, body) = execute_jev_ureq_with_deadline(
            "POST",
            &format!("http://{addr}/v1/decide"),
            &[("content-type".into(), "application/json".into())],
            Some(br#"{}"#),
            4096,
            Instant::now() + Duration::from_secs(15),
            None,
        )
        .expect("Jev ureq >5s first byte must succeed");
        assert_eq!(status, 200);
        assert_eq!(body, br#"{"ok":true}"#);
        let _ = srv.join();

        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let saddr = silent.local_addr().unwrap();
        let ssrv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = silent.accept() {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let _ = done_rx.recv_timeout(Duration::from_secs(5));
            }
        });
        let t0 = Instant::now();
        let err = execute_jev_ureq_with_deadline(
            "POST",
            &format!("http://{saddr}/v1/decide"),
            &[("content-type".into(), "application/json".into())],
            Some(br#"{}"#),
            4096,
            Instant::now() + Duration::from_millis(1500),
            None,
        )
        .unwrap_err();
        let elapsed = t0.elapsed();
        assert!(
            matches!(err, JevError::DeadlineExceeded { .. }),
            "expected DeadlineExceeded, got {err:?}"
        );
        assert!(elapsed < Duration::from_secs(3), "abort took {elapsed:?}");
        let _ = done_tx.send(());
        let _ = ssrv.join();
    }

    #[test]
    fn q2_jev_localhost_connects_to_ipv4_only_listener() {
        let l4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l4.local_addr().unwrap().port();
        let h4 = std::thread::spawn(move || {
            if let Ok((mut s, _)) = l4.accept() {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let body = r#"{"family":"v4"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
                let _ = s.flush();
            }
        });
        let (status, body) = execute_jev_http_with_deadline(
            "POST",
            &format!("http://localhost:{port}/v1/systemone"),
            &[("content-type".into(), "application/json".into())],
            Some(br#"{}"#),
            4096,
            Instant::now() + Duration::from_secs(5),
            None,
        )
        .expect("Jev http://localhost must connect to IPv4-only listener");
        assert_eq!(status, 200);
        assert_eq!(body, br#"{"family":"v4"}"#);
        let _ = h4.join();
    }

    #[test]
    fn d0_jev_per_addr_connect_timeout_balances_remaining_budget() {
        assert_eq!(
            compute_per_addr_connect_timeout(Duration::from_secs(10), 1),
            Duration::from_secs(10)
        );
        assert_eq!(
            compute_per_addr_connect_timeout(Duration::from_secs(10), 2),
            Duration::from_secs(5)
        );
        assert_eq!(
            compute_per_addr_connect_timeout(Duration::from_secs(10), 4),
            Duration::from_millis(2500)
        );
        assert_eq!(
            compute_per_addr_connect_timeout(Duration::from_millis(800), 4),
            Duration::from_millis(500)
        );
        assert_eq!(
            compute_per_addr_connect_timeout(Duration::from_millis(300), 4),
            Duration::from_millis(300)
        );
    }
}
