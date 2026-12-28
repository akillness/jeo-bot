//! Smart router policy: provider/model validation, deterministic zero-LLM task
//! classification, strict SSRF host pinning for provider base URLs, and
//! circuit-breaker/hop-limit helpers.

use crate::channels::{validate_env_var_name, ChannelPolicyError};
use crate::policy_gate::{
    assert_no_raw_bot_secrets, is_exact_loopback_host, parse_http_url_host, PolicyGateError,
    MAX_ROUTER_FALLBACK_HOPS, ROUTER_CIRCUIT_BREAKER_THRESHOLD,
};
use jeo_bot_types::{
    ApiAuthSource, ProviderCredentialEntry, RouterConfig, RouterProfile, TaskKind,
};
use std::net::IpAddr;
use thiserror::Error;

pub const SUPPORTED_ROUTER_PROVIDERS: [&str; 15] = [
    "anthropic",
    "openai",
    "gemini",
    "openrouter",
    "claude-cli",
    "agy-cli",
    "codex-cli",
    "jeo-cli",
    "gemini-cli",
    "opencode-cli",
    "pi-cli",
    "ollama",
    "llama-cpp",
    "vllm",
    "mock",
];

pub const API_VAULT_PROVIDERS: [&str; 7] = [
    "openai",
    "anthropic",
    "gemini",
    "openrouter",
    "ollama",
    "llama-cpp",
    "vllm",
];

pub const MAX_API_KEY_LEN: usize = 512;

pub const MAX_ROUTER_MODEL_LEN: usize = 128;
pub const MAX_ROUTER_COOLDOWN_SECS: u64 = 86_400;
pub const MAX_ROUTER_TIMEOUT_SECS: u64 = 600;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RouterPolicyError {
    #[error("unsupported router provider (expected one of: anthropic, openai, gemini, openrouter, claude-cli, agy-cli, codex-cli, jeo-cli, gemini-cli, opencode-cli, pi-cli, ollama, llama-cpp, vllm, mock)")]
    UnsupportedProvider,
    #[error("invalid model identifier: must be 1..=128 safe characters without leading '-' or path traversal")]
    InvalidModel,
    #[error("env var policy error: {0}")]
    EnvVar(#[from] ChannelPolicyError),
    #[error("SSRF policy rejected base_url for provider '{provider}': {reason}")]
    SsrfRejected { provider: String, reason: String },
    #[error("invalid router config: {0}")]
    InvalidConfig(String),
    #[error("secret policy error: {0}")]
    Secret(#[from] PolicyGateError),
}

pub fn validate_router_provider_name(provider: &str) -> Result<String, RouterPolicyError> {
    let norm = match provider.trim().to_ascii_lowercase().as_str() {
        "anthropic" | "claude" => "anthropic",
        "openai" | "codex" | "openai-compat" => "openai",
        "gemini" | "google" => "gemini",
        "openrouter" => "openrouter",
        "claude-cli" | "claude-code" | "claude_cli" | "claude_code" => "claude-cli",
        "agy" | "agy-cli" | "antigravity" => "agy-cli",
        "codex-cli" | "codex_cli" => "codex-cli",
        "jeo" | "jeo-cli" | "jeo-code" | "jeo_cli" | "jeo_code" => "jeo-cli",
        "gemini-cli" | "gemini_cli" => "gemini-cli",
        "opencode" | "opencode-cli" | "opencode_cli" => "opencode-cli",
        "pi" | "pi-cli" | "pi_cli" => "pi-cli",
        "ollama" | "local" => "ollama",
        "llama-cpp" | "llamacpp" | "llama.cpp" | "llama_cpp" | "llama-server" => "llama-cpp",
        "vllm" | "vllm-server" | "vllm_server" => "vllm",
        "mock" | "dry-run" | "offline" => "mock",
        _ => return Err(RouterPolicyError::UnsupportedProvider),
    };
    Ok(norm.to_string())
}

pub fn validate_router_model_name(model: &str) -> Result<(), RouterPolicyError> {
    let trimmed = model.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ROUTER_MODEL_LEN
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.contains(['\\', '?', '#', '\0'])
        || trimmed
            .chars()
            .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return Err(RouterPolicyError::InvalidModel);
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b':'))
    {
        return Err(RouterPolicyError::InvalidModel);
    }
    let lower = trimmed.to_ascii_lowercase();
    const SECRET_PREFIXES_CI: &[&str] = &[
        "sk-", "ghp_", "gho_", "ghu_", "xoxb-", "xoxp-", "xoxa-", "xapp-", "xoxs-", "xoxe-",
    ];
    if SECRET_PREFIXES_CI.iter().any(|p| lower.starts_with(p))
        || trimmed.starts_with("AIza")
        || trimmed.starts_with("AKIA")
    {
        return Err(RouterPolicyError::Secret(PolicyGateError::RawSecretValue {
            path: "$.model".to_string(),
        }));
    }
    assert_no_raw_bot_secrets(&serde_json::json!({ "model": trimmed }))?;
    Ok(())
}

pub fn default_api_key_env_for_provider(provider: &str) -> Option<&'static str> {
    match provider {
        "anthropic" => Some("ANTHROPIC_API_KEY"),
        "openai" => Some("OPENAI_API_KEY"),
        "gemini" => Some("GEMINI_API_KEY"),
        "openrouter" => Some("OPENROUTER_API_KEY"),
        "llama-cpp" => Some("LLAMA_CPP_API_KEY"),
        "vllm" => Some("VLLM_API_KEY"),
        _ => None,
    }
}

pub fn validate_api_vault_provider_name(provider: &str) -> Result<String, RouterPolicyError> {
    let norm = validate_router_provider_name(provider)?;
    if API_VAULT_PROVIDERS.contains(&norm.as_str()) {
        Ok(norm)
    } else {
        Err(RouterPolicyError::InvalidConfig(
            "unsupported API credential provider (expected: openai, anthropic, gemini, openrouter, ollama, llama-cpp, vllm)"
                .to_string(),
        ))
    }
}

pub fn validate_api_key_secret_format(raw: &str) -> Result<String, RouterPolicyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RouterPolicyError::InvalidConfig(
            "api key cannot be empty".to_string(),
        ));
    }
    if trimmed.len() > MAX_API_KEY_LEN {
        return Err(RouterPolicyError::InvalidConfig(format!(
            "api key exceeds maximum length ({MAX_API_KEY_LEN} bytes)"
        )));
    }
    if trimmed
        .chars()
        .any(|c| c == '\0' || c == '\r' || c == '\n' || c.is_ascii_control())
    {
        return Err(RouterPolicyError::InvalidConfig(
            "api key contains forbidden control characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_provider_credential_entry(
    entry: &ProviderCredentialEntry,
) -> Result<(), RouterPolicyError> {
    let norm = validate_api_vault_provider_name(&entry.provider)?;
    validate_router_model_name(&entry.default_model)?;
    if let Some(ref env_name) = entry.api_key_env {
        validate_env_var_name("api_key_env", env_name)?;
    }
    if let Some(ref base_url) = entry.base_url {
        validate_provider_base_url(&norm, base_url)?;
    }
    let non_secret_meta = serde_json::json!({
        "provider": &norm,
        "default_model": &entry.default_model,
        "api_key_env": &entry.api_key_env,
        "base_url": &entry.base_url,
    });
    assert_no_raw_bot_secrets(&non_secret_meta)?;
    if norm == "ollama" {
        if entry.auth_source != ApiAuthSource::Local {
            return Err(RouterPolicyError::InvalidConfig(
                "ollama must use auth_source 'local'".to_string(),
            ));
        }
        if entry.api_key.is_some() || entry.api_key_env.is_some() {
            return Err(RouterPolicyError::InvalidConfig(
                "ollama does not accept api_key or api_key_env".to_string(),
            ));
        }
        return Ok(());
    }
    if matches!(norm.as_str(), "llama-cpp" | "vllm") {
        return match entry.auth_source {
            ApiAuthSource::Local => {
                if entry.api_key.is_some() {
                    return Err(RouterPolicyError::InvalidConfig(format!(
                        "{norm} local auth_source must not contain a stored api_key"
                    )));
                }
                Ok(())
            }
            ApiAuthSource::StoredKey => {
                let Some(ref raw_key) = entry.api_key else {
                    return Err(RouterPolicyError::InvalidConfig(
                        "stored_key provider entry requires a non-empty api_key".to_string(),
                    ));
                };
                validate_api_key_secret_format(raw_key)?;
                Ok(())
            }
            ApiAuthSource::EnvVar => {
                if entry.api_key.is_some() {
                    return Err(RouterPolicyError::InvalidConfig(
                        "env_var provider entry must not contain a stored api_key".to_string(),
                    ));
                }
                Ok(())
            }
        };
    }
    match entry.auth_source {
        ApiAuthSource::Local => Err(RouterPolicyError::InvalidConfig(
            "cloud API providers cannot use auth_source 'local'".to_string(),
        )),
        ApiAuthSource::StoredKey => {
            let Some(ref raw_key) = entry.api_key else {
                return Err(RouterPolicyError::InvalidConfig(
                    "stored_key provider entry requires a non-empty api_key".to_string(),
                ));
            };
            validate_api_key_secret_format(raw_key)?;
            Ok(())
        }
        ApiAuthSource::EnvVar => {
            if entry.api_key.is_some() {
                return Err(RouterPolicyError::InvalidConfig(
                    "env_var provider entry must not contain a stored api_key".to_string(),
                ));
            }
            if entry.api_key_env.is_none() && default_api_key_env_for_provider(&norm).is_none() {
                return Err(RouterPolicyError::InvalidConfig(
                    "env_var provider entry requires api_key_env".to_string(),
                ));
            }
            Ok(())
        }
    }
}

pub fn clamp_fallback_hops(hops: u32) -> u32 {
    hops.clamp(1, MAX_ROUTER_FALLBACK_HOPS)
}

pub fn should_trip_circuit_breaker(consecutive_failures: u32) -> bool {
    consecutive_failures >= ROUTER_CIRCUIT_BREAKER_THRESHOLD
}

/// Deterministic zero-LLM prompt classifier returning `Fast | Balanced | Coding | Reasoning`.
pub fn classify_prompt_task(prompt: &str, explicit_profile: Option<RouterProfile>) -> TaskKind {
    match explicit_profile {
        Some(RouterProfile::Fast) => return TaskKind::Fast,
        Some(RouterProfile::Coding) => return TaskKind::Coding,
        Some(RouterProfile::Reasoning) => return TaskKind::Reasoning,
        Some(RouterProfile::Default | RouterProfile::Cheap | RouterProfile::Local) | None => {}
    }

    let trimmed = prompt.trim();
    let lower = trimmed.to_ascii_lowercase();

    const STRONG_CODING_SIGNALS: &[&str] = &[
        "```",
        "traceback (most recent call last)",
        "panicked at ",
        "stack backtrace",
        "diff --git",
        "\n@@ ",
        "\n+++ ",
        "\n--- ",
        "error[e",
        "typeerror:",
        "syntaxerror:",
        "cargo test",
        "cargo clippy",
        "pytest",
        "npm test",
    ];
    if STRONG_CODING_SIGNALS.iter().any(|sig| lower.contains(sig)) {
        return TaskKind::Coding;
    }

    const CODING_TOKENS: &[&str] = &[
        "fn ",
        "impl ",
        "struct ",
        "enum ",
        "pub fn",
        "async fn",
        "def ",
        "class ",
        "import ",
        "const ",
        "function ",
        "refactor",
        "debug",
        "compile",
        "rust",
        "typescript",
        "python",
        "sql",
        "regex",
        "dockerfile",
        "kubernetes",
        "리팩토링",
        "디버깅",
        "코드 리뷰",
        "버그",
        "함수",
        "구현해",
    ];
    const REASONING_TOKENS: &[&str] = &[
        "step by step",
        "step-by-step",
        "prove ",
        "proof",
        "theorem",
        "trade-off",
        "tradeoff",
        "architecture",
        "design doc",
        "root cause",
        "postmortem",
        "threat model",
        "security audit",
        "compare and contrast",
        "formal verification",
        "단계별",
        "증명",
        "아키텍처",
        "트레이드오프",
        "심층 분석",
        "근본 원인",
        "보안 감사",
    ];

    let coding_score: usize = CODING_TOKENS
        .iter()
        .filter(|tok| lower.contains(**tok))
        .count();
    let reasoning_score: usize = REASONING_TOKENS
        .iter()
        .filter(|tok| lower.contains(**tok))
        .count();

    let line_count = trimmed.lines().count();
    let char_count = trimmed.chars().count();

    if (line_count >= 20 || char_count >= 1200 || reasoning_score > 0) && coding_score < 2 {
        return TaskKind::Reasoning;
    }
    if coding_score >= 2 {
        return TaskKind::Coding;
    }
    if char_count <= 160 && line_count <= 3 && coding_score == 0 && reasoning_score == 0 {
        return TaskKind::Fast;
    }
    TaskKind::Balanced
}

fn pinned_cloud_host(provider: &str) -> Option<&'static str> {
    match provider {
        "anthropic" => Some("api.anthropic.com"),
        "openai" => Some("api.openai.com"),
        "gemini" => Some("generativelanguage.googleapis.com"),
        "openrouter" => Some("openrouter.ai"),
        _ => None,
    }
}

/// Strictly validate provider `base_url` against SSRF pinning rules.
/// - Cloud providers are pinned to official HTTPS hosts with no explicit port, userinfo, query, fragment, or IP literal.
/// - `ollama` is pinned to loopback (`127.0.0.1`, `localhost`, `::1`) over `http://` or `https://`.
/// - `claude-cli` and `mock` reject any `base_url`.
pub fn validate_provider_base_url(provider: &str, url: &str) -> Result<(), RouterPolicyError> {
    let norm = validate_router_provider_name(provider)?;
    let reject = |reason: &str| RouterPolicyError::SsrfRejected {
        provider: norm.clone(),
        reason: reason.to_string(),
    };

    if url.is_empty()
        || url
            .chars()
            .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return Err(reject("URL is empty or contains whitespace/control chars"));
    }
    if url.contains('#') || url.contains('\\') || url.contains('?') {
        return Err(reject(
            "URL queries, fragments, and backslashes are forbidden",
        ));
    }
    let lower_url = url.to_ascii_lowercase();
    if lower_url.contains("%2e") || lower_url.contains("%2f") || lower_url.contains("%5c") {
        return Err(reject("percent-encoded path separators/dots are forbidden"));
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(reject("missing scheme"));
    };
    let scheme_lower = scheme.to_ascii_lowercase();
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let path = &rest[authority_end..];
    if authority.is_empty() {
        return Err(reject("missing host"));
    }
    if authority.contains('@') {
        return Err(reject("userinfo (@) is forbidden"));
    }
    for seg in path.split('/') {
        if seg == ".." || seg == "." {
            return Err(reject("path traversal segments are forbidden"));
        }
    }

    if let Some(expected_host) = pinned_cloud_host(&norm) {
        if scheme_lower != "https" {
            return Err(reject("cloud provider scheme must be strictly https://"));
        }
        if authority.contains(':') || authority.contains('[') || authority.contains(']') {
            return Err(reject(
                "explicit ports and IPv6 literals are forbidden for cloud providers",
            ));
        }
        let host = authority.to_ascii_lowercase();
        if host.parse::<IpAddr>().is_ok() {
            return Err(reject("IP literal hosts are forbidden for cloud providers"));
        }
        if host != expected_host {
            return Err(reject(&format!(
                "host '{host}' is not pinned host '{expected_host}'"
            )));
        }
        return Ok(());
    }

    if norm == "ollama" {
        let Some((parsed_scheme, host, has_query)) = parse_http_url_host(url) else {
            return Err(reject("malformed ollama URL"));
        };
        if has_query || (parsed_scheme != "http" && parsed_scheme != "https") {
            return Err(reject(
                "ollama URL must use http:// or https:// without query parameters",
            ));
        }
        if let Some(port_str) = extract_optional_port(authority) {
            let port_num: u16 = port_str
                .parse()
                .ok()
                .filter(|p| *p >= 1)
                .ok_or_else(|| reject("invalid ollama port"))?;
            let _ = port_num;
        }
        if !is_exact_loopback_host(&host) {
            return Err(reject(&format!(
                "ollama host '{host}' must be loopback (127.0.0.1, localhost, or ::1)"
            )));
        }
        return Ok(());
    }

    if matches!(norm.as_str(), "llama-cpp" | "vllm") {
        let Some((parsed_scheme, host, has_query)) = parse_http_url_host(url) else {
            return Err(reject("malformed URL"));
        };
        if has_query || (parsed_scheme != "http" && parsed_scheme != "https") {
            return Err(reject(
                "URL must use http:// or https:// without query parameters",
            ));
        }
        if let Some(port_str) = extract_optional_port(authority) {
            let port_num: u16 = port_str
                .parse()
                .ok()
                .filter(|p| *p >= 1)
                .ok_or_else(|| reject("invalid port"))?;
            let _ = port_num;
        }
        if is_exact_loopback_host(&host) {
            return Ok(());
        }
        if parsed_scheme == "https" && is_safe_public_https_hostname(&host) {
            return Ok(());
        }
        return Err(reject(&format!(
            "{norm} host '{host}' must be loopback (http/https) or a public HTTPS hostname (no IP literals, private/local/rebind domains)"
        )));
    }

    Err(reject(&format!(
        "provider '{norm}' does not accept a base_url"
    )))
}

fn is_safe_public_https_hostname(host: &str) -> bool {
    if host.is_empty() || host.ends_with('.') || host.parse::<IpAddr>().is_ok() {
        return false;
    }
    if host == "localhost" || host.starts_with("localhost.") {
        return false;
    }
    const FORBIDDEN_SUFFIXES: &[&str] = &[
        ".localhost",
        ".local",
        ".internal",
        ".nip.io",
        ".xip.io",
        ".sslip.io",
        ".localtest.me",
    ];
    if FORBIDDEN_SUFFIXES.iter().any(|suf| host.ends_with(suf)) {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    if !labels.iter().all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }) {
        return false;
    }
    // Reject legacy numeric/octal/hex IPv4 literals (e.g. 169.254.43518, 0xa9.0xfe.0xa9.0xfe, 127.1, 0177.0.0.1).
    let last = labels[labels.len() - 1];
    let is_alpha_tld = last.len() >= 2 && last.bytes().all(|b| b.is_ascii_alphabetic());
    let is_punycode_tld = last.len() > 4
        && last.starts_with("xn--")
        && last[4..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    is_alpha_tld || is_punycode_tld
}

pub fn is_allowed_remote_env_var(provider: &str, env_name: &str) -> bool {
    let trimmed = env_name.trim();
    match provider {
        "llama-cpp" => trimmed == "LLAMA_CPP_API_KEY" || trimmed.starts_with("LLAMA_CPP_"),
        "vllm" => trimmed == "VLLM_API_KEY" || trimmed.starts_with("VLLM_"),
        _ => true,
    }
}

pub fn base_url_origin_key(default_url: &str, raw_url: Option<&str>) -> String {
    let candidate = raw_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_url);
    let with_scheme = if candidate.contains("://") {
        candidate.to_string()
    } else {
        format!("http://{candidate}")
    };
    let Some((scheme, host, _)) = parse_http_url_host(&with_scheme) else {
        return with_scheme.to_ascii_lowercase();
    };
    let rest = with_scheme.split_once("://").map(|(_, r)| r).unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let default_port = if scheme == "https" { 443u16 } else { 80u16 };
    let port = extract_optional_port(authority)
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(default_port);
    format!("{scheme}://{host}:{port}")
}

pub fn is_public_ip_addr(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _d] = v4.octets();
            if a == 0
                || a == 10
                || (a == 100 && (64..=127).contains(&b))
                || a == 127
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 0 && (c == 0 || c == 2))
                || (a == 192 && b == 168)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 224
            {
                return false;
            }
            true
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_ip_addr(IpAddr::V4(mapped));
            }
            if v6.is_unspecified() || v6.is_loopback() || v6.is_multicast() {
                return false;
            }
            let seg = v6.segments();
            // NAT64 well-known prefix 64:ff9b::/96 -> validate embedded IPv4
            if seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2..6] == [0, 0, 0, 0] {
                let embedded = std::net::Ipv4Addr::new(
                    (seg[6] >> 8) as u8,
                    seg[6] as u8,
                    (seg[7] >> 8) as u8,
                    seg[7] as u8,
                );
                return is_public_ip_addr(IpAddr::V4(embedded));
            }
            // 6to4 prefix 2002::/16 -> validate embedded IPv4
            if seg[0] == 0x2002 {
                let embedded = std::net::Ipv4Addr::new(
                    (seg[1] >> 8) as u8,
                    seg[1] as u8,
                    (seg[2] >> 8) as u8,
                    seg[2] as u8,
                );
                return is_public_ip_addr(IpAddr::V4(embedded));
            }
            // ULA fc00::/7, link-local fe80::/10, docs 2001:db8::/32
            if (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
                || (seg[0] == 0x2001 && seg[1] == 0x0db8)
            {
                return false;
            }
            true
        }
    }
}

fn extract_optional_port(authority: &str) -> Option<&str> {
    if let Some(after) = authority.strip_prefix('[') {
        let close = after.find(']')?;
        let trailing = &after[close + 1..];
        trailing.strip_prefix(':')
    } else {
        authority.rsplit_once(':').map(|(_, p)| p)
    }
}

pub fn validate_router_config(cfg: &RouterConfig) -> Result<(), RouterPolicyError> {
    let val =
        serde_json::to_value(cfg).map_err(|e| RouterPolicyError::InvalidConfig(e.to_string()))?;
    assert_no_raw_bot_secrets(&val)?;
    if cfg.max_fallback_hops == 0 || cfg.max_fallback_hops > MAX_ROUTER_FALLBACK_HOPS {
        return Err(RouterPolicyError::InvalidConfig(format!(
            "max_fallback_hops must be in 1..={MAX_ROUTER_FALLBACK_HOPS}"
        )));
    }
    if let Some(t) = cfg.default_timeout_secs {
        if !(1..=MAX_ROUTER_TIMEOUT_SECS).contains(&t) {
            return Err(RouterPolicyError::InvalidConfig(format!(
                "default_timeout_secs must be in 1..={MAX_ROUTER_TIMEOUT_SECS}"
            )));
        }
    }
    for route in &cfg.routes {
        let norm_provider = validate_router_provider_name(&route.provider)?;
        validate_router_model_name(&route.model)?;
        if let Some(ref env_name) = route.api_key_env {
            validate_env_var_name("api_key_env", env_name)?;
        }
        if let Some(ref base_url) = route.base_url {
            validate_provider_base_url(&norm_provider, base_url)?;
        }
        if matches!(norm_provider.as_str(), "llama-cpp" | "vllm") {
            if let Some(ref env_name) = route.api_key_env {
                let is_remote = route
                    .base_url
                    .as_deref()
                    .and_then(parse_http_url_host)
                    .is_some_and(|(_, h, _)| !is_exact_loopback_host(&h));
                if is_remote && !is_allowed_remote_env_var(&norm_provider, env_name) {
                    return Err(RouterPolicyError::InvalidConfig(format!(
                        "non-loopback {norm_provider} route cannot use env var '{env_name}'"
                    )));
                }
            }
        }
        if route.max_context_tokens == 0 {
            return Err(RouterPolicyError::InvalidConfig(format!(
                "max_context_tokens must be > 0 for {norm_provider}/{}",
                route.model
            )));
        }
        if route.cooldown_secs > MAX_ROUTER_COOLDOWN_SECS {
            return Err(RouterPolicyError::InvalidConfig(format!(
                "cooldown_secs must be <= {MAX_ROUTER_COOLDOWN_SECS} for {norm_provider}/{}",
                route.model
            )));
        }
        if let Some(ref acct) = route.orca_account {
            crate::agent_login::validate_orca_account_selector(acct)
                .map_err(|e| RouterPolicyError::InvalidConfig(e.to_string()))?;
        }
        if let Some(ref ma) = route.managed_account {
            let trimmed = ma.trim();
            if !trimmed.eq_ignore_ascii_case("system") {
                crate::agent_login::validate_managed_account_id(trimmed)
                    .map_err(|e| RouterPolicyError::InvalidConfig(e.to_string()))?;
            }
        }
        if let Some(ref ws) = route.coding_workspace {
            let trimmed = ws.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('-')
                || ws.chars().any(|c| c.is_ascii_control() || c == '\0')
            {
                return Err(RouterPolicyError::InvalidConfig(
                    "invalid coding_workspace on route".to_string(),
                ));
            }
        }
        if let Some(agent) = route.agent {
            if norm_provider != agent.provider_name() {
                return Err(RouterPolicyError::InvalidConfig(format!(
                    "route provider '{norm_provider}' does not match agent '{agent}'"
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_types::{CostTier, ProviderRouteEntry, RoutingStrategy};

    #[test]
    fn task_classifier_is_deterministic_and_honors_explicit_profiles() {
        assert_eq!(
            classify_prompt_task("Hi, what time is it?", None),
            TaskKind::Fast
        );
        assert_eq!(
            classify_prompt_task("Summarize the Q3 roadmap status and next steps for our team across three milestones while keeping bullets concise and actionable for stakeholders who only have two minutes to scan before the Monday meeting.", None),
            TaskKind::Balanced
        );
        assert_eq!(
            classify_prompt_task("Please fix this error:\n```rust\nfn main() {}\n```", None),
            TaskKind::Coding
        );
        assert_eq!(
            classify_prompt_task("cargo test failed: panicked at src/lib.rs:10", None),
            TaskKind::Coding
        );
        assert_eq!(
            classify_prompt_task("Refactor this rust fn and debug the compile issue", None),
            TaskKind::Coding
        );
        assert_eq!(
            classify_prompt_task(
                "Compare and contrast the architecture trade-offs step by step",
                None
            ),
            TaskKind::Reasoning
        );
        assert_eq!(
            classify_prompt_task(&"word ".repeat(300), None),
            TaskKind::Reasoning
        );
        // Explicit profiles override prompt signals
        assert_eq!(
            classify_prompt_task("```rust\nfn main() {}\n```", Some(RouterProfile::Fast)),
            TaskKind::Fast
        );
        assert_eq!(
            classify_prompt_task("hi", Some(RouterProfile::Coding)),
            TaskKind::Coding
        );
        assert_eq!(
            classify_prompt_task("hi", Some(RouterProfile::Reasoning)),
            TaskKind::Reasoning
        );
    }

    #[test]
    fn ssrf_host_pinning_accepts_official_and_blocks_bypasses() {
        assert!(validate_provider_base_url("anthropic", "https://api.anthropic.com").is_ok());
        assert!(validate_provider_base_url("openai", "https://api.openai.com/v1").is_ok());
        assert!(
            validate_provider_base_url("gemini", "https://generativelanguage.googleapis.com")
                .is_ok()
        );
        assert!(validate_provider_base_url("openrouter", "https://openrouter.ai/api/v1").is_ok());
        assert!(validate_provider_base_url("ollama", "http://127.0.0.1:11434").is_ok());
        assert!(validate_provider_base_url("ollama", "http://localhost:11434").is_ok());
        assert!(validate_provider_base_url("ollama", "https://[::1]:11434").is_ok());

        for (provider, bad_url) in [
            ("openai", "http://api.openai.com/v1"),
            ("openai", "https://api.openai.com:443/v1"),
            ("openai", "https://user:pass@api.openai.com/v1"),
            ("openai", "https://evil.example/v1"),
            ("openai", "https://169.254.169.254/latest/meta-data/"),
            ("anthropic", "https://api.anthropic.com.evil.com"),
            ("gemini", "https://127.0.0.1/v1beta"),
            ("openrouter", "https://openrouter.ai/api/../v1"),
            ("openrouter", "https://openrouter.ai/api/v1?x=1"),
            ("ollama", "http://169.254.169.254/latest/meta-data/"),
            ("ollama", "http://10.0.0.1:11434"),
            ("ollama", "http://0.0.0.0:11434"),
            ("ollama", "http://localhost.attacker.com:11434"),
            ("ollama", "http://127.0.0.1.nip.io:11434"),
            ("ollama", "http://user@127.0.0.1:11434"),
            ("ollama", "http://127.0.0.1:0"),
            ("claude-cli", "https://api.anthropic.com"),
            ("mock", "http://127.0.0.1:11434"),
        ] {
            assert!(
                validate_provider_base_url(provider, bad_url).is_err(),
                "expected SSRF reject for {provider} -> {bad_url}"
            );
        }
    }

    #[test]
    fn router_config_validation_blocks_raw_secrets_without_echo() {
        let raw_secret = "sk-ant-api03-SECRETVALUE1234567890";
        let cfg = RouterConfig {
            version: 1,
            strategy: RoutingStrategy::TaskAuto,
            default_profile: RouterProfile::Default,
            default_thinking: jeo_bot_types::ThinkingLevel::Auto,
            max_fallback_hops: 5,
            default_timeout_secs: None,
            routes: vec![ProviderRouteEntry {
                provider: "anthropic".into(),
                model: "claude-sonnet-4-20250514".into(),
                api_key_env: Some(raw_secret.into()),
                base_url: None,
                cost_tier: CostTier::Medium,
                max_context_tokens: 200_000,
                priority: 10,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            }],
            updated_at: String::new(),
        };
        let err = validate_router_config(&cfg).unwrap_err();
        assert!(!err.to_string().contains(raw_secret));

        let alpha_secret = "NotAnEnvVarSecret987654321";
        let mut cfg2 = cfg;
        cfg2.routes[0].api_key_env = Some(alpha_secret.into());
        let err2 = validate_router_config(&cfg2).unwrap_err();
        assert!(!err2.to_string().contains(alpha_secret));

        cfg2.routes[0].api_key_env = Some("ANTHROPIC_API_KEY".into());
        assert!(validate_router_config(&cfg2).is_ok());

        // Hop limit bounds
        cfg2.max_fallback_hops = 6;
        assert!(validate_router_config(&cfg2).is_err());

        // Timeout bounds
        cfg2.max_fallback_hops = 5;
        cfg2.default_timeout_secs = Some(120);
        assert!(validate_router_config(&cfg2).is_ok());
        cfg2.default_timeout_secs = Some(0);
        assert!(validate_router_config(&cfg2).is_err());
        cfg2.default_timeout_secs = Some(601);
        assert!(validate_router_config(&cfg2).is_err());
    }

    #[test]
    fn provider_and_model_validation_do_not_echo_rejected_values() {
        let secret = "sk-proj-SECRETVALUE123456";
        let prov_err = validate_router_provider_name(secret)
            .unwrap_err()
            .to_string()
            .to_ascii_lowercase();
        assert!(!prov_err.contains("sk-proj"), "{prov_err}");
        assert!(!prov_err.contains("secretvalue"), "{prov_err}");

        let model_err = validate_router_model_name("bad model with sk-proj-SECRETVALUE123456")
            .unwrap_err()
            .to_string()
            .to_ascii_lowercase();
        assert!(!model_err.contains("sk-proj"), "{model_err}");
        assert!(!model_err.contains("secretvalue"), "{model_err}");
    }

    #[test]
    fn provider_credential_validation_enforces_ssrf_ollama_and_no_secret_echo() {
        let valid_stored = ProviderCredentialEntry {
            provider: "openai".into(),
            auth_source: ApiAuthSource::StoredKey,
            api_key: Some("sk-proj-VALIDKEY123456".into()),
            api_key_env: None,
            base_url: Some("https://api.openai.com/v1".into()),
            default_model: "gpt-4.1".into(),
            enabled: true,
            updated_at: String::new(),
        };
        assert!(validate_provider_credential_entry(&valid_stored).is_ok());

        let mut bad_ssrf = valid_stored.clone();
        bad_ssrf.base_url = Some("https://evil.example/v1".into());
        assert!(validate_provider_credential_entry(&bad_ssrf).is_err());

        let mut bad_key = valid_stored.clone();
        bad_key.api_key = Some("sk-BADSECRETVALUE\nINJECT".into());
        let err = validate_provider_credential_entry(&bad_key)
            .unwrap_err()
            .to_string();
        assert!(!err.contains("BADSECRETVALUE"));
        assert!(!err.contains("INJECT"));

        let mut bad_cli_prov = valid_stored.clone();
        bad_cli_prov.provider = "claude-cli".into();
        assert!(validate_provider_credential_entry(&bad_cli_prov).is_err());

        let valid_env = ProviderCredentialEntry {
            provider: "anthropic".into(),
            auth_source: ApiAuthSource::EnvVar,
            api_key: None,
            api_key_env: Some("MY_ANTHROPIC_KEY".into()),
            base_url: None,
            default_model: "claude-sonnet-4-6".into(),
            enabled: true,
            updated_at: String::new(),
        };
        assert!(validate_provider_credential_entry(&valid_env).is_ok());

        let mut env_with_key = valid_env.clone();
        env_with_key.api_key = Some("sk-should-reject".into());
        assert!(validate_provider_credential_entry(&env_with_key).is_err());

        let valid_ollama = ProviderCredentialEntry {
            provider: "ollama".into(),
            auth_source: ApiAuthSource::Local,
            api_key: None,
            api_key_env: None,
            base_url: Some("http://127.0.0.1:11434".into()),
            default_model: "llama3.2".into(),
            enabled: true,
            updated_at: String::new(),
        };
        assert!(validate_provider_credential_entry(&valid_ollama).is_ok());

        let mut bad_ollama_key = valid_ollama.clone();
        bad_ollama_key.api_key = Some("sk-no-ollama-key".into());
        assert!(validate_provider_credential_entry(&bad_ollama_key).is_err());

        let mut bad_ollama_url = valid_ollama;
        bad_ollama_url.base_url = Some("http://169.254.169.254:11434".into());
        assert!(validate_provider_credential_entry(&bad_ollama_url).is_err());

        // M2: reject raw secret pasted into default_model, base_url, or api_key_env without echoing it.
        let pasted_secret = "sk-proj-MODELFIELDSECRET1234567890";
        let mut bad_model = valid_stored.clone();
        bad_model.default_model = pasted_secret.into();
        let err_m = validate_provider_credential_entry(&bad_model)
            .unwrap_err()
            .to_string();
        assert!(!err_m.contains(pasted_secret), "{err_m}");
        assert!(!err_m.contains("MODELFIELDSECRET"), "{err_m}");

        let err_direct_model = validate_router_model_name(pasted_secret)
            .unwrap_err()
            .to_string();
        assert!(
            !err_direct_model.contains("MODELFIELDSECRET"),
            "{err_direct_model}"
        );

        let mut bad_env = valid_env;
        bad_env.api_key_env = Some(pasted_secret.into());
        let err_e = validate_provider_credential_entry(&bad_env)
            .unwrap_err()
            .to_string();
        assert!(!err_e.contains("MODELFIELDSECRET"), "{err_e}");

        let mut bad_url = valid_stored;
        bad_url.base_url = Some(format!("https://api.openai.com/v1/{pasted_secret}"));
        let err_u = validate_provider_credential_entry(&bad_url)
            .unwrap_err()
            .to_string();
        assert!(!err_u.contains("MODELFIELDSECRET"), "{err_u}");

        // Valid custom model IDs remain accepted.
        assert!(validate_router_model_name("my/custom-model:1").is_ok());
        assert!(validate_router_model_name("gpt-4.1").is_ok());
    }

    #[test]
    fn llama_cpp_and_vllm_aliases_ssrf_and_auth_sources() {
        for alias in [
            "llama-cpp",
            "llamacpp",
            "llama.cpp",
            "llama_cpp",
            "llama-server",
        ] {
            assert_eq!(validate_router_provider_name(alias).unwrap(), "llama-cpp");
            assert_eq!(
                validate_api_vault_provider_name(alias).unwrap(),
                "llama-cpp"
            );
        }
        for alias in ["vllm", "vllm-server", "vllm_server"] {
            assert_eq!(validate_router_provider_name(alias).unwrap(), "vllm");
            assert_eq!(validate_api_vault_provider_name(alias).unwrap(), "vllm");
        }
        assert_eq!(
            default_api_key_env_for_provider("llama-cpp"),
            Some("LLAMA_CPP_API_KEY")
        );
        assert_eq!(
            default_api_key_env_for_provider("vllm"),
            Some("VLLM_API_KEY")
        );

        for provider in ["llama-cpp", "vllm"] {
            assert!(validate_provider_base_url(provider, "http://127.0.0.1:8080/v1").is_ok());
            assert!(validate_provider_base_url(provider, "http://localhost:8000/v1").is_ok());
            assert!(validate_provider_base_url(provider, "https://[::1]:8000/v1").is_ok());
            assert!(validate_provider_base_url(provider, "https://llm.example.com/v1").is_ok());
            assert!(
                validate_provider_base_url(provider, "https://vllm-prod.my-org.io:8443/v1").is_ok()
            );

            for bad_url in [
                "http://169.254.169.254:8000/v1",
                "http://10.0.0.1:8000/v1",
                "http://remote.example/v1",
                "https://169.254.169.254/v1",
                "https://10.0.0.1/v1",
                "https://127.0.0.1.nip.io/v1",
                "https://metadata.google.internal/v1",
                "https://box.local/v1",
                "https://localhost.attacker.com/v1",
                "https://my.xip.io/v1",
                "https://my.sslip.io/v1",
                "https://app.localtest.me/v1",
                "http://0.0.0.0:8080/v1",
                "http://127.0.0.1:0/v1",
                "https://user:pass@llm.example.com/v1",
                "https://llm.example.com/v1?x=1",
                "https://llm.example.com/v1/../models",
                "https://singlelabel/v1",
                "https://169.254.43518/v1",
                "https://0xa9.0xfe.0xa9.0xfe/v1",
                "https://127.1/v1",
                "https://10.1/v1",
                "https://0177.0.0.1/v1",
            ] {
                assert!(
                    validate_provider_base_url(provider, bad_url).is_err(),
                    "expected SSRF reject for {provider} -> {bad_url}"
                );
            }
            assert!(is_public_ip_addr("93.184.216.34".parse().unwrap()));
            assert!(!is_public_ip_addr("127.0.0.1".parse().unwrap()));
            assert!(!is_public_ip_addr("169.254.169.254".parse().unwrap()));
            assert!(!is_public_ip_addr("10.0.0.1".parse().unwrap()));
            assert!(!is_public_ip_addr("172.16.0.1".parse().unwrap()));
            assert!(!is_public_ip_addr("192.168.1.1".parse().unwrap()));
            assert!(!is_public_ip_addr("100.64.0.1".parse().unwrap()));
            assert!(!is_public_ip_addr("::ffff:127.0.0.1".parse().unwrap()));
            assert!(!is_public_ip_addr("64:ff9b::a9fe:a9fe".parse().unwrap()));
            assert!(!is_public_ip_addr("2002:a9fe:a9fe::1".parse().unwrap()));
            assert!(!is_public_ip_addr("fc00::1".parse().unwrap()));
            assert!(!is_public_ip_addr("fe80::1".parse().unwrap()));
            assert!(is_public_ip_addr(
                "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()
            ));

            let local_ok = ProviderCredentialEntry {
                provider: provider.into(),
                auth_source: ApiAuthSource::Local,
                api_key: None,
                api_key_env: None,
                base_url: Some("http://127.0.0.1:8000/v1".into()),
                default_model: "default".into(),
                enabled: true,
                updated_at: String::new(),
            };
            assert!(validate_provider_credential_entry(&local_ok).is_ok());

            let mut local_with_key = local_ok.clone();
            local_with_key.api_key = Some("sk-not-allowed-for-local".into());
            assert!(validate_provider_credential_entry(&local_with_key).is_err());

            let stored_ok = ProviderCredentialEntry {
                auth_source: ApiAuthSource::StoredKey,
                api_key: Some("sk-local-server-token-123".into()),
                ..local_ok.clone()
            };
            assert!(validate_provider_credential_entry(&stored_ok).is_ok());

            let env_ok = ProviderCredentialEntry {
                auth_source: ApiAuthSource::EnvVar,
                api_key: None,
                api_key_env: Some("VLLM_API_KEY".into()),
                ..local_ok.clone()
            };
            assert!(validate_provider_credential_entry(&env_ok).is_ok());

            let mut env_with_key = env_ok;
            env_with_key.api_key = Some("sk-forbidden".into());
            assert!(validate_provider_credential_entry(&env_with_key).is_err());
        }
    }
}
