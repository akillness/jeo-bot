//! Universal signed webhook engine policy:
//! - Shared rule matcher (`where`, `contains`, `pick`, `subject-from`, `subject`)
//!   with `#[serde(deny_unknown_fields)]` dropping/rejecting unknown fields
//! - Prototype-pollution guards (`__proto__`, `prototype`, `constructor`)
//! - Strict bounds (maxWhere=8, maxValues=10, maxPick=12, maxPath=200, maxValue=200,
//!   maxSubject=256, maxRuleBytes=2560, JSON depth<=128, nodes<=100_000)
//! - Pure-Rust constant-time HMAC-SHA256 verification across all 6 adapters
//!   (`standard`, `github`, `sentry`, `linear`, `pagerduty`, `stripe`)
//! - Scrubbed envelope & quoted untrusted fencing (`<= 4096` chars) + spoof-field rejection

use crate::env_filter::redact_secrets;
use crate::policy_gate::WEBHOOK_REPLAY_WINDOW_SECS;
use crate::sha256::{base64_decode, base64_encode, ct_eq, hex_encode, hmac_sha256};
use crate::webhook_ledger_fsm::{
    WEBHOOK_MAX_FENCED_TEXT_CHARS, WEBHOOK_MAX_IN_VALUES, WEBHOOK_MAX_JSON_DEPTH,
    WEBHOOK_MAX_JSON_NODES, WEBHOOK_MAX_PATH_LENGTH, WEBHOOK_MAX_PICK_FIELDS,
    WEBHOOK_MAX_RULE_BYTES, WEBHOOK_MAX_SUBJECT_LENGTH, WEBHOOK_MAX_VALUE_LENGTH,
    WEBHOOK_MAX_WHERE_CLAUSES,
};
use jeo_bot_types::WebhookAdapter;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use thiserror::Error;

const FORBIDDEN_SEGMENTS: [&str; 3] = ["__proto__", "prototype", "constructor"];
const SPOOF_TRIGGER_FIELDS: [&str; 6] = [
    "fromOwner",
    "onOwnerMessage",
    "actor",
    "place",
    "url",
    "text",
];
const RAW_PAYLOAD_SPOOF_FIELDS: [&str; 5] = [
    "fromOwner",
    "onOwnerMessage",
    "jeoTrigger",
    "_jeo_trigger",
    "triggerMeta",
];
const SENSITIVE_ENVELOPE_KEYS: [&str; 19] = [
    "secret",
    "token",
    "private_key",
    "privatekey",
    "password",
    "passwd",
    "pwd",
    "authorization",
    "api_key",
    "apikey",
    "access_key",
    "credential",
    "bearer",
    "cookie",
    "jwt",
    "oauth",
    "signature",
    "signing_key",
    "session_id",
];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WebhookPolicyError {
    #[error("invalid webhook rule: {0}")]
    InvalidRule(String),
    #[error("webhook payload exceeds JSON safety bounds: {0}")]
    PayloadBoundsExceeded(String),
    #[error("webhook signature verification failed: {0}")]
    SignatureInvalid(String),
    #[error("webhook trigger contains forbidden spoof field '{0}'")]
    SpoofFieldRejected(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebhookWhereClause {
    pub path: String,
    pub op: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebhookRule {
    #[serde(default)]
    pub where_clauses: Vec<WebhookWhereClause>,
    #[serde(default)]
    pub contains: Option<String>,
    #[serde(default)]
    pub pick: Vec<String>,
    #[serde(default)]
    pub subject_from: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookMatchResult {
    pub matched: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    pub foldable: bool,
    pub picked: BTreeMap<String, Value>,
    pub reason: String,
}

fn validate_path(path: &str) -> Result<Vec<String>, WebhookPolicyError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(WebhookPolicyError::InvalidRule("empty path".into()));
    }
    if trimmed.chars().count() > WEBHOOK_MAX_PATH_LENGTH as usize {
        return Err(WebhookPolicyError::InvalidRule(format!(
            "path exceeds max {WEBHOOK_MAX_PATH_LENGTH} chars"
        )));
    }
    let segs: Vec<String> = trimmed.split('.').map(|s| s.trim().to_string()).collect();
    if segs.iter().any(|s| s.is_empty()) {
        return Err(WebhookPolicyError::InvalidRule(format!(
            "malformed path '{trimmed}'"
        )));
    }
    let root = segs[0].as_str();
    if root != "body" && root != "headers" {
        return Err(WebhookPolicyError::InvalidRule(format!(
            "path root '{root}' rejected (only 'body' or 'headers' allowed)"
        )));
    }
    for seg in &segs {
        if FORBIDDEN_SEGMENTS.iter().any(|f| *f == seg) {
            return Err(WebhookPolicyError::InvalidRule(format!(
                "forbidden path segment '{seg}'"
            )));
        }
    }
    Ok(segs)
}

pub fn validate_webhook_rule(rule: &WebhookRule) -> Result<(), WebhookPolicyError> {
    let encoded_len = serde_json::to_vec(rule)
        .map(|v| v.len())
        .unwrap_or(usize::MAX);
    if encoded_len > WEBHOOK_MAX_RULE_BYTES as usize {
        return Err(WebhookPolicyError::InvalidRule(format!(
            "rule size {encoded_len} exceeds max {WEBHOOK_MAX_RULE_BYTES} bytes"
        )));
    }
    if rule.where_clauses.len() > WEBHOOK_MAX_WHERE_CLAUSES as usize {
        return Err(WebhookPolicyError::InvalidRule(format!(
            "where clause count exceeds max {WEBHOOK_MAX_WHERE_CLAUSES}"
        )));
    }
    for c in &rule.where_clauses {
        let _ = validate_path(&c.path)?;
        let op = c.op.trim();
        if !matches!(op, "=" | "!=" | "in" | "contains" | "exists" | "!exists") {
            return Err(WebhookPolicyError::InvalidRule(format!(
                "unsupported where operator '{op}' (allowed: =, !=, in, contains, exists, !exists)"
            )));
        }
        if op == "in" {
            if c.values.is_empty() || c.values.len() > WEBHOOK_MAX_IN_VALUES as usize {
                return Err(WebhookPolicyError::InvalidRule(format!(
                    "'in' operator requires 1..={WEBHOOK_MAX_IN_VALUES} values"
                )));
            }
            for v in &c.values {
                if v.chars().count() > WEBHOOK_MAX_VALUE_LENGTH as usize {
                    return Err(WebhookPolicyError::InvalidRule(format!(
                        "where value exceeds max {WEBHOOK_MAX_VALUE_LENGTH} chars"
                    )));
                }
            }
        } else if matches!(op, "=" | "!=" | "contains") {
            let val = c.value.as_deref().ok_or_else(|| {
                WebhookPolicyError::InvalidRule(format!("operator '{op}' requires a value"))
            })?;
            if val.chars().count() > WEBHOOK_MAX_VALUE_LENGTH as usize {
                return Err(WebhookPolicyError::InvalidRule(format!(
                    "where value exceeds max {WEBHOOK_MAX_VALUE_LENGTH} chars"
                )));
            }
        }
    }
    if rule.pick.len() > WEBHOOK_MAX_PICK_FIELDS as usize {
        return Err(WebhookPolicyError::InvalidRule(format!(
            "pick list exceeds max {WEBHOOK_MAX_PICK_FIELDS} fields"
        )));
    }
    for p in &rule.pick {
        let _ = validate_path(p)?;
    }
    if let Some(ref sf) = rule.subject_from {
        let _ = validate_path(sf)?;
    }
    if let Some(ref s) = rule.subject {
        if s.chars().count() > WEBHOOK_MAX_SUBJECT_LENGTH as usize {
            return Err(WebhookPolicyError::InvalidRule(format!(
                "static subject exceeds max {WEBHOOK_MAX_SUBJECT_LENGTH} chars"
            )));
        }
    }
    if let Some(ref c) = rule.contains {
        if c.chars().count() > WEBHOOK_MAX_VALUE_LENGTH as usize {
            return Err(WebhookPolicyError::InvalidRule(format!(
                "contains filter exceeds max {WEBHOOK_MAX_VALUE_LENGTH} chars"
            )));
        }
    }
    Ok(())
}

/// Strictly parses JSON rule ensuring unknown fields reject the entire rule.
pub fn parse_webhook_rule_json(raw: &str) -> Result<WebhookRule, WebhookPolicyError> {
    if raw.len() > WEBHOOK_MAX_RULE_BYTES as usize {
        return Err(WebhookPolicyError::InvalidRule(format!(
            "rule JSON exceeds max {WEBHOOK_MAX_RULE_BYTES} bytes"
        )));
    }
    let rule: WebhookRule = serde_json::from_str(raw)
        .map_err(|e| WebhookPolicyError::InvalidRule(format!("strict rule parse failed: {e}")))?;
    validate_webhook_rule(&rule)?;
    Ok(rule)
}

fn tokenize_spec(raw: &str) -> Result<Vec<String>, WebhookPolicyError> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if quote.is_some() {
        return Err(WebhookPolicyError::InvalidRule("unterminated quote".into()));
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// Parses CLI/spec string: `webhook.call where="path op value" contains=... pick=... subject-from=... subject=...`.
pub fn parse_webhook_rule_spec(raw: &str) -> Result<WebhookRule, WebhookPolicyError> {
    if raw.len() > WEBHOOK_MAX_RULE_BYTES as usize {
        return Err(WebhookPolicyError::InvalidRule(format!(
            "rule spec exceeds max {WEBHOOK_MAX_RULE_BYTES} bytes"
        )));
    }
    let tokens = tokenize_spec(raw)?;
    let mut rule = WebhookRule::default();
    let mut idx = 0usize;
    if tokens.first().is_some_and(|t| t == "webhook.call") {
        idx = 1;
    }
    for tok in &tokens[idx..] {
        let Some((k, v)) = tok.split_once('=') else {
            return Err(WebhookPolicyError::InvalidRule(format!(
                "expected key=value token, got '{tok}'"
            )));
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "where" => {
                let parts: Vec<&str> = val.split_whitespace().collect();
                if parts.len() < 2 {
                    return Err(WebhookPolicyError::InvalidRule(format!(
                        "where clause '{val}' needs at least '<path> <op>'"
                    )));
                }
                let path = parts[0].to_string();
                let op = parts[1].to_string();
                let tail = parts[2..].join(" ");
                let (value, values) = if op == "in" {
                    let vals = tail
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    (None, vals)
                } else if matches!(op.as_str(), "exists" | "!exists") {
                    if !tail.is_empty() {
                        return Err(WebhookPolicyError::InvalidRule(format!(
                            "operator '{op}' takes no value"
                        )));
                    }
                    (None, Vec::new())
                } else {
                    (Some(tail), Vec::new())
                };
                rule.where_clauses.push(WebhookWhereClause {
                    path,
                    op,
                    value,
                    values,
                });
            }
            "contains" => rule.contains = Some(val.to_string()),
            "pick" => {
                for p in val.split(',') {
                    let pt = p.trim();
                    if !pt.is_empty() {
                        rule.pick.push(pt.to_string());
                    }
                }
            }
            "subject-from" | "subject_from" => rule.subject_from = Some(val.to_string()),
            "subject" => rule.subject = Some(val.to_string()),
            other => {
                return Err(WebhookPolicyError::InvalidRule(format!(
                    "unknown rule field '{other}' (strictly dropped)"
                )));
            }
        }
    }
    validate_webhook_rule(&rule)?;
    Ok(rule)
}

pub fn validate_json_bounds(value: &Value) -> Result<(), WebhookPolicyError> {
    let mut stack: Vec<(&Value, u32)> = vec![(value, 1)];
    let mut nodes: u32 = 0;
    while let Some((cur, depth)) = stack.pop() {
        if depth > WEBHOOK_MAX_JSON_DEPTH {
            return Err(WebhookPolicyError::PayloadBoundsExceeded(format!(
                "JSON depth exceeded {WEBHOOK_MAX_JSON_DEPTH}"
            )));
        }
        nodes = nodes.saturating_add(1);
        if nodes > WEBHOOK_MAX_JSON_NODES {
            return Err(WebhookPolicyError::PayloadBoundsExceeded(format!(
                "JSON node count exceeded {WEBHOOK_MAX_JSON_NODES}"
            )));
        }
        match cur {
            Value::Array(arr) => {
                for item in arr {
                    stack.push((item, depth + 1));
                }
            }
            Value::Object(map) => {
                for v in map.values() {
                    stack.push((v, depth + 1));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn lookup_path(
    path: &str,
    headers_lower: &BTreeMap<String, String>,
    body: &Value,
) -> Option<Value> {
    let segs = validate_path(path).ok()?;
    if segs[0] == "headers" {
        if segs.len() != 2 {
            return None;
        }
        return headers_lower
            .get(&segs[1].to_ascii_lowercase())
            .map(|s| Value::String(s.clone()));
    }
    let mut cur = body;
    for seg in &segs[1..] {
        match cur {
            Value::Object(map) => cur = map.get(seg.as_str())?,
            Value::Array(arr) => {
                let idx: usize = seg.parse().ok()?;
                cur = arr.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(cur.clone())
}

fn value_matches_scalar(val: &Value, expected: &str) -> bool {
    match val {
        Value::String(s) => s == expected,
        Value::Bool(b) => (expected == "true" && *b) || (expected == "false" && !*b),
        Value::Null => expected == "null",
        Value::Number(n) => {
            // Exact string/integer comparison prevents f64 precision loss past 2^53.
            let ns = n.to_string();
            if ns == expected {
                return true;
            }
            if let (Some(a), Ok(b)) = (n.as_i64(), expected.parse::<i64>()) {
                return a == b;
            }
            if let (Some(a), Ok(b)) = (n.as_u64(), expected.parse::<u64>()) {
                return a == b;
            }
            false
        }
        _ => false,
    }
}

fn value_to_subject_string(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Shared matcher invoked identically by HTTP ingress and `jeo-bot webhooks check`.
pub fn evaluate_webhook_rule(
    rule: &WebhookRule,
    headers: &BTreeMap<String, String>,
    body: &Value,
) -> Result<WebhookMatchResult, WebhookPolicyError> {
    validate_webhook_rule(rule)?;
    validate_json_bounds(body)?;
    let headers_lower: BTreeMap<String, String> = headers
        .iter()
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();

    for clause in &rule.where_clauses {
        let got = lookup_path(&clause.path, &headers_lower, body);
        let ok = match clause.op.as_str() {
            "exists" => got.is_some(),
            "!exists" => got.is_none(),
            "=" => match (got.as_ref(), clause.value.as_deref()) {
                (Some(v), Some(exp)) => value_matches_scalar(v, exp),
                _ => false,
            },
            "!=" => match (got.as_ref(), clause.value.as_deref()) {
                (Some(v), Some(exp)) => !value_matches_scalar(v, exp),
                (None, Some(_)) => true,
                _ => false,
            },
            "in" => match got.as_ref() {
                Some(v) => clause.values.iter().any(|exp| value_matches_scalar(v, exp)),
                None => false,
            },
            "contains" => match (got.as_ref(), clause.value.as_deref()) {
                (Some(Value::String(s)), Some(needle)) => s.contains(needle),
                (Some(Value::Array(arr)), Some(needle)) => {
                    arr.iter().any(|item| value_matches_scalar(item, needle))
                }
                _ => false,
            },
            _ => false,
        };
        if !ok {
            return Ok(WebhookMatchResult {
                matched: false,
                subject: None,
                foldable: false,
                picked: BTreeMap::new(),
                reason: format!("where clause failed on '{}'", clause.path),
            });
        }
    }

    if let Some(ref needle) = rule.contains {
        let serialized = serde_json::to_string(body).unwrap_or_default();
        if !serialized.contains(needle.as_str()) {
            return Ok(WebhookMatchResult {
                matched: false,
                subject: None,
                foldable: false,
                picked: BTreeMap::new(),
                reason: "body contains filter did not match".into(),
            });
        }
    }

    let mut picked = BTreeMap::new();
    for p in &rule.pick {
        if let Some(v) = lookup_path(p, &headers_lower, body) {
            picked.insert(p.clone(), v);
        }
    }

    let raw_subject = rule
        .subject_from
        .as_deref()
        .and_then(|sf| lookup_path(sf, &headers_lower, body))
        .and_then(|v| value_to_subject_string(&v))
        .or_else(|| rule.subject.clone());
    // Subject values > 256 chars fold nothing.
    let (subject, foldable) = match raw_subject {
        Some(s) if s.chars().count() <= WEBHOOK_MAX_SUBJECT_LENGTH as usize && !s.is_empty() => {
            (Some(s), true)
        }
        Some(_) => (None, false),
        None => (None, false),
    };

    Ok(WebhookMatchResult {
        matched: true,
        subject,
        foldable,
        picked,
        reason: "matched".into(),
    })
}

/// Rejects caller-supplied identity/spoof fields on internal webhook trigger envelopes.
pub fn reject_spoofed_webhook_trigger_fields(obj: &Value) -> Result<(), WebhookPolicyError> {
    if let Some(map) = obj.as_object() {
        for field in SPOOF_TRIGGER_FIELDS {
            if map.contains_key(field) {
                return Err(WebhookPolicyError::SpoofFieldRejected(field.to_string()));
            }
        }
    }
    Ok(())
}

/// Rejects internal authorization/trigger spoof fields on raw vendor webhook JSON bodies
/// while allowing legitimate vendor top-level fields (such as Linear `actor`/`url` and Sentry `actor`).
pub fn reject_spoofed_raw_webhook_payload(obj: &Value) -> Result<(), WebhookPolicyError> {
    if let Some(map) = obj.as_object() {
        for field in RAW_PAYLOAD_SPOOF_FIELDS {
            if map.contains_key(field) {
                return Err(WebhookPolicyError::SpoofFieldRejected(field.to_string()));
            }
        }
    }
    Ok(())
}

fn is_sensitive_envelope_key(key: &str) -> bool {
    let kl = key.trim().to_ascii_lowercase();
    SENSITIVE_ENVELOPE_KEYS.iter().any(|pat| kl.contains(pat))
}

/// Strips sensitive headers and recursively redacts secret-like values from an envelope
/// before writing `0600` to disk.
pub fn scrub_webhook_envelope(
    headers: &BTreeMap<String, String>,
    body: &Value,
) -> (BTreeMap<String, String>, Value) {
    let mut clean_headers = BTreeMap::new();
    for (k, v) in headers {
        let kl = k.trim().to_ascii_lowercase();
        if is_sensitive_envelope_key(&kl) {
            continue;
        }
        clean_headers.insert(kl, redact_secrets(v).text);
    }
    let clean_body = scrub_json_value(body);
    (clean_headers, clean_body)
}

fn scrub_json_value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(redact_secrets(s).text),
        Value::Array(arr) => Value::Array(arr.iter().map(scrub_json_value).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, val) in map {
                if is_sensitive_envelope_key(k) {
                    out.insert(k.clone(), Value::String("[REDACTED]".to_string()));
                } else {
                    out.insert(k.clone(), scrub_json_value(val));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Extracts a replay deduplication key (legacy single-key helper) and enforces adapter
/// timestamp freshness checks across ALL 6 webhook adapters.
pub fn extract_webhook_replay_key_and_check_freshness(
    adapter: WebhookAdapter,
    headers: &BTreeMap<String, String>,
    body: &Value,
    raw_body: &[u8],
    now_unix_secs: i64,
) -> Result<String, WebhookPolicyError> {
    let keys = extract_webhook_replay_keys_and_check_freshness(
        "",
        adapter,
        headers,
        body,
        raw_body,
        now_unix_secs,
    )?;
    Ok(keys.into_iter().next().unwrap_or_default())
}

/// Extracts BOTH the vendor delivery key (when reliable) AND a canonical SHA-256 fingerprint
/// over signed material (`hook_id || adapter || sig_header || raw_body`) so replaying a captured
/// signed payload with mutated unsigned headers (`X-GitHub-Delivery`, `Request-ID`, `Linear-Delivery`)
/// is rejected across ALL 6 adapters (M-N10, L-N5).
pub fn extract_webhook_replay_keys_and_check_freshness(
    hook_id: &str,
    adapter: WebhookAdapter,
    headers: &BTreeMap<String, String>,
    body: &Value,
    raw_body: &[u8],
    now_unix_secs: i64,
) -> Result<Vec<String>, WebhookPolicyError> {
    let h: BTreeMap<String, String> = headers
        .iter()
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let digest = || crate::sha256::sha256_hex(raw_body);

    let (vendor_key, canonical_signed) = match adapter {
        WebhookAdapter::Standard => {
            let id = h
                .get("webhook-id")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| WebhookPolicyError::SignatureInvalid("missing webhook-id".into()))?;
            let ts = h.get("webhook-timestamp").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing webhook-timestamp".into())
            })?;
            check_ts_window(ts, now_unix_secs)?;
            (format!("std:{id}"), format!("{id}.{ts}"))
        }
        WebhookAdapter::Stripe => {
            let sig_hdr = h.get("stripe-signature").map(String::as_str).unwrap_or("");
            let ts = sig_hdr
                .split(',')
                .filter_map(|p| p.trim().split_once('='))
                .find(|(k, _)| *k == "t")
                .map(|(_, v)| v.trim().to_string())
                .ok_or_else(|| {
                    WebhookPolicyError::SignatureInvalid("missing t= in stripe-signature".into())
                })?;
            check_ts_window(&ts, now_unix_secs)?;
            let vk = if let Some(ev_id) = body
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                format!("stripe:{}", ev_id.trim())
            } else {
                format!("stripe:{ts}:{}", digest())
            };
            (vk, ts)
        }
        WebhookAdapter::Linear => {
            let ts_secs_opt = body
                .get("webhookTimestamp")
                .and_then(|v| {
                    v.as_i64()
                        .or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                })
                .or_else(|| {
                    h.get("linear-timestamp")
                        .and_then(|s| s.trim().parse::<i64>().ok())
                });
            let raw_ts = ts_secs_opt.ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid(
                    "missing or invalid linear webhookTimestamp".into(),
                )
            })?;
            if raw_ts <= 0 {
                return Err(WebhookPolicyError::SignatureInvalid(
                    "linear webhookTimestamp outside replay window".into(),
                ));
            }
            let ts_secs = if raw_ts > 10_000_000_000 {
                raw_ts / 1000
            } else {
                raw_ts
            };
            if now_unix_secs.abs_diff(ts_secs) > WEBHOOK_REPLAY_WINDOW_SECS {
                return Err(WebhookPolicyError::SignatureInvalid(
                    "linear webhookTimestamp outside replay window".into(),
                ));
            }
            // L-N5: NEVER fall back to constant `body["webhookId"]`; use `Linear-Delivery`
            // or `(webhookTimestamp, sha256(raw_body))`.
            let vk = match h
                .get("linear-delivery")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            {
                Some(k) => format!("linear:{k}"),
                None => format!("linear:{raw_ts}:{}", digest()),
            };
            (vk, String::new())
        }
        WebhookAdapter::Github => {
            if let Some(ts) = h.get("x-github-timestamp").filter(|s| !s.is_empty()) {
                check_ts_window(ts, now_unix_secs)?;
            }
            let vk = match h
                .get("x-github-delivery")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            {
                Some(k) => format!("gh:{k}"),
                None => format!("gh:{}", digest()),
            };
            (vk, String::new())
        }
        WebhookAdapter::Sentry => {
            if let Some(ts) = h.get("sentry-hook-timestamp").filter(|s| !s.is_empty()) {
                check_ts_window(ts, now_unix_secs)?;
            }
            let vk = match h
                .get("request-id")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    body.get("data")
                        .and_then(|d| d.get("event"))
                        .and_then(|e| e.get("event_id"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                }) {
                Some(k) => format!("sentry:{}", k.trim()),
                None => format!("sentry:{}", digest()),
            };
            (vk, String::new())
        }
        WebhookAdapter::Pagerduty => {
            if let Some(occ) = body
                .get("event")
                .and_then(|e| e.get("occurred_at"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                let dt = chrono::DateTime::parse_from_rfc3339(occ.trim()).map_err(|_| {
                    WebhookPolicyError::SignatureInvalid(
                        "invalid pagerduty event.occurred_at".into(),
                    )
                })?;
                if now_unix_secs.abs_diff(dt.timestamp()) > WEBHOOK_REPLAY_WINDOW_SECS {
                    return Err(WebhookPolicyError::SignatureInvalid(
                        "pagerduty timestamp outside replay window".into(),
                    ));
                }
            }
            let vk = match h
                .get("x-webhook-id")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    body.get("event")
                        .and_then(|e| e.get("id"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                }) {
                Some(k) => format!("pd:{}", k.trim()),
                None => format!("pd:{}", digest()),
            };
            (vk, String::new())
        }
    };

    let mut fp_input = Vec::with_capacity(
        hook_id.len() + adapter.as_str().len() + canonical_signed.len() + raw_body.len() + 3,
    );
    fp_input.extend_from_slice(hook_id.as_bytes());
    fp_input.push(0);
    fp_input.extend_from_slice(adapter.as_str().as_bytes());
    fp_input.push(0);
    fp_input.extend_from_slice(canonical_signed.as_bytes());
    fp_input.push(0);
    fp_input.extend_from_slice(raw_body);
    let fp_key = format!("fp:{}", crate::sha256::sha256_hex(&fp_input));
    if vendor_key == fp_key {
        Ok(vec![vendor_key])
    } else {
        Ok(vec![vendor_key, fp_key])
    }
}

/// Wraps untrusted webhook payload text inside an explicit fenced quote (`<= 4096` chars).
pub fn fence_untrusted_webhook_text(raw: &str) -> String {
    let redacted = redact_secrets(raw).text;
    let max_c = WEBHOOK_MAX_FENCED_TEXT_CHARS as usize;
    let clipped: String = redacted.chars().take(max_c).collect();
    let escaped = clipped.replace("```", "'''");
    format!("```untrusted-webhook\n{escaped}\n```")
}

fn check_ts_window(ts_raw: &str, now_unix_secs: i64) -> Result<(), WebhookPolicyError> {
    let ts: i64 = ts_raw
        .trim()
        .parse()
        .map_err(|_| WebhookPolicyError::SignatureInvalid("invalid timestamp".into()))?;
    if now_unix_secs.abs_diff(ts) > WEBHOOK_REPLAY_WINDOW_SECS {
        return Err(WebhookPolicyError::SignatureInvalid(
            "timestamp outside replay window".into(),
        ));
    }
    Ok(())
}

/// Pure-Rust constant-time HMAC-SHA256 verification for all 6 adapters:
/// - `standard`: Standard Webhooks (`webhook-id`, `webhook-timestamp`, `webhook-signature: v1,<b64>`)
/// - `github`: `x-hub-signature-256: sha256=<hex>`
/// - `sentry`: `sentry-hook-signature: <hex>`
/// - `linear`: `linear-signature: <hex>`
/// - `pagerduty`: `x-pagerduty-signature: v1=<hex>[,v1=<hex>...]`
/// - `stripe`: `stripe-signature: t=<unix>,v1=<hex>[,v1=<hex>...]`
pub fn verify_webhook_signature(
    adapter: WebhookAdapter,
    secret: &str,
    headers: &BTreeMap<String, String>,
    raw_body: &[u8],
    now_unix_secs: i64,
) -> Result<(), WebhookPolicyError> {
    if secret.is_empty() {
        return Err(WebhookPolicyError::SignatureInvalid("empty secret".into()));
    }
    let h: BTreeMap<String, String> = headers
        .iter()
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();

    match adapter {
        WebhookAdapter::Standard => {
            let id = h
                .get("webhook-id")
                .ok_or_else(|| WebhookPolicyError::SignatureInvalid("missing webhook-id".into()))?;
            let ts = h.get("webhook-timestamp").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing webhook-timestamp".into())
            })?;
            let sig_hdr = h.get("webhook-signature").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing webhook-signature".into())
            })?;
            check_ts_window(ts, now_unix_secs)?;
            let key_bytes = secret
                .strip_prefix("whsec_")
                .and_then(base64_decode)
                .unwrap_or_else(|| secret.as_bytes().to_vec());
            let mut msg = Vec::with_capacity(id.len() + ts.len() + raw_body.len() + 2);
            msg.extend_from_slice(id.as_bytes());
            msg.push(b'.');
            msg.extend_from_slice(ts.as_bytes());
            msg.push(b'.');
            msg.extend_from_slice(raw_body);
            let expected_b64 = base64_encode(&hmac_sha256(&key_bytes, &msg));
            let matched = sig_hdr
                .split_whitespace()
                .filter_map(|part| part.strip_prefix("v1,"))
                .fold(false, |acc, cand| {
                    acc | ct_eq(expected_b64.as_bytes(), cand.as_bytes())
                });
            if matched {
                Ok(())
            } else {
                Err(WebhookPolicyError::SignatureInvalid(
                    "standard webhook signature mismatch".into(),
                ))
            }
        }
        WebhookAdapter::Github => {
            let sig_hdr = h.get("x-hub-signature-256").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing x-hub-signature-256".into())
            })?;
            let got = sig_hdr.strip_prefix("sha256=").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("malformed sha256= prefix".into())
            })?;
            let expected = hex_encode(&hmac_sha256(secret.as_bytes(), raw_body));
            if ct_eq(expected.as_bytes(), got.to_ascii_lowercase().as_bytes()) {
                Ok(())
            } else {
                Err(WebhookPolicyError::SignatureInvalid(
                    "github signature mismatch".into(),
                ))
            }
        }
        WebhookAdapter::Sentry => {
            let sig = h.get("sentry-hook-signature").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing sentry-hook-signature".into())
            })?;
            let expected = hex_encode(&hmac_sha256(secret.as_bytes(), raw_body));
            if ct_eq(expected.as_bytes(), sig.to_ascii_lowercase().as_bytes()) {
                Ok(())
            } else {
                Err(WebhookPolicyError::SignatureInvalid(
                    "sentry signature mismatch".into(),
                ))
            }
        }
        WebhookAdapter::Linear => {
            let sig = h.get("linear-signature").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing linear-signature".into())
            })?;
            let expected = hex_encode(&hmac_sha256(secret.as_bytes(), raw_body));
            if ct_eq(expected.as_bytes(), sig.to_ascii_lowercase().as_bytes()) {
                Ok(())
            } else {
                Err(WebhookPolicyError::SignatureInvalid(
                    "linear signature mismatch".into(),
                ))
            }
        }
        WebhookAdapter::Pagerduty => {
            let sig_hdr = h.get("x-pagerduty-signature").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing x-pagerduty-signature".into())
            })?;
            let expected = hex_encode(&hmac_sha256(secret.as_bytes(), raw_body));
            let matched = sig_hdr
                .split(',')
                .filter_map(|p| p.trim().strip_prefix("v1="))
                .fold(false, |acc, cand| {
                    acc | ct_eq(expected.as_bytes(), cand.to_ascii_lowercase().as_bytes())
                });
            if matched {
                Ok(())
            } else {
                Err(WebhookPolicyError::SignatureInvalid(
                    "pagerduty signature mismatch".into(),
                ))
            }
        }
        WebhookAdapter::Stripe => {
            let sig_hdr = h.get("stripe-signature").ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing stripe-signature".into())
            })?;
            let mut ts_opt = None;
            let mut v1s = Vec::new();
            for part in sig_hdr.split(',') {
                if let Some((k, v)) = part.trim().split_once('=') {
                    if k == "t" {
                        ts_opt = Some(v.trim());
                    } else if k == "v1" {
                        v1s.push(v.trim().to_ascii_lowercase());
                    }
                }
            }
            let ts = ts_opt.ok_or_else(|| {
                WebhookPolicyError::SignatureInvalid("missing t= in stripe-signature".into())
            })?;
            check_ts_window(ts, now_unix_secs)?;
            let mut msg = Vec::with_capacity(ts.len() + raw_body.len() + 1);
            msg.extend_from_slice(ts.as_bytes());
            msg.push(b'.');
            msg.extend_from_slice(raw_body);
            let expected = hex_encode(&hmac_sha256(secret.as_bytes(), &msg));
            let matched = v1s.iter().fold(false, |acc, cand| {
                acc | ct_eq(expected.as_bytes(), cand.as_bytes())
            });
            if matched {
                Ok(())
            } else {
                Err(WebhookPolicyError::SignatureInvalid(
                    "stripe signature mismatch".into(),
                ))
            }
        }
    }
}

pub fn verify_webhook_signature_with_rotation(
    adapter: WebhookAdapter,
    current_secret: &str,
    previous_secret: Option<&str>,
    previous_expires_unix: Option<i64>,
    headers: &BTreeMap<String, String>,
    raw_body: &[u8],
    now_unix_secs: i64,
) -> Result<bool, WebhookPolicyError> {
    if verify_webhook_signature(adapter, current_secret, headers, raw_body, now_unix_secs).is_ok() {
        return Ok(false);
    }
    if let (Some(prev), Some(exp)) = (previous_secret, previous_expires_unix) {
        if now_unix_secs <= exp
            && verify_webhook_signature(adapter, prev, headers, raw_body, now_unix_secs).is_ok()
        {
            return Ok(true);
        }
    }
    Err(WebhookPolicyError::SignatureInvalid(
        "signature did not match active key or grace-window previous key".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn webhook_rule_matcher_and_security_guards() {
        let rule = parse_webhook_rule_spec(
            r#"webhook.call where="body.action = opened" where="headers.x-env in prod,staging" where="body.id exists" where="body.err !exists" pick=body.action,body.pr subject-from=body.pr"#,
        )
        .unwrap();
        let mut hdrs = BTreeMap::new();
        hdrs.insert("X-Env".into(), "prod".into());
        let body = json!({"action": "opened", "id": 9007199254740993i64, "pr": "org/repo#12"});
        let res = evaluate_webhook_rule(&rule, &hdrs, &body).unwrap();
        assert!(res.matched);
        assert!(res.foldable);
        assert_eq!(res.subject.as_deref(), Some("org/repo#12"));

        // Exact large integer comparison past 2^53
        let big = parse_webhook_rule_spec(r#"where="body.id = 9007199254740992""#).unwrap();
        assert!(!evaluate_webhook_rule(&big, &hdrs, &body).unwrap().matched);

        // Forbidden segments & unknown fields drop entire rule
        assert!(parse_webhook_rule_spec(r#"where="body.__proto__.x = 1""#).is_err());
        assert!(parse_webhook_rule_spec(r#"where="body.constructor = 1""#).is_err());
        assert!(parse_webhook_rule_spec(r#"unknown=foo"#).is_err());
        assert!(parse_webhook_rule_json(r#"{"where_clauses":[],"bogus":1}"#).is_err());

        // >256 char subject disables folding
        let long_body = json!({"action": "opened", "id": 1, "pr": "a".repeat(257)});
        let long_res = evaluate_webhook_rule(&rule, &hdrs, &long_body).unwrap();
        assert!(long_res.matched);
        assert!(!long_res.foldable);
        assert_eq!(long_res.subject, None);

        // Spoof fields rejected
        assert!(reject_spoofed_webhook_trigger_fields(&json!({"fromOwner": true})).is_err());
        assert!(reject_spoofed_webhook_trigger_fields(&json!({"ok": true})).is_ok());
    }

    #[test]
    fn all_six_webhook_hmac_adapters_and_grace_rotation() {
        let body = br#"{"event":"deploy"}"#;
        let secret = "wh_test_secret_123";
        let now = 1_750_000_000i64;
        let hex_sig = hex_encode(&hmac_sha256(secret.as_bytes(), body));

        // standard
        let mut sh = BTreeMap::new();
        sh.insert("webhook-id".into(), "msg_1".into());
        sh.insert("webhook-timestamp".into(), now.to_string());
        let std_msg = format!("msg_1.{now}.{}", String::from_utf8_lossy(body));
        let std_sig = base64_encode(&hmac_sha256(secret.as_bytes(), std_msg.as_bytes()));
        sh.insert("webhook-signature".into(), format!("v1,{std_sig}"));
        assert!(verify_webhook_signature(WebhookAdapter::Standard, secret, &sh, body, now).is_ok());

        // github
        let mut gh = BTreeMap::new();
        gh.insert("x-hub-signature-256".into(), format!("sha256={hex_sig}"));
        assert!(verify_webhook_signature(WebhookAdapter::Github, secret, &gh, body, now).is_ok());

        // sentry
        let mut sn = BTreeMap::new();
        sn.insert("sentry-hook-signature".into(), hex_sig.clone());
        assert!(verify_webhook_signature(WebhookAdapter::Sentry, secret, &sn, body, now).is_ok());

        // linear
        let mut ln = BTreeMap::new();
        ln.insert("linear-signature".into(), hex_sig.clone());
        assert!(verify_webhook_signature(WebhookAdapter::Linear, secret, &ln, body, now).is_ok());

        // pagerduty
        let mut pd = BTreeMap::new();
        pd.insert(
            "x-pagerduty-signature".into(),
            format!("v1=dead,v1={hex_sig}"),
        );
        assert!(
            verify_webhook_signature(WebhookAdapter::Pagerduty, secret, &pd, body, now).is_ok()
        );

        // stripe
        let st_msg = format!("{now}.{}", String::from_utf8_lossy(body));
        let st_sig = hex_encode(&hmac_sha256(secret.as_bytes(), st_msg.as_bytes()));
        let mut st = BTreeMap::new();
        st.insert("stripe-signature".into(), format!("t={now},v1={st_sig}"));
        assert!(verify_webhook_signature(WebhookAdapter::Stripe, secret, &st, body, now).is_ok());

        // Grace-window rotation succeeds before expiry, fails after expiry
        assert!(verify_webhook_signature_with_rotation(
            WebhookAdapter::Github,
            "new_secret",
            Some(secret),
            Some(now + 60),
            &gh,
            body,
            now
        )
        .unwrap());
        assert!(verify_webhook_signature_with_rotation(
            WebhookAdapter::Github,
            "new_secret",
            Some(secret),
            Some(now - 1),
            &gh,
            body,
            now
        )
        .is_err());
    }

    #[test]
    fn replay_keys_hash_signed_material_and_avoid_constant_linear_webhook_id() {
        let now = 1_750_000_000i64;
        let gh_body = br#"{"action":"opened"}"#;
        let mut gh1 = BTreeMap::new();
        gh1.insert("x-hub-signature-256".into(), "sha256=abc".into());
        gh1.insert("x-github-delivery".into(), "d1".into());
        let mut gh2 = gh1.clone();
        gh2.insert("x-github-delivery".into(), "d2-mutated".into());
        let k1 = extract_webhook_replay_keys_and_check_freshness(
            "wh_1",
            WebhookAdapter::Github,
            &gh1,
            &json!({"action":"opened"}),
            gh_body,
            now,
        )
        .unwrap();
        let k2 = extract_webhook_replay_keys_and_check_freshness(
            "wh_1",
            WebhookAdapter::Github,
            &gh2,
            &json!({"action":"opened"}),
            gh_body,
            now,
        )
        .unwrap();
        assert_eq!(k1[1], k2[1]);
        assert!(k1[1].starts_with("fp:"));

        let mut lh = BTreeMap::new();
        lh.insert("linear-signature".into(), "sig1".into());
        let lb1 =
            json!({"webhookId": "const-id", "webhookTimestamp": now * 1000, "data": {"id": "1"}});
        let lb2 =
            json!({"webhookId": "const-id", "webhookTimestamp": now * 1000, "data": {"id": "2"}});
        let lk1 = extract_webhook_replay_keys_and_check_freshness(
            "wh_l",
            WebhookAdapter::Linear,
            &lh,
            &lb1,
            &serde_json::to_vec(&lb1).unwrap(),
            now,
        )
        .unwrap();
        let lk2 = extract_webhook_replay_keys_and_check_freshness(
            "wh_l",
            WebhookAdapter::Linear,
            &lh,
            &lb2,
            &serde_json::to_vec(&lb2).unwrap(),
            now,
        )
        .unwrap();
        assert_ne!(lk1[0], lk2[0]);
        assert_ne!(lk1[1], lk2[1]);

        // M-N10: Padding multi-signature Stripe-Signature with `,v1=deadbeef` keeps fp identical.
        let sb = json!({"id": "evt_1", "type": "charge.succeeded"});
        let sraw = serde_json::to_vec(&sb).unwrap();
        let mut sh1 = BTreeMap::new();
        sh1.insert("stripe-signature".into(), format!("t={now},v1=aaaa"));
        let mut sh2 = BTreeMap::new();
        sh2.insert(
            "stripe-signature".into(),
            format!("t={now},v1=aaaa,v1=deadbeef"),
        );
        let sk1 = extract_webhook_replay_keys_and_check_freshness(
            "wh_s",
            WebhookAdapter::Stripe,
            &sh1,
            &sb,
            &sraw,
            now,
        )
        .unwrap();
        let sk2 = extract_webhook_replay_keys_and_check_freshness(
            "wh_s",
            WebhookAdapter::Stripe,
            &sh2,
            &sb,
            &sraw,
            now,
        )
        .unwrap();
        assert_eq!(sk1[1], sk2[1]);
        assert!(sk1[1].starts_with("fp:"));
    }
}
