//! JEV (System-1) decision policy: thresholds, SSRF host pinning, tier enforcement,
//! canonical JSON serialization, and deterministic receipt v2 hashing.

use crate::policy_gate::{is_exact_loopback_host, parse_http_url_host};
use crate::sha256::sha256_hex;
use jeo_bot_types::{JevAttestationTier, JevBackendKind, JevGateVerdict, JevOperation};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::net::IpAddr;

pub const JEV_GATE_THRESHOLD_BPS: u32 = 3000;
pub const JEV_FITS_THRESHOLD_BPS: u32 = 3000;
pub const JEV_PRUNE_DROP_CONF_BPS: u32 = 8000;
pub const JEV_REVIEW_PERMIT_CONF_BPS: u32 = 8000;
pub const JEV_ABSTENTION_LOW_BPS: u32 = 4000;
pub const JEV_ABSTENTION_HIGH_BPS: u32 = 6000;
pub const JEV_CHOICE_ABSTENTION_CONF_BPS: u32 = 2500;
pub const JEV_CALIBRATION_MIN_BPS: u32 = 8500;
pub const JEV_CIRCUIT_BREAKER_THRESHOLD: u32 = 3;
pub const JEV_MAX_FALLBACK_HOPS: u32 = 4;
pub const JEV_CACHE_MAX_ENTRIES: usize = 512;
pub const JEV_CACHE_TTL_SECS: u64 = 300;
pub const JEV_CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;
pub const JEV_RECEIPT_VERSION: u32 = 2;
pub const JEV_PRE_LLM_BUDGET_MS: u64 = 350;
pub const JEV_BULKHEAD_WAIT_MS: u64 = 15;
pub const JEV_PROBABILITY_SUM_TOLERANCE_BPS: u32 = 200;
pub const JEV_CIRCUIT_BACKOFF_SECS: [u64; 4] = [30, 60, 120, 300];

pub fn is_noul_in_abstention_band_bps(prob_bps: u32) -> bool {
    (JEV_ABSTENTION_LOW_BPS..=JEV_ABSTENTION_HIGH_BPS).contains(&prob_bps)
}

pub fn is_calibration_valid_bps(tpr_bps: u32, tnr_bps: u32) -> bool {
    tpr_bps >= JEV_CALIBRATION_MIN_BPS && tnr_bps >= JEV_CALIBRATION_MIN_BPS
}

fn pinned_jev_cloud_host(kind: JevBackendKind) -> Option<&'static str> {
    match kind {
        JevBackendKind::Api => Some("api.typesafe.ai"),
        JevBackendKind::GeminiDecision => Some("generativelanguage.googleapis.com"),
        _ => None,
    }
}

fn is_local_jev_backend(kind: JevBackendKind) -> bool {
    matches!(
        kind,
        JevBackendKind::LocalQevGateway
            | JevBackendKind::LocalDirectLlama
            | JevBackendKind::LocalBgeEmbed
            | JevBackendKind::LocalBgeReranker
            | JevBackendKind::Ollama
            | JevBackendKind::LmStudio
    )
}

/// Strictly pin JEV backend endpoints against SSRF:
/// - Cloud (`Api`, `GeminiDecision`): exact HTTPS pinned host without port, IP literal, userinfo, query, fragment, or traversal.
/// - Local (`LocalQevGateway`, `LocalDirectLlama`, `LocalBgeReranker`, `Ollama`, `LmStudio`): exact loopback (`127.0.0.1`, `localhost`, `::1`) without userinfo.
/// - Non-HTTP backends (`HarnessSubprocess`, `OfflineFallback`): reject any URL.
pub fn validate_jev_backend_url(kind: JevBackendKind, url: &str) -> Result<(), String> {
    if url.is_empty()
        || url
            .chars()
            .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return Err("URL is empty or contains whitespace/control characters".into());
    }
    if url.contains('#') || url.contains('\\') || url.contains('?') {
        return Err("URL queries, fragments, and backslashes are forbidden".into());
    }
    let lower = url.to_ascii_lowercase();
    if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
        return Err("percent-encoded path separators or dots are forbidden".into());
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err("missing URL scheme".into());
    };
    let scheme_lower = scheme.to_ascii_lowercase();
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let path = &rest[authority_end..];
    if authority.is_empty() {
        return Err("missing URL host".into());
    }
    if authority.contains('@') {
        return Err("URL userinfo (@) is forbidden".into());
    }
    for seg in path.split('/') {
        if seg == "." || seg == ".." {
            return Err("URL path traversal segments are forbidden".into());
        }
    }

    if let Some(expected_host) = pinned_jev_cloud_host(kind) {
        if scheme_lower != "https" {
            return Err("cloud JEV backend must use strictly https://".into());
        }
        if authority.contains(':') || authority.contains('[') || authority.contains(']') {
            return Err(
                "explicit ports and IPv6 literals are forbidden for cloud JEV hosts".into(),
            );
        }
        let host = authority.to_ascii_lowercase();
        if host.parse::<IpAddr>().is_ok() {
            return Err("IP literal hosts are forbidden for cloud JEV backends".into());
        }
        if host != expected_host {
            return Err(format!(
                "host '{host}' does not match pinned host '{expected_host}'"
            ));
        }
        return Ok(());
    }

    if is_local_jev_backend(kind) {
        let Some((parsed_scheme, host, has_query)) = parse_http_url_host(url) else {
            return Err("malformed local JEV URL".into());
        };
        if has_query || (parsed_scheme != "http" && parsed_scheme != "https") {
            return Err("local JEV URL must use http:// or https:// without query".into());
        }
        if !is_exact_loopback_host(&host) {
            return Err(format!(
                "local JEV host '{host}' must be loopback (127.0.0.1, localhost, or ::1)"
            ));
        }
        return Ok(());
    }

    Err(format!("backend '{kind}' does not accept an HTTP URL"))
}

pub fn enforce_jev_tier_for_operation(
    op: JevOperation,
    tier: JevAttestationTier,
    raw_permit: bool,
    in_abstention: bool,
) -> JevGateVerdict {
    if op == JevOperation::Review {
        return match tier {
            JevAttestationTier::Validated => {
                if in_abstention {
                    JevGateVerdict::NeedsConfirm
                } else if raw_permit {
                    JevGateVerdict::Permit
                } else {
                    JevGateVerdict::Reject
                }
            }
            JevAttestationTier::LocalCalibrated => {
                if in_abstention {
                    JevGateVerdict::NeedsConfirm
                } else if raw_permit {
                    JevGateVerdict::ProposalOnly
                } else {
                    JevGateVerdict::Reject
                }
            }
            JevAttestationTier::Unvalidated
            | JevAttestationTier::Mock
            | JevAttestationTier::OfflineFallback => {
                if raw_permit {
                    JevGateVerdict::NeedsConfirm
                } else {
                    JevGateVerdict::Reject
                }
            }
        };
    }

    match tier {
        JevAttestationTier::Validated | JevAttestationTier::LocalCalibrated => {
            if in_abstention {
                JevGateVerdict::NeedsConfirm
            } else if raw_permit {
                JevGateVerdict::Permit
            } else {
                JevGateVerdict::Reject
            }
        }
        JevAttestationTier::Unvalidated
        | JevAttestationTier::Mock
        | JevAttestationTier::OfflineFallback => JevGateVerdict::NeedsConfirm,
    }
}

pub fn enforce_jev_tier_for_op(
    op: &str,
    tier: JevAttestationTier,
    raw_permit: bool,
    in_abstention: bool,
) -> JevGateVerdict {
    match JevOperation::parse_strict(op) {
        Some(parsed) => enforce_jev_tier_for_operation(parsed, tier, raw_permit, in_abstention),
        None => {
            // Fail closed on unrecognized free-string operation names so callers
            // cannot bypass `review` Validated-only rules via typos like `review-action`.
            if raw_permit {
                JevGateVerdict::NeedsConfirm
            } else {
                JevGateVerdict::Reject
            }
        }
    }
}

/// Serialize a `serde_json::Value` deterministically with sorted object keys.
pub fn canonical_json_string(value: &Value) -> String {
    let mut out = String::new();
    write_canonical_json(value, &mut out);
    out
}

fn write_canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, &Value> = map.iter().collect();
            out.push('{');
            for (idx, (k, v)) in sorted.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let key_json = serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string());
                out.push_str(&key_json);
                out.push(':');
                write_canonical_json(v, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        other => {
            let encoded = serde_json::to_string(other).unwrap_or_else(|_| "null".to_string());
            out.push_str(&encoded);
        }
    }
}

pub fn compute_jev_receipt_v2(
    task: &str,
    proposal: &str,
    decision: &str,
    backend_kind: JevBackendKind,
    model: &str,
    tier: JevAttestationTier,
) -> String {
    let mut backend = Map::new();
    backend.insert(
        "kind".to_string(),
        Value::String(backend_kind.as_str().to_string()),
    );
    backend.insert("model".to_string(), Value::String(model.to_string()));
    backend.insert("tier".to_string(), Value::String(tier.as_str().to_string()));

    let mut root = Map::new();
    root.insert("v".to_string(), Value::from(JEV_RECEIPT_VERSION));
    root.insert("task".to_string(), Value::String(task.to_string()));
    root.insert("proposal".to_string(), Value::String(proposal.to_string()));
    root.insert("decision".to_string(), Value::String(decision.to_string()));
    root.insert("backend".to_string(), Value::Object(backend));

    let canonical = canonical_json_string(&Value::Object(root));
    sha256_hex(canonical.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn abstention_calibration_and_url_pinning() {
        assert!(!is_noul_in_abstention_band_bps(3999));
        assert!(is_noul_in_abstention_band_bps(4000));
        assert!(is_noul_in_abstention_band_bps(6000));
        assert!(!is_noul_in_abstention_band_bps(6001));

        assert!(is_calibration_valid_bps(8500, 9000));
        assert!(!is_calibration_valid_bps(8499, 9000));
        assert!(!is_calibration_valid_bps(9000, 8499));

        assert!(
            validate_jev_backend_url(JevBackendKind::Api, "https://api.typesafe.ai/v1").is_ok()
        );
        assert!(validate_jev_backend_url(
            JevBackendKind::GeminiDecision,
            "https://generativelanguage.googleapis.com/v1beta"
        )
        .is_ok());
        assert!(
            validate_jev_backend_url(JevBackendKind::Api, "http://api.typesafe.ai/v1").is_err()
        );
        assert!(
            validate_jev_backend_url(JevBackendKind::Api, "https://api.typesafe.ai:443/v1")
                .is_err()
        );
        assert!(
            validate_jev_backend_url(JevBackendKind::Api, "https://u@api.typesafe.ai/v1").is_err()
        );
        assert!(
            validate_jev_backend_url(JevBackendKind::Api, "https://api.typesafe.ai/v1?x=1")
                .is_err()
        );
        assert!(
            validate_jev_backend_url(JevBackendKind::Api, "https://api.typesafe.ai/v1/../x")
                .is_err()
        );
        assert!(
            validate_jev_backend_url(JevBackendKind::LocalQevGateway, "http://127.0.0.1:8080")
                .is_ok()
        );
        assert!(validate_jev_backend_url(JevBackendKind::Ollama, "http://[::1]:11434").is_ok());
        assert!(validate_jev_backend_url(
            JevBackendKind::LmStudio,
            "http://169.254.169.254/latest"
        )
        .is_err());
        assert!(
            validate_jev_backend_url(JevBackendKind::OfflineFallback, "http://127.0.0.1:1")
                .is_err()
        );
    }

    #[test]
    fn tier_enforcement_and_canonical_receipt_v2() {
        assert_eq!(
            enforce_jev_tier_for_op("review", JevAttestationTier::Validated, true, false),
            JevGateVerdict::Permit
        );
        assert_eq!(
            enforce_jev_tier_for_op("review", JevAttestationTier::LocalCalibrated, true, false),
            JevGateVerdict::ProposalOnly
        );
        assert_eq!(
            enforce_jev_tier_for_op("review", JevAttestationTier::Unvalidated, true, false),
            JevGateVerdict::NeedsConfirm
        );
        assert_eq!(
            enforce_jev_tier_for_op("review", JevAttestationTier::Mock, false, false),
            JevGateVerdict::Reject
        );
        assert_eq!(
            enforce_jev_tier_for_op(
                "gate-tool",
                JevAttestationTier::LocalCalibrated,
                true,
                false
            ),
            JevGateVerdict::Permit
        );
        assert_eq!(
            enforce_jev_tier_for_op("gate-tool", JevAttestationTier::Validated, true, true),
            JevGateVerdict::NeedsConfirm
        );
        assert_eq!(
            enforce_jev_tier_for_op(
                "decide-action",
                JevAttestationTier::Unvalidated,
                true,
                false
            ),
            JevGateVerdict::NeedsConfirm
        );
        assert_eq!(
            enforce_jev_tier_for_op("moderate", JevAttestationTier::Validated, false, false),
            JevGateVerdict::Reject
        );

        let a = canonical_json_string(&json!({"z": 1, "a": {"d": 2, "b": 3}}));
        let b = canonical_json_string(&json!({"a": {"b": 3, "d": 2}, "z": 1}));
        assert_eq!(a, b);
        assert_eq!(a, r#"{"a":{"b":3,"d":2},"z":1}"#);

        let h1 = compute_jev_receipt_v2(
            "t1",
            "p1",
            "permit",
            JevBackendKind::LocalQevGateway,
            "qev-1",
            JevAttestationTier::LocalCalibrated,
        );
        let h2 = compute_jev_receipt_v2(
            "t1",
            "p1",
            "permit",
            JevBackendKind::LocalQevGateway,
            "qev-1",
            JevAttestationTier::LocalCalibrated,
        );
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 64);
        assert_ne!(
            h1,
            compute_jev_receipt_v2(
                "t1",
                "p1",
                "reject",
                JevBackendKind::LocalQevGateway,
                "qev-1",
                JevAttestationTier::LocalCalibrated,
            )
        );
    }

    #[test]
    fn m3_unknown_op_strings_fail_closed() {
        assert_eq!(
            JevOperation::parse_strict("review"),
            Some(JevOperation::Review)
        );
        assert_eq!(JevOperation::parse_strict("review-action"), None);
        assert_eq!(JevOperation::parse_strict("gate-tool-bypass"), None);
        assert_eq!(
            enforce_jev_tier_for_op("review-action", JevAttestationTier::Validated, true, false),
            JevGateVerdict::NeedsConfirm
        );
        assert_eq!(
            enforce_jev_tier_for_op("review-action", JevAttestationTier::Validated, false, false),
            JevGateVerdict::Reject
        );
        assert_eq!(
            enforce_jev_tier_for_operation(
                JevOperation::Review,
                JevAttestationTier::LocalCalibrated,
                true,
                false
            ),
            JevGateVerdict::ProposalOnly
        );
    }
}
