//! 1:1 Rust mirror of `rattle/crates/policy_gate`.

use crate::env_filter::redact_secrets;
use jeo_bot_types::AccessMode;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use thiserror::Error;

pub const READONLY_TOOL_COUNT: u32 = 5;
pub const READONLY_BOT_TOOLS: [&str; 5] = ["read", "find", "search", "ls", "jeox"];
pub const SKILL_TOON_MAX_BYTES: u32 = 1536;
pub const DEFAULT_SKILL_TOP_K: u32 = 3;
pub const DEFAULT_RECALL_TOP_K: u32 = 6;
pub const DEFAULT_CORE_MEMORY_BUDGET_CHARS: u32 = 4096;
pub const DEFAULT_RECALL_MEMORY_BUDGET_CHARS: u32 = 3072;
pub const DEFAULT_SKILLS_BUDGET_CHARS: u32 = 6144;
pub const DEFAULT_ROOM_WINDOW_MESSAGES: u32 = 16;
pub const DEFAULT_ROOM_WINDOW_MAX_CHARS: u32 = 16384;
pub const DISCORD_MAX_MESSAGE_CHARS: u32 = 2000;
pub const SLACK_MAX_MESSAGE_CHARS: u32 = 3500;
pub const WEBHOOK_REPLAY_WINDOW_SECS: u64 = 300;
pub const CHANNEL_POLL_MIN_INTERVAL_SECS: u64 = 5;
pub const CHANNEL_POLL_MAX_INTERVAL_SECS: u64 = 3600;
pub const CHANNEL_POLL_MAX_BACKOFF_SECS: u64 = 300;
pub const MAX_CHANNEL_LISTENERS: u32 = 16;
pub const MAX_CHANNEL_WEBHOOK_BODY_BYTES: u32 = 262144;
pub const MAX_ROUTER_FALLBACK_HOPS: u32 = 5;
pub const ROUTER_CIRCUIT_BREAKER_THRESHOLD: u32 = 3;
pub const ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS: u64 = 60;
pub const MAX_ROUTER_COOLDOWN_SECS: u64 = 86400;
pub const MAX_PROXY_REQUEST_BODY_BYTES: u32 = 1048576;
pub const MAX_PROXY_MESSAGES: u32 = 128;
pub const MAX_BOT_SLUG_LEN: usize = 48;
pub const MAX_BOT_NAME_LEN: usize = 64;

/// Normalized (lowercased, `-` and `_` stripped) secret JSON key names.
pub const FORBIDDEN_SECRET_NORMALIZED_KEYS: &[&str] = &[
    "token",
    "bottoken",
    "authtoken",
    "accesstoken",
    "refreshtoken",
    "idtoken",
    "apikey",
    "xapikey",
    "xgoogapikey",
    "secret",
    "secretkey",
    "secretaccesskey",
    "clientsecret",
    "webhooksecret",
    "signingsecret",
    "privatekey",
    "password",
    "passwd",
    "pwd",
    "passphrase",
    "credential",
    "credentials",
    "authorization",
    "bearer",
    "cookie",
];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyGateError {
    #[error("invalid bot slug '{0}': must match ^[a-z0-9]+(?:-[a-z0-9]+)*$ (1..=48 chars)")]
    InvalidSlug(String),
    #[error("invalid bot name: must be 1..=64 chars without control characters")]
    InvalidName,
    #[error("invalid workspace path: {0}")]
    InvalidWorkspace(String),
    #[error("forbidden raw secret key '{key}' found at '{path}'")]
    RawSecretKey { key: String, path: String },
    #[error("value at '{path}' appears to contain a raw secret")]
    RawSecretValue { path: String },
}

pub fn is_readonly_tool(tool: &str) -> bool {
    let normalized = tool.trim().to_ascii_lowercase();
    READONLY_BOT_TOOLS.contains(&normalized.as_str())
}

pub fn is_tool_allowed(mode: AccessMode, tool: &str) -> bool {
    match mode {
        AccessMode::Readonly => is_readonly_tool(tool),
        AccessMode::WorktreeWrite | AccessMode::Full => !tool.trim().is_empty(),
    }
}

/// Resolve effective tool allowlist for a bot.
/// - `Some(vec![])` means NO tools allowed (caller must pass no tools).
/// - `None` means inherit all session tools (only possible for non-readonly modes).
pub fn resolve_effective_tools(
    mode: AccessMode,
    tools_allow: Option<&[String]>,
) -> Option<Vec<String>> {
    match tools_allow {
        Some(list) => {
            let mut seen = BTreeSet::new();
            let mut out = Vec::new();
            for item in list {
                let clean = item.trim().to_ascii_lowercase();
                if clean.is_empty() {
                    continue;
                }
                if mode == AccessMode::Readonly && !is_readonly_tool(&clean) {
                    continue;
                }
                if seen.insert(clean.clone()) {
                    out.push(clean);
                }
            }
            Some(out)
        }
        None => match mode {
            AccessMode::Readonly => Some(
                READONLY_BOT_TOOLS
                    .iter()
                    .map(|t| (*t).to_string())
                    .collect(),
            ),
            AccessMode::WorktreeWrite | AccessMode::Full => None,
        },
    }
}

pub fn is_mcp_allowed(mode: AccessMode, paused: bool, allow_mcp_in_readonly: bool) -> bool {
    if paused {
        return false;
    }
    match mode {
        AccessMode::Readonly => allow_mcp_in_readonly,
        AccessMode::WorktreeWrite | AccessMode::Full => true,
    }
}

pub fn clamp_fallback_hops(hops: u32) -> u32 {
    hops.clamp(1, MAX_ROUTER_FALLBACK_HOPS)
}

pub fn should_trip_circuit_breaker(consecutive_failures: u32) -> bool {
    consecutive_failures >= ROUTER_CIRCUIT_BREAKER_THRESHOLD
}

pub fn clamp_router_cooldown_secs(secs: u64) -> u64 {
    secs.min(MAX_ROUTER_COOLDOWN_SECS)
}

pub fn is_valid_channel_poll_interval(secs: u64) -> bool {
    (CHANNEL_POLL_MIN_INTERVAL_SECS..=CHANNEL_POLL_MAX_INTERVAL_SECS).contains(&secs)
}

pub fn next_channel_poll_backoff_secs(base_interval: u64, consecutive_errors: u32) -> u64 {
    let effective_base = base_interval.clamp(
        CHANNEL_POLL_MIN_INTERVAL_SECS,
        CHANNEL_POLL_MAX_INTERVAL_SECS,
    );
    let capped_errors = consecutive_errors.min(4);
    let factor: u64 = 1u64 << capped_errors;
    let scaled = effective_base.saturating_mul(factor);
    let ceil_backoff = effective_base.max(CHANNEL_POLL_MAX_BACKOFF_SECS);
    scaled.min(ceil_backoff).min(CHANNEL_POLL_MAX_INTERVAL_SECS)
}

pub fn is_within_replay_window(delta_secs: u64) -> bool {
    delta_secs <= WEBHOOK_REPLAY_WINDOW_SECS
}

pub fn validate_bot_slug(slug: &str) -> Result<(), PolicyGateError> {
    if crate::promotion_gate::is_reserved_bot_slug(slug) {
        return Err(PolicyGateError::InvalidSlug(slug.to_string()));
    }
    if slug.is_empty() || slug.len() > MAX_BOT_SLUG_LEN {
        return Err(PolicyGateError::InvalidSlug(slug.to_string()));
    }
    let bytes = slug.as_bytes();
    if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
        return Err(PolicyGateError::InvalidSlug(slug.to_string()));
    }
    let mut prev_dash = false;
    for &b in bytes {
        if b.is_ascii_lowercase() || b.is_ascii_digit() {
            prev_dash = false;
        } else if b == b'-' {
            if prev_dash {
                return Err(PolicyGateError::InvalidSlug(slug.to_string()));
            }
            prev_dash = true;
        } else {
            return Err(PolicyGateError::InvalidSlug(slug.to_string()));
        }
    }
    Ok(())
}

pub fn slugify_bot_name(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= MAX_BOT_SLUG_LEN {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "bot".to_string()
    } else {
        out
    }
}

/// `base`, or `base-2`, `base-3` and so on, cut so that it stays a valid slug.
pub fn numbered_bot_slug(base: &str, n: u32) -> String {
    if n < 2 {
        return base.to_string();
    }
    let end = format!("-{n}");
    let room = MAX_BOT_SLUG_LEN - end.len();
    let base = base.get(..room).unwrap_or(base).trim_end_matches('-');
    format!("{base}{end}")
}

pub fn validate_bot_name(name: &str) -> Result<(), PolicyGateError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_BOT_NAME_LEN {
        return Err(PolicyGateError::InvalidName);
    }
    if trimmed.chars().any(|c| (c as u32) < 0x20 || c == '\x7f') {
        return Err(PolicyGateError::InvalidName);
    }
    Ok(())
}

pub fn validate_workspace_path(
    workspace: &Path,
    forbidden_roots: &[&Path],
) -> Result<std::path::PathBuf, PolicyGateError> {
    let raw = workspace.to_string_lossy();
    if raw.trim().is_empty() || raw.contains(['\0', '\r', '\n']) {
        return Err(PolicyGateError::InvalidWorkspace(
            "path is empty or contains control characters".to_string(),
        ));
    }
    let canonical = fs::canonicalize(workspace).map_err(|e| {
        PolicyGateError::InvalidWorkspace(format!("cannot canonicalize '{}': {e}", raw))
    })?;
    if !canonical.is_dir() {
        return Err(PolicyGateError::InvalidWorkspace(format!(
            "'{}' is not a directory",
            canonical.display()
        )));
    }
    for root in forbidden_roots {
        let target_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if target_root.is_absolute()
            && (canonical.starts_with(&target_root) || target_root.starts_with(&canonical))
        {
            return Err(PolicyGateError::InvalidWorkspace(format!(
                "'{}' overlaps protected config root '{}'",
                canonical.display(),
                target_root.display()
            )));
        }
    }
    Ok(canonical)
}

/// Strictly parse an `http://` or `https://` URL host (rejecting userinfo) and
/// return `(scheme_lower, exact_host_lower, has_query)`.
pub fn parse_http_url_host(url: &str) -> Option<(String, String, bool)> {
    if url
        .chars()
        .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return None;
    }
    let (scheme, rest) = if let Some(idx) = url.find("://") {
        let sc = url[..idx].to_ascii_lowercase();
        if sc != "http" && sc != "https" {
            return None;
        }
        (sc, &url[idx + 3..])
    } else {
        return None;
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = if let Some(after_bracket) = authority.strip_prefix('[') {
        let close = after_bracket.find(']')?;
        let ipv6 = &after_bracket[..close];
        let trailing = &after_bracket[close + 1..];
        if !trailing.is_empty() && !trailing.starts_with(':') {
            return None;
        }
        if let Some(port) = trailing.strip_prefix(':') {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        ipv6.to_ascii_lowercase()
    } else if let Some((h, port)) = authority.rsplit_once(':') {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        h.to_ascii_lowercase()
    } else {
        authority.to_ascii_lowercase()
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme, host, url.contains('?')))
}

pub fn is_exact_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

pub fn assert_no_raw_bot_secrets(value: &Value) -> Result<(), PolicyGateError> {
    check_value_recursive(value, "$")
}

fn check_value_recursive(value: &Value, path: &str) -> Result<(), PolicyGateError> {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let norm: String = k
                    .chars()
                    .filter(|c| *c != '-' && *c != '_')
                    .flat_map(char::to_lowercase)
                    .collect();
                if FORBIDDEN_SECRET_NORMALIZED_KEYS.contains(&norm.as_str()) {
                    return Err(PolicyGateError::RawSecretKey {
                        key: k.clone(),
                        path: format!("{path}.{k}"),
                    });
                }
                check_value_recursive(v, &format!("{path}.{k}"))?;
            }
        }
        Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                check_value_recursive(item, &format!("{path}[{idx}]"))?;
            }
        }
        Value::String(s) => {
            let report = redact_secrets(s);
            if report.redacted_lines > 0 || report.dropped_key_blocks > 0 {
                return Err(PolicyGateError::RawSecretValue {
                    path: path.to_string(),
                });
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn readonly_tool_gate_intersects_strictly() {
        assert!(is_readonly_tool("read"));
        assert!(is_readonly_tool("jeox"));
        assert!(!is_readonly_tool("bash"));
        assert!(!is_readonly_tool("write"));

        let allow = vec!["read".into(), "bash".into(), "jeox".into()];
        assert_eq!(
            resolve_effective_tools(AccessMode::Readonly, Some(&allow)),
            Some(vec!["read".to_string(), "jeox".to_string()])
        );
        assert_eq!(
            resolve_effective_tools(AccessMode::Readonly, Some(&[])),
            Some(vec![])
        );
        assert_eq!(resolve_effective_tools(AccessMode::Full, None), None);
        assert_eq!(
            resolve_effective_tools(AccessMode::Readonly, None)
                .expect("readonly tools")
                .len(),
            READONLY_TOOL_COUNT as usize
        );
    }

    #[test]
    fn mcp_gate_blocks_paused_and_default_readonly() {
        assert!(!is_mcp_allowed(AccessMode::Full, true, true));
        assert!(!is_mcp_allowed(AccessMode::Readonly, false, false));
        assert!(is_mcp_allowed(AccessMode::Readonly, false, true));
        assert!(is_mcp_allowed(AccessMode::WorktreeWrite, false, false));
    }

    #[test]
    fn slug_secret_and_loopback_guards() {
        assert!(validate_bot_slug("secretary").is_ok());
        assert!(validate_bot_slug("release-ops-2").is_ok());
        assert!(validate_bot_slug("-bad").is_err());
        assert!(validate_bot_slug("bad--slug").is_err());
        assert!(validate_bot_slug("BadSlug").is_err());
        assert!(validate_bot_slug("../escape").is_err());
        assert_eq!(slugify_bot_name("Release Ops #1!"), "release-ops-1");
        let korean = slugify_bot_name("내 비서");
        assert_eq!(numbered_bot_slug(&korean, 1), "bot");
        assert_eq!(numbered_bot_slug(&korean, 2), "bot-2");
        for long in ["a".repeat(MAX_BOT_SLUG_LEN), "ab-".repeat(16)] {
            let long = long.trim_end_matches('-');
            for n in [2, 10, u32::MAX] {
                let slug = numbered_bot_slug(long, n);
                assert!(slug.ends_with(&format!("-{n}")), "{slug}");
                validate_bot_slug(&slug).unwrap();
            }
        }

        assert!(assert_no_raw_bot_secrets(&json!({"slug": "sec", "name": "Sec"})).is_ok());
        assert!(assert_no_raw_bot_secrets(&json!({"nested": {"api_key": "nope"}})).is_err());
        assert!(assert_no_raw_bot_secrets(&json!({"x-api-key": "nope"})).is_err());
        assert!(assert_no_raw_bot_secrets(&json!({"webhook_secret": "nope"})).is_err());
        assert!(assert_no_raw_bot_secrets(&json!({"botToken": "nope"})).is_err());
        assert!(assert_no_raw_bot_secrets(
            &json!({"description": "sk-ant-api03-1234567890abcdef"})
        )
        .is_err());

        assert!(is_exact_loopback_host(
            &parse_http_url_host("http://127.0.0.1:8080/mcp").unwrap().1
        ));
        assert!(is_exact_loopback_host(
            &parse_http_url_host("http://[::1]:8080/mcp").unwrap().1
        ));
        assert!(!is_exact_loopback_host(
            &parse_http_url_host("http://localhost.attacker.com/mcp")
                .unwrap()
                .1
        ));
        assert!(!is_exact_loopback_host(
            &parse_http_url_host("http://127.0.0.1.nip.io/hook")
                .unwrap()
                .1
        ));
        assert!(parse_http_url_host("http://[::1].attacker.com/mcp").is_none());
        assert!(parse_http_url_host("https://user:pass@example.com").is_none());
    }

    #[test]
    fn channel_poll_backoff_and_router_cooldown_boundaries() {
        assert!(!is_valid_channel_poll_interval(0));
        assert!(!is_valid_channel_poll_interval(4));
        assert!(is_valid_channel_poll_interval(5));
        assert!(is_valid_channel_poll_interval(3600));
        assert!(!is_valid_channel_poll_interval(3601));
        assert!(!is_valid_channel_poll_interval(u64::MAX));

        assert_eq!(clamp_fallback_hops(0), 1);
        assert_eq!(clamp_fallback_hops(3), 3);
        assert_eq!(clamp_fallback_hops(99), MAX_ROUTER_FALLBACK_HOPS);

        assert!(!should_trip_circuit_breaker(2));
        assert!(should_trip_circuit_breaker(3));
        assert!(should_trip_circuit_breaker(u32::MAX));

        assert_eq!(clamp_router_cooldown_secs(0), 0);
        assert_eq!(clamp_router_cooldown_secs(60), 60);
        assert_eq!(clamp_router_cooldown_secs(86400), 86400);
        assert_eq!(clamp_router_cooldown_secs(86401), 86400);
        assert_eq!(clamp_router_cooldown_secs(u64::MAX), 86400);

        assert!(is_within_replay_window(0));
        assert!(is_within_replay_window(300));
        assert!(!is_within_replay_window(301));
        assert!(!is_within_replay_window(u64::MAX));

        // Base 0 clamps to CHANNEL_POLL_MIN_INTERVAL_SECS (5)
        assert_eq!(next_channel_poll_backoff_secs(0, 0), 5);
        assert_eq!(next_channel_poll_backoff_secs(0, 1), 10);
        assert_eq!(next_channel_poll_backoff_secs(4, 2), 20);

        // Escalation and cap across consecutive_errors = 0..=10
        let expected_base_5 = [5, 10, 20, 40, 80, 80, 80, 80, 80, 80, 80];
        for (errs, &want) in expected_base_5.iter().enumerate() {
            assert_eq!(next_channel_poll_backoff_secs(5, errs as u32), want);
        }
        let expected_base_30 = [30, 60, 120, 240, 300, 300, 300, 300, 300, 300, 300];
        for (errs, &want) in expected_base_30.iter().enumerate() {
            assert_eq!(next_channel_poll_backoff_secs(30, errs as u32), want);
        }
        // Large valid bases keep their own interval without shrinking below base or exceeding 3600
        assert_eq!(next_channel_poll_backoff_secs(600, 0), 600);
        assert_eq!(next_channel_poll_backoff_secs(600, 4), 600);
        assert_eq!(next_channel_poll_backoff_secs(3600, 10), 3600);
        assert_eq!(next_channel_poll_backoff_secs(3601, 0), 3600);
        assert_eq!(next_channel_poll_backoff_secs(u64::MAX, 10), 3600);
    }
}
