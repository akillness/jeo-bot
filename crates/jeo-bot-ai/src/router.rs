//! Smart router provider & auto-fallback engine with circuit breaker,
//! deterministic zero-LLM task classification, deadline budgeting,
//! SSRF host pinning, and metadata-only audit persistence.

use crate::{
    chat_provider_allowed, emit_progress, ensure_chat_provider_allowed, is_cli_auth_error_raw,
    is_context_overflow_raw, is_retryable_cli_error_raw, probe_claude_cli_with_bin, scrub_key,
    AgentBinaryOverrides, AgentLoginManager, AiError, AiRouter, ChatRequest, ChatResponse,
    ProviderKind, DEFAULT_CLAUDE_BIN, MAX_CLI_TIMEOUT_SECS,
};
use chrono::{DateTime, Utc};
use jeo_bot_jev::{cap_thinking_level, jev_route_model, JevRouter};
use jeo_bot_policy::{
    clamp_fallback_hops, classify_prompt_task, default_api_key_env_for_provider,
    is_allowed_remote_env_var, is_exact_loopback_host, is_public_ip_addr, parse_http_url_host,
    redact_secrets, validate_managed_profile_dir_containment, validate_provider_base_url,
    validate_router_config, validate_router_provider_name,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    http_call, ApiAuthSource, CliAgentKind, CostTier, ManagedAccountsFile, ProviderRouteEntry,
    RouteCandidateInfo, RouteDecision, RouterAttemptRecord, RouterConfig, RouterExecutionTrace,
    RouterHealthRow, RouterProfile, RoutingStrategy, TaskKind, TaskProgressSignal, ThinkingLevel,
    DEFAULT_CHOICE_PRIORITY,
};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_OLLAMA_HOST: &str = "http://127.0.0.1:11434";
pub const DEFAULT_LLAMA_CPP_BASE_URL: &str = "http://127.0.0.1:8080/v1";
pub const DEFAULT_VLLM_BASE_URL: &str = "http://127.0.0.1:8000/v1";
pub const DEFAULT_OLLAMA_PROBE_TIMEOUT_MS: u64 = 500;
pub const DEFAULT_LOCAL_PROBE_TIMEOUT_MS: u64 = 500;
pub const DEFAULT_ROUTER_TIMEOUT_SECS: u64 = 120;
const MAX_PROBED_MODELS: usize = 64;

pub fn resolve_auto_thinking(profile: RouterProfile, task_kind: TaskKind) -> ThinkingLevel {
    if profile == RouterProfile::Cheap {
        return ThinkingLevel::Low;
    }
    match task_kind {
        TaskKind::Fast => ThinkingLevel::Low,
        TaskKind::Balanced => ThinkingLevel::Medium,
        TaskKind::Coding | TaskKind::Reasoning => ThinkingLevel::High,
    }
}

pub fn resolve_router_timeout_secs(
    cfg_timeout: Option<u64>,
    env_val: Option<&str>,
    req_timeout: Option<u64>,
) -> u64 {
    let raw = req_timeout
        .filter(|&v| v > 0)
        .or_else(|| {
            env_val
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&v| v > 0)
        })
        .or_else(|| cfg_timeout.filter(|&v| v > 0))
        .unwrap_or(DEFAULT_ROUTER_TIMEOUT_SECS);
    raw.clamp(1, MAX_CLI_TIMEOUT_SECS)
}

pub fn normalize_ollama_host(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    }
}

pub(crate) fn default_ollama_base_url_from_env(env_host: Option<&str>) -> Option<String> {
    let normalized = normalize_ollama_host(env_host?);
    if normalized.is_empty() {
        return None;
    }
    if validate_provider_base_url("ollama", &normalized).is_ok() {
        Some(normalized)
    } else {
        None
    }
}

pub fn normalize_openai_compat_base_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let Some((scheme, rest)) = with_scheme.split_once("://") else {
        return with_scheme;
    };
    if rest.contains('?') || rest.contains('#') {
        return with_scheme;
    }
    let clean_rest = rest.trim_end_matches('/');
    if clean_rest.is_empty() {
        return with_scheme;
    }
    if clean_rest.contains('/') {
        format!("{scheme}://{clean_rest}")
    } else {
        format!("{scheme}://{clean_rest}/v1")
    }
}

pub(crate) fn default_openai_compat_base_url_from_env(
    provider: &str,
    env_url: Option<&str>,
) -> Option<String> {
    let normalized = normalize_openai_compat_base_url(env_url?);
    if normalized.is_empty() {
        return None;
    }
    if validate_provider_base_url(provider, &normalized).is_ok() {
        Some(normalized)
    } else {
        None
    }
}

fn compute_hop_budget(remaining: Duration, remaining_hops: usize) -> Duration {
    if remaining_hops <= 1 {
        return remaining;
    }
    (remaining / 2)
        .max(Duration::from_millis(250))
        .min(remaining)
}

pub fn default_route_for_provider(provider: &str) -> Option<ProviderRouteEntry> {
    let norm = validate_router_provider_name(provider).ok()?;
    let entry = match norm.as_str() {
        "agy-cli" => ProviderRouteEntry {
            provider: "agy-cli".to_string(),
            model: "gemini-4-neon-high".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 1_000_000,
            priority: 8,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
                RouterProfile::Fast,
            ],
            agent: Some(CliAgentKind::Agy),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "claude-cli" => ProviderRouteEntry {
            provider: "claude-cli".to_string(),
            model: "sonnet".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 200_000,
            priority: 10,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
            ],
            agent: Some(CliAgentKind::Claude),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "codex-cli" => ProviderRouteEntry {
            provider: "codex-cli".to_string(),
            model: "gpt-5.3-codex".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 200_000,
            priority: 12,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
            ],
            agent: Some(CliAgentKind::Codex),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "jeo-cli" => ProviderRouteEntry {
            provider: "jeo-cli".to_string(),
            model: "antigravity/gemini-helium-tiered-xhigh".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 200_000,
            priority: 14,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
            ],
            agent: Some(CliAgentKind::Jeo),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "gemini-cli" => ProviderRouteEntry {
            provider: "gemini-cli".to_string(),
            model: "gemini-2.5-pro".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 1_000_000,
            priority: 16,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
            ],
            agent: Some(CliAgentKind::Gemini),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "opencode-cli" => ProviderRouteEntry {
            provider: "opencode-cli".to_string(),
            model: "default".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 200_000,
            priority: 17,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![RouterProfile::Default, RouterProfile::Coding],
            agent: Some(CliAgentKind::OpenCode),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "pi-cli" => ProviderRouteEntry {
            provider: "pi-cli".to_string(),
            model: "default".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 128_000,
            priority: 18,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![RouterProfile::Default, RouterProfile::Coding],
            agent: Some(CliAgentKind::Pi),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "kimi-cli" => ProviderRouteEntry {
            provider: "kimi-cli".to_string(),
            model: "kimi-k2".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 128_000,
            priority: 19,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![RouterProfile::Default, RouterProfile::Coding],
            agent: Some(CliAgentKind::Kimi),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "anthropic" => ProviderRouteEntry {
            provider: "anthropic".to_string(),
            model: "claude-sonnet-4-6".to_string(),
            api_key_env: Some("ANTHROPIC_API_KEY".to_string()),
            base_url: None,
            cost_tier: CostTier::High,
            max_context_tokens: 200_000,
            priority: 20,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "openai" => ProviderRouteEntry {
            provider: "openai".to_string(),
            model: "gpt-4o-mini".to_string(),
            api_key_env: Some("OPENAI_API_KEY".to_string()),
            base_url: None,
            cost_tier: CostTier::Low,
            max_context_tokens: 128_000,
            priority: 30,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Fast,
                RouterProfile::Cheap,
                RouterProfile::Coding,
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "gemini" => ProviderRouteEntry {
            provider: "gemini".to_string(),
            model: "gemini-2.5-flash".to_string(),
            api_key_env: Some("GEMINI_API_KEY".to_string()),
            base_url: None,
            cost_tier: CostTier::Low,
            max_context_tokens: 1_000_000,
            priority: 40,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Fast,
                RouterProfile::Cheap,
                RouterProfile::Reasoning,
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "openrouter" => ProviderRouteEntry {
            provider: "openrouter".to_string(),
            model: "anthropic/claude-3.5-sonnet".to_string(),
            api_key_env: Some("OPENROUTER_API_KEY".to_string()),
            base_url: None,
            cost_tier: CostTier::Medium,
            max_context_tokens: 200_000,
            priority: 50,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "ollama" => ProviderRouteEntry {
            provider: "ollama".to_string(),
            model: "llama3.2".to_string(),
            api_key_env: None,
            base_url: default_ollama_base_url_from_env(
                std::env::var("OLLAMA_HOST").ok().as_deref(),
            ),
            cost_tier: CostTier::Free,
            max_context_tokens: 32_768,
            priority: 60,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Fast,
                RouterProfile::Cheap,
                RouterProfile::Local,
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "llama-cpp" => ProviderRouteEntry {
            provider: "llama-cpp".to_string(),
            model: "local-model".to_string(),
            api_key_env: None,
            base_url: default_openai_compat_base_url_from_env(
                "llama-cpp",
                std::env::var("LLAMA_CPP_BASE_URL").ok().as_deref(),
            ),
            cost_tier: CostTier::Free,
            max_context_tokens: 32_768,
            priority: 62,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Fast,
                RouterProfile::Cheap,
                RouterProfile::Local,
                RouterProfile::Coding,
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "vllm" => ProviderRouteEntry {
            provider: "vllm".to_string(),
            model: "default".to_string(),
            api_key_env: None,
            base_url: default_openai_compat_base_url_from_env(
                "vllm",
                std::env::var("VLLM_BASE_URL").ok().as_deref(),
            ),
            cost_tier: CostTier::Free,
            max_context_tokens: 65_536,
            priority: 64,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Fast,
                RouterProfile::Cheap,
                RouterProfile::Local,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "mock" => ProviderRouteEntry {
            provider: "mock".to_string(),
            model: "mock-offline-v1".to_string(),
            api_key_env: None,
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 128_000,
            priority: 100,
            enabled: true,
            cooldown_secs: 60,
            profiles: RouterProfile::ALL.to_vec(),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        _ => return None,
    };
    Some(entry)
}

pub fn probe_ollama_reachable(base_url: &str, timeout_ms: u64) -> bool {
    probe_ollama_models(base_url, timeout_ms).0
}

fn push_valid_model_id(
    out: &mut Vec<String>,
    seen: &mut std::collections::BTreeSet<String>,
    id: &str,
) {
    if out.len() >= MAX_PROBED_MODELS {
        return;
    }
    let trimmed = id.trim();
    if !trimmed.is_empty()
        && jeo_bot_policy::validate_router_model_name(trimmed).is_ok()
        && seen.insert(trimmed.to_string())
    {
        out.push(trimmed.to_string());
    }
}

pub fn probe_ollama_models(base_url: &str, timeout_ms: u64) -> (bool, Vec<String>) {
    let normalized = normalize_ollama_host(base_url);
    if validate_provider_base_url("ollama", &normalized).is_err() {
        return (false, Vec::new());
    }
    let allow_loopback =
        parse_http_url_host(&normalized).is_some_and(|(_, h, _)| is_exact_loopback_host(&h));
    let agent = build_ssrf_safe_agent(Duration::from_millis(timeout_ms.max(50)), allow_loopback);
    let trimmed = normalized.trim_end_matches('/');
    let root = trimmed
        .strip_suffix("/v1")
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    let url = format!("{root}/api/tags");
    let Ok(resp) = http_call(|| agent.get(&url).call()) else {
        return (false, Vec::new());
    };
    let status = resp.status();
    if status >= 500 {
        return (false, Vec::new());
    }
    let mut models = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if (200..300).contains(&status) {
        if let Ok(parsed) = resp.into_json::<serde_json::Value>() {
            if let Some(arr) = parsed["models"].as_array() {
                for item in arr {
                    if let Some(name) = item["name"].as_str() {
                        push_valid_model_id(&mut models, &mut seen, name);
                    }
                }
            }
        }
    }
    (true, models)
}

pub(crate) fn build_ssrf_safe_agent(timeout: Duration, allow_loopback: bool) -> ureq::Agent {
    let builder = ureq::AgentBuilder::new().timeout(timeout).redirects(0);
    if allow_loopback {
        return builder.build();
    }
    builder
        .resolver(|addr: &str| {
            use std::net::ToSocketAddrs;
            let addrs: Vec<std::net::SocketAddr> = addr.to_socket_addrs()?.collect();
            if addrs.is_empty() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "host resolved to no addresses",
                ));
            }
            if addrs.iter().any(|sa| !is_public_ip_addr(sa.ip())) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "resolved IP rejected by SSRF policy",
                ));
            }
            Ok(addrs)
        })
        .build()
}

pub fn probe_openai_compat_models(
    provider: &str,
    base_url: &str,
    api_key: Option<&str>,
    timeout_ms: u64,
) -> (bool, Vec<String>) {
    let asked = ask_openai_compat_models(provider, base_url, api_key, timeout_ms);
    (asked.is_ok(), asked.unwrap_or_default())
}

/// The models of a server on this computer. An error has its HTTP status, if it answered at all.
pub fn ask_openai_compat_models(
    provider: &str,
    base_url: &str,
    api_key: Option<&str>,
    timeout_ms: u64,
) -> Result<Vec<String>, Option<u16>> {
    let normalized = normalize_openai_compat_base_url(base_url);
    if normalized.is_empty() || validate_provider_base_url(provider, &normalized).is_err() {
        return Err(None);
    }
    let trimmed = normalized.trim_end_matches('/');
    let url = if let Some(prefix) = trimmed.strip_suffix("/chat/completions") {
        format!("{prefix}/models")
    } else if trimmed.ends_with("/models") {
        trimmed.to_string()
    } else if trimmed.ends_with("/v1") || trimmed.ends_with("/api/v1") {
        format!("{trimmed}/models")
    } else {
        format!("{trimmed}/v1/models")
    };
    let allow_loopback =
        parse_http_url_host(&normalized).is_some_and(|(_, h, _)| is_exact_loopback_host(&h));
    let agent = build_ssrf_safe_agent(Duration::from_millis(timeout_ms.max(50)), allow_loopback);
    let mut req = agent.get(&url);
    if let Some(k) = api_key.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("authorization", &format!("Bearer {k}"));
    }
    let resp = match http_call(|| req.call()) {
        Ok(resp) => resp,
        Err(ureq::Error::Status(code, _)) => return Err(Some(code)),
        Err(_) => return Err(None),
    };
    let status = Some(resp.status());
    if !(200..300).contains(&resp.status()) {
        return Err(status);
    }
    let Ok(parsed) = resp.into_json::<serde_json::Value>() else {
        return Err(status);
    };
    let Some(arr) = parsed.get("data").and_then(|v| v.as_array()) else {
        return Err(status);
    };
    let mut models = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for item in arr {
        if let Some(id) = item["id"].as_str() {
            push_valid_model_id(&mut models, &mut seen, id);
        }
    }
    Ok(models)
}

pub(crate) fn cloud_probe_models_url(provider: &str, base_url: &str) -> Result<String, String> {
    let clean_base = base_url.trim().trim_end_matches('/');
    match provider {
        "openai" | "openrouter" => Ok(
            if clean_base.ends_with("/v1") || clean_base.ends_with("/api/v1") {
                format!("{clean_base}/models")
            } else {
                format!("{clean_base}/v1/models")
            },
        ),
        "anthropic" => Ok(if clean_base.ends_with("/v1") {
            format!("{clean_base}/models")
        } else {
            format!("{clean_base}/v1/models")
        }),
        "gemini" => Ok(if clean_base.ends_with("/v1beta") {
            format!("{clean_base}/models?pageSize=50")
        } else {
            format!("{clean_base}/v1beta/models?pageSize=50")
        }),
        _ => Err(format!(
            "unsupported cloud provider '{provider}' for live model probe"
        )),
    }
}

pub fn probe_cloud_provider_models(
    provider: &str,
    base_url: &str,
    api_key: &str,
    timeout_ms: u64,
) -> Result<Vec<String>, String> {
    let clean_base = base_url.trim().trim_end_matches('/');
    validate_provider_base_url(provider, clean_base).map_err(|e| e.to_string())?;
    let clean_key = api_key.trim();
    if clean_key.is_empty() {
        return Err(format!("missing API key for provider '{provider}'"));
    }
    let allow_loopback =
        parse_http_url_host(clean_base).is_some_and(|(_, h, _)| is_exact_loopback_host(&h));
    let agent = build_ssrf_safe_agent(Duration::from_millis(timeout_ms.max(100)), allow_loopback);
    let url = cloud_probe_models_url(provider, clean_base)?;
    let request = match provider {
        "openai" | "openrouter" => agent
            .get(&url)
            .set("authorization", &format!("Bearer {clean_key}")),
        "anthropic" => agent
            .get(&url)
            .set("x-api-key", clean_key)
            .set("anthropic-version", "2023-06-01"),
        "gemini" => agent.get(&url).set("x-goog-api-key", clean_key),
        _ => {
            return Err(format!(
                "unsupported cloud provider '{provider}' for live model probe"
            ));
        }
    };
    let resp = http_call(|| request.call()).map_err(|e| {
        let safe = match e {
            ureq::Error::Status(code, _resp) => format!("HTTP {code} from provider '{provider}'"),
            ureq::Error::Transport(tr) => {
                redact_secrets(&scrub_key(&tr.to_string(), clean_key)).text
            }
        };
        safe
    })?;
    let parsed: serde_json::Value = resp
        .into_json()
        .map_err(|e| redact_secrets(&scrub_key(&e.to_string(), clean_key)).text)?;
    let mut models = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if provider == "gemini" {
        if let Some(arr) = parsed["models"].as_array() {
            for item in arr {
                if let Some(name) = item["name"].as_str() {
                    let bare = name.strip_prefix("models/").unwrap_or(name);
                    push_valid_model_id(&mut models, &mut seen, bare);
                }
            }
        }
    } else if let Some(arr) = parsed["data"].as_array() {
        for item in arr {
            if let Some(id) = item["id"].as_str() {
                push_valid_model_id(&mut models, &mut seen, id);
            }
        }
    }
    Ok(models)
}

#[derive(Clone)]
pub struct SmartRouterProvider {
    home: BotHome,
    claude_bin: String,
    agent_bins: AgentBinaryOverrides,
    jev_router: Option<Arc<JevRouter>>,
    jev_thinking_cap: Option<ThinkingLevel>,
    last_jev_route_advice: Arc<std::sync::Mutex<Option<jeo_bot_jev::JevRouteModelAdvice>>>,
    #[cfg(any(test, feature = "test-loopback"))]
    test_loopback: bool,
    #[cfg(any(test, feature = "test-loopback"))]
    test_env: Option<BTreeMap<String, String>>,
    #[cfg(any(test, feature = "test-loopback"))]
    test_claude_logged_in: Option<bool>,
    #[cfg(any(test, feature = "test-loopback"))]
    test_ollama_reachable: Option<bool>,
    #[cfg(any(test, feature = "test-loopback"))]
    test_agent_logins: Option<BTreeMap<CliAgentKind, bool>>,
}

impl std::fmt::Debug for SmartRouterProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmartRouterProvider")
            .field("home", &self.home)
            .field("claude_bin", &self.claude_bin)
            .field("has_jev_router", &self.jev_router.is_some())
            .field("jev_thinking_cap", &self.jev_thinking_cap)
            .finish()
    }
}

impl SmartRouterProvider {
    pub fn new(home: BotHome) -> Self {
        Self {
            home,
            claude_bin: DEFAULT_CLAUDE_BIN.to_string(),
            agent_bins: AgentBinaryOverrides::default(),
            jev_router: None,
            jev_thinking_cap: None,
            last_jev_route_advice: Arc::new(std::sync::Mutex::new(None)),
            #[cfg(any(test, feature = "test-loopback"))]
            test_loopback: false,
            #[cfg(any(test, feature = "test-loopback"))]
            test_env: None,
            #[cfg(any(test, feature = "test-loopback"))]
            test_claude_logged_in: None,
            #[cfg(any(test, feature = "test-loopback"))]
            test_ollama_reachable: None,
            #[cfg(any(test, feature = "test-loopback"))]
            test_agent_logins: None,
        }
    }

    pub fn with_agent_bins(mut self, bins: AgentBinaryOverrides) -> Self {
        if let Some(cb) = bins.bins.get(&CliAgentKind::Claude) {
            self.claude_bin = cb.clone();
        }
        self.agent_bins = bins;
        self
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn with_test_agent_logins(mut self, logins: BTreeMap<CliAgentKind, bool>) -> Self {
        self.test_agent_logins = Some(logins);
        self
    }

    pub fn take_last_jev_route_advice(&self) -> Option<jeo_bot_jev::JevRouteModelAdvice> {
        self.last_jev_route_advice
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    pub fn with_jev_router(mut self, router: Arc<JevRouter>) -> Self {
        self.jev_router = Some(router);
        self
    }

    pub fn with_thinking_cap(mut self, cap: ThinkingLevel) -> Self {
        self.jev_thinking_cap = Some(cap);
        self
    }

    pub fn with_claude_bin(mut self, bin: impl Into<String>) -> Self {
        let b = bin.into();
        self.agent_bins = self
            .agent_bins
            .clone()
            .with_bin(CliAgentKind::Claude, b.clone());
        self.claude_bin = b;
        self
    }

    fn effective_claude_bin(&self) -> String {
        crate::cli_agents::resolve_cli_agent_binary(
            CliAgentKind::Claude,
            (self.claude_bin != DEFAULT_CLAUDE_BIN).then_some(self.claude_bin.as_str()),
        )
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn with_test_loopback(mut self, enabled: bool) -> Self {
        self.test_loopback = enabled;
        self
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn with_test_env(mut self, env: BTreeMap<String, String>) -> Self {
        self.test_env = Some(env);
        self
    }

    #[cfg(any(test, feature = "test-loopback"))]
    pub fn with_test_probes(
        mut self,
        claude_logged_in: Option<bool>,
        ollama_reachable: Option<bool>,
    ) -> Self {
        self.test_claude_logged_in = claude_logged_in;
        self.test_ollama_reachable = ollama_reachable;
        self
    }

    fn read_env(&self, key: &str) -> Option<String> {
        #[cfg(any(test, feature = "test-loopback"))]
        if let Some(ref map) = self.test_env {
            return map
                .get(key)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
        }
        std::env::var(key)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    fn verify_url(&self, provider: &str, url: &str) -> Result<(), AiError> {
        #[cfg(any(test, feature = "test-loopback"))]
        if self.test_loopback {
            if validate_provider_base_url(provider, url).is_ok() {
                return Ok(());
            }
            if let Some((scheme, host, has_query)) = parse_http_url_host(url) {
                if !has_query && scheme == "http" && is_exact_loopback_host(&host) {
                    return Ok(());
                }
            }
            return Err(AiError::Router(format!(
                "test loopback rejected URL for provider '{provider}'"
            )));
        }
        validate_provider_base_url(provider, url).map_err(|e| AiError::Router(e.to_string()))
    }

    fn validate_config_for_runtime(&self, cfg: &RouterConfig) -> Result<(), AiError> {
        #[cfg(any(test, feature = "test-loopback"))]
        if self.test_loopback {
            for route in &cfg.routes {
                if let Some(ref base_url) = route.base_url {
                    self.verify_url(&route.provider, base_url)?;
                }
            }
            return Ok(());
        }
        validate_router_config(cfg).map_err(|e| AiError::Router(e.to_string()))
    }

    pub fn load_config_or_err(&self) -> Result<RouterConfig, AiError> {
        let cfg = self
            .home
            .load_router_config()
            .map_err(|e| AiError::Router(e.to_string()))?
            .ok_or_else(|| {
                AiError::Router(
                    "router.json is not configured; run `jbs setup` or `jbs router init`"
                        .to_string(),
                )
            })?;
        self.validate_config_for_runtime(&cfg)?;
        Ok(cfg)
    }

    pub fn resolve_profile_dir_for_route(
        &self,
        kind: CliAgentKind,
        route_account: Option<&str>,
        base_profile_dir: Option<&Path>,
        accounts: &ManagedAccountsFile,
    ) -> Result<Option<PathBuf>, AiError> {
        let accounts_root = self.home.accounts_dir();
        if let Some(dir) = base_profile_dir {
            let canon = validate_managed_profile_dir_containment(&accounts_root, dir)
                .map_err(|e| AiError::Router(e.to_string()))?;
            return Ok(Some(canon));
        }
        if let Some(sel) = route_account.map(str::trim).filter(|s| !s.is_empty()) {
            if sel.eq_ignore_ascii_case("system") {
                return Ok(None);
            }
            let target_id = accounts
                .accounts
                .iter()
                .find(|a| a.agent == kind && (a.id == sel || a.label.eq_ignore_ascii_case(sel)))
                .map(|entry| entry.id.as_str())
                .unwrap_or(sel);
            let prof = self
                .home
                .account_profile_dir(kind, target_id)
                .map_err(|e| AiError::Router(e.to_string()))?;
            let canon = validate_managed_profile_dir_containment(&accounts_root, &prof)
                .map_err(|e| AiError::Router(e.to_string()))?;
            return Ok(Some(canon));
        }
        if let Some(entry) = accounts
            .accounts
            .iter()
            .find(|a| a.agent == kind && a.active)
        {
            let prof = self
                .home
                .account_profile_dir(kind, &entry.id)
                .map_err(|e| AiError::Router(e.to_string()))?;
            let canon = validate_managed_profile_dir_containment(&accounts_root, &prof)
                .map_err(|e| AiError::Router(e.to_string()))?;
            return Ok(Some(canon));
        }
        Ok(None)
    }

    pub fn is_route_available(
        &self,
        route: &ProviderRouteEntry,
        claude_cache: &mut Option<bool>,
        ollama_cache: &mut BTreeMap<String, bool>,
        probe_ollama: bool,
        claude_config_dir: Option<&str>,
    ) -> (bool, String) {
        let accounts = match self.home.load_accounts_file() {
            Ok(a) => a,
            Err(e) => return (false, format!("corrupt accounts.json: {e}")),
        };
        self.is_route_available_with_profile(
            route,
            claude_cache,
            ollama_cache,
            probe_ollama,
            claude_config_dir,
            None,
            &accounts,
        )
    }

    pub fn resolve_route_api_key(
        &self,
        provider: &str,
        route_api_key_env: Option<&str>,
    ) -> Result<Option<(String, String)>, AiError> {
        self.resolve_route_api_key_for_url(provider, route_api_key_env, None)
    }

    pub fn resolve_route_api_key_for_url(
        &self,
        provider: &str,
        route_api_key_env: Option<&str>,
        target_base_url: Option<&str>,
    ) -> Result<Option<(String, String)>, AiError> {
        let is_local_compat = matches!(provider, "llama-cpp" | "vllm");
        let eff_base = if is_local_compat {
            Some(self.resolve_route_base_url(provider, target_base_url)?)
        } else {
            None
        };
        let is_remote_compat = eff_base
            .as_deref()
            .and_then(parse_http_url_host)
            .is_some_and(|(_, h, _)| !is_exact_loopback_host(&h));

        // 1. Explicit route.api_key_env env var (if set & non-empty)
        if let Some(env_name) = route_api_key_env.map(str::trim).filter(|s| !s.is_empty()) {
            if is_remote_compat && !is_allowed_remote_env_var(provider, env_name) {
                return Err(AiError::Router(format!(
                    "non-loopback {provider} route cannot use env var '{env_name}'"
                )));
            }
            if let Some(val) = self.read_env(env_name) {
                return Ok(Some((val, format!("api key env {env_name} set"))));
            }
        }
        // 2. Secure local ~/.jeo-bot/credentials.json stored key (or entry api_key_env)
        let file = self.home.load_provider_credentials().map_err(|e| {
            AiError::Router(format!(
                "failed to load credentials.json: {}",
                redact_secrets(&e.to_string()).text
            ))
        })?;
        if let Some(entry) = file.providers.get(provider).filter(|e| e.enabled) {
            if entry.auth_source == ApiAuthSource::Local {
                return Ok(None);
            }
            if let Some(k) = entry
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let origin_ok = !is_local_compat
                    || eff_base.as_deref().is_none_or(|b| {
                        jeo_bot_policy::base_url_origin_key(
                            jeo_bot_types::api_provider_default_base_url(provider),
                            Some(b),
                        ) == jeo_bot_policy::base_url_origin_key(
                            jeo_bot_types::api_provider_default_base_url(provider),
                            entry.base_url.as_deref(),
                        )
                    });
                if origin_ok {
                    return Ok(Some((
                        k.to_string(),
                        "stored key in credentials.json".to_string(),
                    )));
                }
            }
            if let Some(env_name) = entry
                .api_key_env
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if is_remote_compat && !is_allowed_remote_env_var(provider, env_name) {
                    return Err(AiError::Router(format!(
                        "non-loopback {provider} endpoint cannot use env var '{env_name}'"
                    )));
                }
                if let Some(val) = self.read_env(env_name) {
                    return Ok(Some((val, format!("api key env {env_name} set"))));
                }
            }
        }
        // 3. Standard default env var
        if let Some(default_env) = default_api_key_env_for_provider(provider) {
            if let Some(val) = self.read_env(default_env) {
                return Ok(Some((val, format!("api key env {default_env} set"))));
            }
        }
        if provider == "gemini" {
            if let Some(val) = self.read_env("GOOGLE_API_KEY") {
                return Ok(Some((val, "api key env GOOGLE_API_KEY set".to_string())));
            }
        }
        Ok(None)
    }

    fn resolve_route_base_url(
        &self,
        provider: &str,
        route_base_url: Option<&str>,
    ) -> Result<String, AiError> {
        if let Some(u) = route_base_url.map(str::trim).filter(|s| !s.is_empty()) {
            return Ok(u.to_string());
        }
        let file = self.home.load_provider_credentials().map_err(|e| {
            AiError::Router(format!(
                "failed to load credentials.json: {}",
                redact_secrets(&e.to_string()).text
            ))
        })?;
        if let Some(u) = file
            .providers
            .get(provider)
            .filter(|e| e.enabled)
            .and_then(|e| e.base_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(u.to_string());
        }
        let env_base = match provider {
            "anthropic" => self.read_env("ANTHROPIC_BASE_URL"),
            "openai" => self.read_env("OPENAI_BASE_URL"),
            "ollama" => self
                .read_env("OLLAMA_HOST")
                .map(|h| normalize_ollama_host(&h)),
            "llama-cpp" => self
                .read_env("LLAMA_CPP_BASE_URL")
                .map(|u| normalize_openai_compat_base_url(&u)),
            "vllm" => self
                .read_env("VLLM_BASE_URL")
                .map(|u| normalize_openai_compat_base_url(&u)),
            _ => None,
        };
        Ok(env_base
            .unwrap_or_else(|| jeo_bot_types::api_provider_default_base_url(provider).to_string()))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn probe_route_availability(
        &self,
        route: &ProviderRouteEntry,
        claude_cache: &mut Option<bool>,
        ollama_cache: &mut BTreeMap<String, bool>,
        probe_ollama: bool,
        claude_config_dir: Option<&str>,
        base_profile_dir: Option<&Path>,
        accounts: &ManagedAccountsFile,
    ) -> (bool, String) {
        self.is_route_available_with_profile(
            route,
            claude_cache,
            ollama_cache,
            probe_ollama,
            claude_config_dir,
            base_profile_dir,
            accounts,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn is_route_available_with_profile(
        &self,
        route: &ProviderRouteEntry,
        claude_cache: &mut Option<bool>,
        ollama_cache: &mut BTreeMap<String, bool>,
        probe_ollama: bool,
        claude_config_dir: Option<&str>,
        base_profile_dir: Option<&Path>,
        accounts: &ManagedAccountsFile,
    ) -> (bool, String) {
        if !route.enabled {
            return (false, "disabled".to_string());
        }
        match route.provider.as_str() {
            "mock" => (true, "mock always available".to_string()),
            "claude-cli" => {
                #[cfg(any(test, feature = "test-loopback"))]
                if let Some(forced) = self.test_claude_logged_in {
                    return (
                        forced,
                        if forced {
                            "claude-cli logged in (test)"
                        } else {
                            "claude-cli not logged in (test)"
                        }
                        .to_string(),
                    );
                }
                let profile_dir = match self.resolve_profile_dir_for_route(
                    CliAgentKind::Claude,
                    route.managed_account.as_deref(),
                    base_profile_dir,
                    accounts,
                ) {
                    Ok(p) => p,
                    Err(e) => return (false, e.to_string()),
                };
                let ok = if let Some(ref pd) = profile_dir {
                    let s = pd.to_string_lossy();
                    let claude_bin = self.effective_claude_bin();
                    let st = probe_claude_cli_with_bin(&claude_bin, Some(s.as_ref()));
                    st.available && st.logged_in
                } else {
                    *claude_cache.get_or_insert_with(|| {
                        let claude_bin = self.effective_claude_bin();
                        let st = probe_claude_cli_with_bin(&claude_bin, claude_config_dir);
                        st.available && st.logged_in
                    })
                };
                (
                    ok,
                    if ok {
                        "claude-cli logged in"
                    } else {
                        "claude-cli unavailable or not logged in"
                    }
                    .to_string(),
                )
            }
            "agy-cli" | "codex-cli" | "jeo-cli" | "gemini-cli" | "opencode-cli" | "pi-cli"
            | "kimi-cli" => {
                let kind = CliAgentKind::from_provider_name(&route.provider)
                    .expect("known cli agent provider");
                #[cfg(any(test, feature = "test-loopback"))]
                if let Some(ref forced_map) = self.test_agent_logins {
                    if let Some(&forced) = forced_map.get(&kind) {
                        return (
                            forced,
                            if forced {
                                format!("{} logged in (test)", route.provider)
                            } else {
                                format!("{} not logged in (test)", route.provider)
                            },
                        );
                    }
                }
                let profile_dir = match self.resolve_profile_dir_for_route(
                    kind,
                    route.managed_account.as_deref(),
                    base_profile_dir,
                    accounts,
                ) {
                    Ok(p) => p,
                    Err(e) => return (false, e.to_string()),
                };
                let st = AgentLoginManager::new(self.agent_bins.clone()).probe_single_with_profile(
                    kind,
                    claude_config_dir,
                    profile_dir.as_deref(),
                );
                if st.logged_in {
                    (true, format!("{} logged in", route.provider))
                } else {
                    (
                        false,
                        st.remediation.unwrap_or_else(|| {
                            format!(
                                "{} unavailable or not logged in (run `{}`)",
                                route.provider,
                                kind.login_hint()
                            )
                        }),
                    )
                }
            }
            "ollama" => {
                let host = match self.resolve_route_base_url("ollama", route.base_url.as_deref()) {
                    Ok(h) => h,
                    Err(e) => return (false, format!("credentials.json error: {e}")),
                };
                if self.verify_url("ollama", &host).is_err() {
                    return (false, "ollama base_url rejected by SSRF policy".to_string());
                }
                #[cfg(any(test, feature = "test-loopback"))]
                if let Some(forced) = self.test_ollama_reachable {
                    return (
                        forced,
                        if forced {
                            "ollama reachable (test)"
                        } else {
                            "ollama unreachable (test)"
                        }
                        .to_string(),
                    );
                }
                if !probe_ollama {
                    return (true, "ollama configured (probe skipped)".to_string());
                }
                let ok = *ollama_cache.entry(host.clone()).or_insert_with(|| {
                    probe_ollama_reachable(&host, DEFAULT_OLLAMA_PROBE_TIMEOUT_MS)
                });
                (
                    ok,
                    if ok {
                        "ollama reachable"
                    } else {
                        "ollama unreachable"
                    }
                    .to_string(),
                )
            }
            "llama-cpp" | "vllm" => {
                let base =
                    match self.resolve_route_base_url(&route.provider, route.base_url.as_deref()) {
                        Ok(u) => normalize_openai_compat_base_url(&u),
                        Err(e) => return (false, format!("credentials.json error: {e}")),
                    };
                if self.verify_url(&route.provider, &base).is_err() {
                    return (
                        false,
                        format!("{} base_url rejected by SSRF policy", route.provider),
                    );
                }
                let creds = match self.home.load_provider_credentials() {
                    Ok(c) => c,
                    Err(e) => return (false, format!("credentials.json error: {e}")),
                };
                let cred_entry = creds.providers.get(&route.provider).filter(|e| e.enabled);
                let requires_env_key = route.api_key_env.is_some()
                    || cred_entry
                        .is_some_and(|e| e.auth_source == jeo_bot_types::ApiAuthSource::EnvVar);
                let resolved_key = match self.resolve_route_api_key_for_url(
                    &route.provider,
                    route.api_key_env.as_deref(),
                    Some(&base),
                ) {
                    Ok(opt) => opt.map(|(k, _)| k),
                    Err(e) => return (false, format!("key policy rejected: {e}")),
                };
                if requires_env_key && resolved_key.is_none() {
                    let expected = route
                        .api_key_env
                        .as_deref()
                        .or_else(|| cred_entry.and_then(|e| e.api_key_env.as_deref()))
                        .or_else(|| default_api_key_env_for_provider(&route.provider))
                        .unwrap_or("API_KEY");
                    return (false, format!("missing api key env {expected}"));
                }
                #[cfg(any(test, feature = "test-loopback"))]
                if let Some(forced) = self.test_ollama_reachable {
                    return (
                        forced,
                        if forced {
                            format!("{} reachable (test)", route.provider)
                        } else {
                            format!("{} unreachable (test)", route.provider)
                        },
                    );
                }
                if !probe_ollama {
                    return (
                        true,
                        format!("{} configured (probe skipped)", route.provider),
                    );
                }
                let cache_key = format!("{}|{base}", route.provider);
                let ok = *ollama_cache.entry(cache_key).or_insert_with(|| {
                    probe_openai_compat_models(
                        &route.provider,
                        &base,
                        resolved_key.as_deref(),
                        DEFAULT_LOCAL_PROBE_TIMEOUT_MS,
                    )
                    .0
                });
                (
                    ok,
                    if ok {
                        format!("{} reachable", route.provider)
                    } else {
                        format!("{} unreachable", route.provider)
                    },
                )
            }
            "anthropic" | "openai" | "gemini" | "openrouter" => {
                match self.resolve_route_api_key(&route.provider, route.api_key_env.as_deref()) {
                    Ok(Some((_key, reason))) => (true, reason),
                    Ok(None) => {
                        let expected = route
                            .api_key_env
                            .as_deref()
                            .or_else(|| default_api_key_env_for_provider(&route.provider))
                            .unwrap_or("API_KEY");
                        (
                            false,
                            format!("missing stored key in credentials.json or env {expected}"),
                        )
                    }
                    Err(e) => (false, format!("credentials.json error: {e}")),
                }
            }
            other => (false, format!("unsupported provider '{other}'")),
        }
    }

    pub fn plan_routes(
        &self,
        cfg: &RouterConfig,
        prompt: &str,
        profile_override: Option<RouterProfile>,
        dry_run: bool,
        claude_config_dir: Option<&str>,
    ) -> Result<(RouteDecision, Vec<ProviderRouteEntry>), AiError> {
        self.plan_routes_with_profile(
            cfg,
            prompt,
            profile_override,
            dry_run,
            claude_config_dir,
            None,
        )
    }

    pub fn plan_routes_with_profile(
        &self,
        cfg: &RouterConfig,
        prompt: &str,
        profile_override: Option<RouterProfile>,
        dry_run: bool,
        claude_config_dir: Option<&str>,
        base_profile_dir: Option<&Path>,
    ) -> Result<(RouteDecision, Vec<ProviderRouteEntry>), AiError> {
        let profile = profile_override.unwrap_or(cfg.default_profile);
        let task_kind = classify_prompt_task(prompt, Some(profile));
        let accounts = self
            .home
            .load_accounts_file()
            .map_err(|e| AiError::Router(format!("failed to load accounts.json: {e}")))?;
        let health_rows = if self.home.db_path().exists() {
            self.home
                .open_db()
                .and_then(|db| db.list_router_health())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let health_map: BTreeMap<(String, String), RouterHealthRow> = health_rows
            .into_iter()
            .map(|r| ((r.provider.clone(), r.model.clone()), r))
            .collect();
        let now = Utc::now();
        let lookup_cooldown = |entry: &ProviderRouteEntry| {
            let health = health_map.get(&route_health_key_with_accounts(entry, Some(&accounts)));
            let cooldown_dt = health
                .and_then(|h| h.cooldown_until.as_deref())
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            let in_cooldown = cooldown_dt.is_some_and(|dt| dt > now);
            let cooldown_until = if in_cooldown {
                health.and_then(|h| h.cooldown_until.clone())
            } else {
                None
            };
            (in_cooldown, cooldown_until, cooldown_dt)
        };

        let mut claude_cache = None;
        let mut ollama_cache = BTreeMap::new();

        struct EvaluatedRoute {
            entry: ProviderRouteEntry,
            available: bool,
            in_cooldown: bool,
            cooldown_until: Option<String>,
            cooldown_dt: Option<DateTime<Utc>>,
            reason: String,
            failover_rank: u8,
        }

        let mut evaluated = Vec::with_capacity(cfg.routes.len());
        for route in &cfg.routes {
            if profile == RouterProfile::Local && !is_local_route(route) {
                continue;
            }
            if profile == RouterProfile::Coding {
                if route.role == Some(jeo_bot_types::AgentRole::Chat) {
                    continue;
                }
            } else if route.role == Some(jeo_bot_types::AgentRole::Coding)
                || route.provider == "opencode-cli"
            {
                continue;
            }
            let (mut available, mut reason) = self.is_route_available_with_profile(
                route,
                &mut claude_cache,
                &mut ollama_cache,
                !dry_run,
                claude_config_dir,
                base_profile_dir,
                &accounts,
            );
            if dry_run && route.enabled && !available {
                // Dry-run still shows routes in decision chain while recording actual availability.
                reason = format!("{reason} (dry-run preview)");
            }
            let (in_cooldown, cooldown_until, cooldown_dt) = lookup_cooldown(route);
            if in_cooldown {
                reason = format!(
                    "circuit breaker cooldown until {}",
                    cooldown_until.as_deref().unwrap_or("later")
                );
            }
            if available && !route.enabled {
                available = false;
            }
            evaluated.push(EvaluatedRoute {
                entry: route.clone(),
                available,
                in_cooldown,
                cooldown_until: cooldown_until.clone(),
                cooldown_dt,
                reason,
                failover_rank: 0,
            });
            // Multi-account Chat failover: when neither caller nor route pinned a specific
            // managed account, expose remaining logged-in managed accounts for this CLI agent
            // right after the primary entry so 429/quota errors fail over cleanly across accounts.
            if profile != RouterProfile::Coding
                && base_profile_dir.is_none()
                && route.managed_account.is_none()
                && route.enabled
            {
                if let Some(kind) = CliAgentKind::from_provider_name(&route.provider) {
                    let active_id = accounts
                        .accounts
                        .iter()
                        .find(|a| a.agent == kind && a.active)
                        .map(|a| a.id.as_str());
                    for extra in accounts
                        .accounts
                        .iter()
                        .filter(|a| a.agent == kind && a.last_logged_in)
                    {
                        if active_id == Some(extra.id.as_str()) {
                            continue;
                        }
                        if evaluated.iter().any(|e| {
                            e.entry.provider == route.provider
                                && e.entry.managed_account.as_deref() == Some(extra.id.as_str())
                        }) {
                            continue;
                        }
                        let mut alt = route.clone();
                        alt.managed_account = Some(extra.id.clone());
                        let canon_alt_profile = self
                            .home
                            .account_profile_dir(kind, &extra.id)
                            .ok()
                            .and_then(|p| {
                                validate_managed_profile_dir_containment(
                                    &self.home.accounts_dir(),
                                    &p,
                                )
                                .ok()
                            });
                        let Some(canon_alt_profile) = canon_alt_profile else {
                            continue;
                        };
                        let jeo_forced_test = {
                            #[cfg(any(test, feature = "test-loopback"))]
                            {
                                self.test_agent_logins
                                    .as_ref()
                                    .is_some_and(|m| m.contains_key(&kind))
                            }
                            #[cfg(not(any(test, feature = "test-loopback")))]
                            {
                                false
                            }
                        };
                        let (alt_avail, alt_reason) = if dry_run {
                            (true, format!("managed account '{}' (failover)", extra.id))
                        } else if kind == CliAgentKind::Jeo && !jeo_forced_test {
                            let st = AgentLoginManager::new(self.agent_bins.clone())
                                .probe_single_with_profile(
                                    kind,
                                    claude_config_dir,
                                    Some(canon_alt_profile.as_path()),
                                );
                            if st.logged_in {
                                if let Some((rep, _)) =
                                    jeo_bot_types::reconcile_model_for_status(&alt.model, &st)
                                {
                                    alt.model = rep;
                                }
                                (true, format!("{} logged in", alt.provider))
                            } else {
                                (
                                    false,
                                    st.remediation.unwrap_or_else(|| {
                                        format!("{} unavailable or not logged in", alt.provider)
                                    }),
                                )
                            }
                        } else {
                            self.is_route_available_with_profile(
                                &alt,
                                &mut claude_cache,
                                &mut ollama_cache,
                                false,
                                claude_config_dir,
                                None,
                                &accounts,
                            )
                        };
                        if alt_avail {
                            let (alt_in_cooldown, alt_cooldown_until, alt_cooldown_dt) =
                                lookup_cooldown(&alt);
                            let alt_reason = if alt_in_cooldown {
                                format!(
                                    "circuit breaker cooldown until {}",
                                    alt_cooldown_until.as_deref().unwrap_or("later")
                                )
                            } else {
                                alt_reason
                            };
                            evaluated.push(EvaluatedRoute {
                                entry: alt,
                                available: true,
                                in_cooldown: alt_in_cooldown,
                                cooldown_until: alt_cooldown_until,
                                cooldown_dt: alt_cooldown_dt,
                                reason: alt_reason,
                                failover_rank: 1,
                            });
                        }
                    }
                    // Also include implicit `system` fallback if an isolated account is active.
                    if active_id.is_some()
                        && !evaluated.iter().any(|e| {
                            e.entry.provider == route.provider
                                && e.entry.managed_account.as_deref() == Some("system")
                        })
                    {
                        let mut sys_alt = route.clone();
                        sys_alt.managed_account = Some("system".to_string());
                        if !dry_run {
                            let jeo_forced_test = {
                                #[cfg(any(test, feature = "test-loopback"))]
                                {
                                    self.test_agent_logins
                                        .as_ref()
                                        .is_some_and(|m| m.contains_key(&kind))
                                }
                                #[cfg(not(any(test, feature = "test-loopback")))]
                                {
                                    false
                                }
                            };
                            let (sys_ok, sys_reason) =
                                if kind == CliAgentKind::Jeo && !jeo_forced_test {
                                    let st = AgentLoginManager::new(self.agent_bins.clone())
                                        .probe_single_with_profile(kind, claude_config_dir, None);
                                    if st.logged_in {
                                        if let Some((rep, _)) =
                                            jeo_bot_types::reconcile_model_for_status(
                                                &sys_alt.model,
                                                &st,
                                            )
                                        {
                                            sys_alt.model = rep;
                                        }
                                        (true, format!("{} logged in", sys_alt.provider))
                                    } else {
                                        (
                                            false,
                                            st.remediation.unwrap_or_else(|| {
                                                format!(
                                                    "{} unavailable or not logged in",
                                                    sys_alt.provider
                                                )
                                            }),
                                        )
                                    }
                                } else {
                                    self.is_route_available_with_profile(
                                        &sys_alt,
                                        &mut claude_cache,
                                        &mut ollama_cache,
                                        false,
                                        claude_config_dir,
                                        None,
                                        &accounts,
                                    )
                                };
                            if sys_ok {
                                let (sys_in_cooldown, sys_cooldown_until, sys_cooldown_dt) =
                                    lookup_cooldown(&sys_alt);
                                let sys_reason = if sys_in_cooldown {
                                    format!(
                                        "circuit breaker cooldown until {}",
                                        sys_cooldown_until.as_deref().unwrap_or("later")
                                    )
                                } else {
                                    sys_reason
                                };
                                evaluated.push(EvaluatedRoute {
                                    entry: sys_alt,
                                    available: true,
                                    in_cooldown: sys_in_cooldown,
                                    cooldown_until: sys_cooldown_until,
                                    cooldown_dt: sys_cooldown_dt,
                                    reason: sys_reason,
                                    failover_rank: 2,
                                });
                            }
                        }
                    }
                }
            }
        }

        // Rank routes by effective strategy + profile + task kind.
        let effective_strategy = cfg.strategy;
        // The one that the owner chose as the default comes before what the strategy would take.
        let after_choice = |route: &ProviderRouteEntry| {
            profile != RouterProfile::Default || route.priority > DEFAULT_CHOICE_PRIORITY
        };
        evaluated.sort_by(|a, b| {
            let a_prof = profile_match_rank(&a.entry, profile);
            let b_prof = profile_match_rank(&b.entry, profile);
            let key_a = ranking_key(&a.entry, effective_strategy, profile, task_kind, a_prof);
            let key_b = ranking_key(&b.entry, effective_strategy, profile, task_kind, b_prof);
            (
                after_choice(&a.entry),
                key_a.0,
                key_a.1,
                key_a.2,
                key_a.3,
                &key_a.4,
                a.failover_rank,
                &key_a.5,
            )
                .cmp(&(
                    after_choice(&b.entry),
                    key_b.0,
                    key_b.1,
                    key_b.2,
                    key_b.3,
                    &key_b.4,
                    b.failover_rank,
                    &key_b.5,
                ))
        });

        let healthy_available: Vec<&EvaluatedRoute> = evaluated
            .iter()
            .filter(|e| e.available && !e.in_cooldown)
            .collect();
        let cooling_available: Vec<&EvaluatedRoute> = evaluated
            .iter()
            .filter(|e| e.available && e.in_cooldown)
            .collect();

        let mut executable: Vec<ProviderRouteEntry> = Vec::new();
        let decision_reason: String;

        if !healthy_available.is_empty() {
            for e in &healthy_available {
                executable.push(e.entry.clone());
            }
            decision_reason = format!(
                "strategy={} profile={} task={}",
                effective_strategy.as_str(),
                profile.as_str(),
                task_kind.as_str()
            );
        } else if !cooling_available.is_empty() {
            let mut sorted_cooling = cooling_available;
            sorted_cooling.sort_by_key(|e| e.cooldown_dt);
            for e in &sorted_cooling {
                executable.push(e.entry.clone());
            }
            decision_reason =
                "all available routes are in cooldown; falling back to earliest-expiring route"
                    .to_string();
        } else {
            decision_reason = if dry_run {
                "no logged-in agents or available routes for dry-run".to_string()
            } else {
                "no available routes configured".to_string()
            };
        }

        // Order candidate info so executable routes appear first in exact execution order.
        let mut candidates = Vec::with_capacity(evaluated.len());
        let mut emitted = std::collections::BTreeSet::new();
        for exec in &executable {
            if let Some(ev) = evaluated.iter().find(|e| {
                e.entry.provider == exec.provider
                    && e.entry.model == exec.model
                    && e.entry.managed_account == exec.managed_account
            }) {
                emitted.insert((
                    exec.provider.clone(),
                    exec.model.clone(),
                    exec.managed_account.clone(),
                ));
                candidates.push(RouteCandidateInfo {
                    provider: ev.entry.provider.clone(),
                    model: ev.entry.model.clone(),
                    priority: ev.entry.priority,
                    cost_tier: ev.entry.cost_tier,
                    max_context_tokens: ev.entry.max_context_tokens,
                    available: ev.available,
                    in_cooldown: ev.in_cooldown,
                    cooldown_until: ev.cooldown_until.clone(),
                    reason: ev.reason.clone(),
                });
            }
        }
        for ev in &evaluated {
            if emitted.insert((
                ev.entry.provider.clone(),
                ev.entry.model.clone(),
                ev.entry.managed_account.clone(),
            )) {
                candidates.push(RouteCandidateInfo {
                    provider: ev.entry.provider.clone(),
                    model: ev.entry.model.clone(),
                    priority: ev.entry.priority,
                    cost_tier: ev.entry.cost_tier,
                    max_context_tokens: ev.entry.max_context_tokens,
                    available: ev.available,
                    in_cooldown: ev.in_cooldown,
                    cooldown_until: ev.cooldown_until.clone(),
                    reason: ev.reason.clone(),
                });
            }
        }

        let selected = executable.first();
        let decision = RouteDecision {
            strategy: effective_strategy,
            profile,
            task_kind,
            selected_provider: selected.map(|r| r.provider.clone()),
            selected_model: selected.map(|r| r.model.clone()),
            reason: decision_reason,
            candidates,
        };
        Ok((decision, executable))
    }

    pub fn complete(&self, req: &ChatRequest) -> Result<(ChatResponse, RouteDecision), AiError> {
        let cfg = {
            #[cfg(any(test, feature = "test-loopback"))]
            {
                if self.test_loopback {
                    let path = self.home.router_config_path();
                    let raw = std::fs::read_to_string(&path)
                        .map_err(|e| AiError::Router(format!("failed to read router.json: {e}")))?;
                    let cfg: RouterConfig = serde_json::from_str(&raw)
                        .map_err(|e| AiError::Router(format!("invalid router.json: {e}")))?;
                    self.validate_config_for_runtime(&cfg)?;
                    cfg
                } else {
                    self.load_config_or_err()?
                }
            }
            #[cfg(not(any(test, feature = "test-loopback")))]
            {
                self.load_config_or_err()?
            }
        };
        self.complete_with_config(&cfg, req)
    }

    fn resolve_total_timeout_secs(&self, cfg_timeout: Option<u64>, req: &ChatRequest) -> u64 {
        let env_val = self.read_env("JEO_BOT_ROUTER_TIMEOUT_SECS");
        resolve_router_timeout_secs(cfg_timeout, env_val.as_deref(), req.timeout_secs)
    }

    fn read_configured_default_timeout(&self) -> Option<u64> {
        #[cfg(any(test, feature = "test-loopback"))]
        if self.test_loopback {
            let raw = std::fs::read_to_string(self.home.router_config_path()).ok()?;
            let cfg: RouterConfig = serde_json::from_str(&raw).ok()?;
            return cfg.default_timeout_secs;
        }
        self.home
            .load_router_config()
            .ok()
            .flatten()
            .and_then(|c| c.default_timeout_secs)
    }

    pub fn complete_with_config(
        &self,
        cfg: &RouterConfig,
        req: &ChatRequest,
    ) -> Result<(ChatResponse, RouteDecision), AiError> {
        self.validate_config_for_runtime(cfg)?;
        let (jev_profile, jev_thinking_hint) = if req.router_profile.is_none() {
            if let Some(ref jev) = self.jev_router {
                let advice = jev_route_model(
                    jev,
                    &req.user_prompt,
                    &req.bot_slug,
                    Instant::now() + Duration::from_millis(300),
                );
                let out = (Some(advice.profile), Some(advice.thinking));
                *self
                    .last_jev_route_advice
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(advice);
                out
            } else {
                *self
                    .last_jev_route_advice
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = None;
                (None, None)
            }
        } else {
            *self
                .last_jev_route_advice
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
            (None, None)
        };
        // Filtered before planning: planning falls back to a route in cooldown only when no
        // other route is left, and a route with tools must not count as one.
        let (allowed_cfg, refused) = split_off_routes_with_tools(req, cfg)?;
        let (mut decision, candidates) = self.plan_routes_with_profile(
            &allowed_cfg,
            &req.user_prompt,
            req.router_profile.or(jev_profile),
            req.dry_run,
            req.claude_config_dir.as_deref(),
            req.profile_dir.as_deref(),
        )?;
        if candidates.is_empty() && !refused.is_empty() {
            return Err(AiError::Router(format!(
                "no agent without tools is available for prompts from {}; log in to claude, pi or jeo, or configure an API provider",
                req.origin
            )));
        }
        decision
            .candidates
            .extend(refused.iter().map(|route| RouteCandidateInfo {
                provider: route.provider.clone(),
                model: route.model.clone(),
                priority: route.priority,
                cost_tier: route.cost_tier,
                max_context_tokens: route.max_context_tokens,
                available: false,
                in_cooldown: false,
                cooldown_until: None,
                reason: format!("not allowed for prompts from {}: runs tools", req.origin),
            }));

        let requested_is_auto = match req.thinking {
            Some(ThinkingLevel::Auto) => true,
            Some(_) => false,
            None => cfg.default_thinking == ThinkingLevel::Auto,
        };
        let raw_resolved_thinking = match req.thinking {
            Some(ThinkingLevel::Auto) => jev_thinking_hint
                .unwrap_or_else(|| resolve_auto_thinking(decision.profile, decision.task_kind)),
            Some(level) => level,
            None if cfg.default_thinking != ThinkingLevel::Auto => cfg.default_thinking,
            None => jev_thinking_hint
                .unwrap_or_else(|| resolve_auto_thinking(decision.profile, decision.task_kind)),
        };
        // M5: Only cap automatic / JEV-selected thinking levels; explicit user session overrides
        // (`req.thinking = Some(level != Auto)`) always obey session > bot > global precedence.
        let resolved_thinking = if requested_is_auto {
            match self.jev_thinking_cap {
                Some(cap) => cap_thinking_level(raw_resolved_thinking, cap),
                None => raw_resolved_thinking,
            }
        } else {
            raw_resolved_thinking
        };
        let candidate_thinking = |provider: &str| {
            if requested_is_auto && provider.eq_ignore_ascii_case("anthropic") {
                ThinkingLevel::Auto
            } else {
                resolved_thinking
            }
        };

        if req.dry_run {
            let selected = candidates.first().ok_or_else(|| {
                AiError::Router(format!(
                    "no logged-in agents or available routes for profile '{}' (strategy '{}'); run `jbs auth login <agy|claude|codex|jeo>` and `jbs auth sync-router`, or configure a provider API key",
                    decision.profile.as_str(),
                    decision.strategy.as_str()
                ))
            })?;
            let effective_thinking = candidate_thinking(&selected.provider);
            let preview: String = req.user_prompt.trim().chars().take(120).collect();
            let text = if let Some(custom) = req.mock_replies.get(&req.bot_slug) {
                custom.clone()
            } else {
                format!(
                    "[dry-run:{}:{}/{}] acknowledged: {}",
                    req.bot_slug, selected.provider, selected.model, preview
                )
            };
            let provider_kind =
                ProviderKind::from_str(&selected.provider).unwrap_or(ProviderKind::Mock);
            let trace = RouterExecutionTrace {
                selected_provider: selected.provider.clone(),
                selected_model: selected.model.clone(),
                profile: decision.profile,
                task_kind: decision.task_kind,
                strategy: decision.strategy,
                effective_thinking: Some(effective_thinking),
                fallback_attempts: 0,
                fallback_used: false,
                latency_ms: 0,
                attempts: vec![RouterAttemptRecord {
                    provider: selected.provider.clone(),
                    model: selected.model.clone(),
                    status: "dry_run".to_string(),
                    error_code: None,
                    error: None,
                    latency_ms: 0,
                }],
            };
            return Ok((
                ChatResponse {
                    provider: provider_kind,
                    model: selected.model.clone(),
                    text,
                    dry_run: true,
                    budget: None,
                    router_trace: Some(trace),
                    thinking_level: Some(effective_thinking),
                    thinking_note: None,
                },
                decision,
            ));
        }

        if candidates.is_empty() {
            // Routes that this profile leaves out may well work, so nobody is told to log in.
            let left_out = allowed_cfg.routes.iter().filter(|r| r.enabled).any(|r| {
                let same = |c: &RouteCandidateInfo| c.provider == r.provider && c.model == r.model;
                !decision.candidates.iter().any(same)
            });
            if !left_out {
                return Err(AiError::NoProviderConfigured(req.bot_slug.clone()));
            }
            return Err(AiError::Router(format!(
                "no logged-in agents or available routes for profile '{}' (strategy '{}'); run `jbs auth login <agy|claude|codex|jeo>` and `jbs auth sync-router`, or configure a provider API key",
                decision.profile.as_str(),
                decision.strategy.as_str()
            )));
        }

        let max_hops = clamp_fallback_hops(cfg.max_fallback_hops) as usize;
        let total_timeout_secs = self.resolve_total_timeout_secs(cfg.default_timeout_secs, req);
        let overall_start = Instant::now();
        let deadline = overall_start + req.control.clamp(Duration::from_secs(total_timeout_secs));

        let mut attempts: Vec<RouterAttemptRecord> = Vec::new();
        let mut last_err: Option<AiError> = None;
        let mut primary_timeout: Option<(&'static str, u64)> = None;
        let mut hop_count = 0usize;
        let mut idx = 0usize;

        while idx < candidates.len() && hop_count < max_hops {
            if req.control.cancel.is_cancelled() {
                last_err = Some(AiError::Cancelled { provider: "router" });
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                last_err = Some(AiError::Timeout {
                    provider: "router",
                    timeout_secs: total_timeout_secs,
                });
                break;
            }
            let remaining_hops = (max_hops - hop_count).min(candidates.len() - idx);
            let hop_budget = compute_hop_budget(remaining, remaining_hops);
            let route = &candidates[idx];
            let effective_thinking = candidate_thinking(&route.provider);
            let mut route_req = req.clone();
            route_req.thinking = Some(effective_thinking);
            hop_count += 1;
            let attempt_start = Instant::now();
            emit_progress(
                req,
                TaskProgressSignal::RouteSelected {
                    provider: route.provider.clone(),
                    model: route.model.clone(),
                    profile: decision.profile.as_str().to_string(),
                    effective_thinking,
                },
            );

            let route_health_key_pair = self.resolved_route_health_key(route);
            match self.execute_single_route(route, &route_req, hop_budget) {
                Ok(mut resp) => {
                    let lat_ms = attempt_start.elapsed().as_millis() as u64;
                    let total_lat = overall_start.elapsed().as_millis() as u64;
                    let fallback_attempts = hop_count.saturating_sub(1);
                    let fallback_used = fallback_attempts > 0;
                    let final_thinking = resp.thinking_level.unwrap_or(effective_thinking);
                    resp.thinking_level = Some(final_thinking);
                    attempts.push(RouterAttemptRecord {
                        provider: route.provider.clone(),
                        model: resp.model.clone(),
                        status: "ok".to_string(),
                        error_code: None,
                        error: None,
                        latency_ms: lat_ms,
                    });
                    if let Ok(db) = self.home.open_db() {
                        let (health_provider, health_model) = &route_health_key_pair;
                        let _ = db.record_router_success(
                            health_provider,
                            health_model,
                            lat_ms,
                            fallback_used,
                        );
                        let _ = db.append_router_audit_with_thinking(
                            decision.profile.as_str(),
                            &route.provider,
                            &route.model,
                            fallback_attempts as u32,
                            "ok",
                            total_lat,
                            Some(final_thinking.as_str()),
                        );
                    }
                    resp.router_trace = Some(RouterExecutionTrace {
                        selected_provider: route.provider.clone(),
                        selected_model: resp.model.clone(),
                        profile: decision.profile,
                        task_kind: decision.task_kind,
                        strategy: decision.strategy,
                        effective_thinking: Some(final_thinking),
                        fallback_attempts,
                        fallback_used,
                        latency_ms: total_lat,
                        attempts,
                    });
                    return Ok((resp, decision));
                }
                Err(err) => {
                    if attempts.is_empty() {
                        if let AiError::Timeout {
                            provider,
                            timeout_secs,
                        } = &err
                        {
                            primary_timeout = Some((*provider, *timeout_secs));
                        }
                    }
                    let lat_ms = attempt_start.elapsed().as_millis() as u64;
                    let action = classify_failure_for_route(&err, route, decision.profile);
                    let err_code = failure_code(&err);
                    let safe_err = redact_secrets(&err.to_string()).text;
                    let has_more_hops = hop_count < max_hops && idx + 1 < candidates.len();

                    match action {
                        FailureAction::FailoverRecordHealth => {
                            if let Ok(db) = self.home.open_db() {
                                let (health_provider, health_model) = &route_health_key_pair;
                                let _ = db.record_router_failure(
                                    health_provider,
                                    health_model,
                                    &err_code,
                                    lat_ms,
                                    route.cooldown_secs,
                                    has_more_hops,
                                );
                            }
                            if has_more_hops {
                                let next_route = &candidates[idx + 1];
                                emit_progress(
                                    req,
                                    TaskProgressSignal::Fallback {
                                        from_provider: route.provider.clone(),
                                        from_model: route.model.clone(),
                                        to_provider: next_route.provider.clone(),
                                        to_model: next_route.model.clone(),
                                        hop: hop_count as u32,
                                        reason: safe_err.clone(),
                                    },
                                );
                            }
                            attempts.push(RouterAttemptRecord {
                                provider: route.provider.clone(),
                                model: route.model.clone(),
                                status: "failed".to_string(),
                                error_code: Some(err_code),
                                error: Some(safe_err),
                                latency_ms: lat_ms,
                            });
                            last_err = Some(err);
                            idx += 1;
                        }
                        FailureAction::BadRequestCheckContext => {
                            let next_higher = if hop_count < max_hops {
                                (idx + 1..candidates.len()).find(|&j| {
                                    candidates[j].max_context_tokens > route.max_context_tokens
                                })
                            } else {
                                None
                            };
                            if let Some(next_idx) = next_higher {
                                let next_route = &candidates[next_idx];
                                emit_progress(
                                    req,
                                    TaskProgressSignal::Fallback {
                                        from_provider: route.provider.clone(),
                                        from_model: route.model.clone(),
                                        to_provider: next_route.provider.clone(),
                                        to_model: next_route.model.clone(),
                                        hop: hop_count as u32,
                                        reason: safe_err.clone(),
                                    },
                                );
                            }
                            attempts.push(RouterAttemptRecord {
                                provider: route.provider.clone(),
                                model: route.model.clone(),
                                status: "bad_request".to_string(),
                                error_code: Some(err_code),
                                error: Some(safe_err),
                                latency_ms: lat_ms,
                            });
                            last_err = Some(err);
                            if let Some(next_idx) = next_higher {
                                idx = next_idx;
                            } else {
                                break;
                            }
                        }
                        FailureAction::StopNoRetry => {
                            attempts.push(RouterAttemptRecord {
                                provider: route.provider.clone(),
                                model: route.model.clone(),
                                status: "error".to_string(),
                                error_code: Some(err_code),
                                error: Some(safe_err),
                                latency_ms: lat_ms,
                            });
                            last_err = Some(err);
                            break;
                        }
                    }
                }
            }
        }

        let total_lat = overall_start.elapsed().as_millis() as u64;
        if let Ok(db) = self.home.open_db() {
            let last_attempt = attempts.last();
            let p = last_attempt.map(|a| a.provider.as_str()).unwrap_or("none");
            let m = last_attempt.map(|a| a.model.as_str()).unwrap_or("none");
            let audit_thinking = candidate_thinking(p);
            let _ = db.append_router_audit_with_thinking(
                decision.profile.as_str(),
                p,
                m,
                hop_count.saturating_sub(1) as u32,
                "error",
                total_lat,
                Some(audit_thinking.as_str()),
            );
        }
        let final_err = match last_err {
            Some(err @ AiError::Cancelled { .. }) | Some(err @ AiError::Timeout { .. }) => err,
            _ if Instant::now() >= deadline => AiError::Timeout {
                provider: "router",
                timeout_secs: total_timeout_secs,
            },
            _ if primary_timeout.is_some() => {
                let (provider, timeout_secs) = primary_timeout.unwrap();
                AiError::Timeout {
                    provider,
                    timeout_secs,
                }
            }
            Some(err) => err,
            None => AiError::Router("all router fallback attempts failed".to_string()),
        };
        Err(final_err)
    }

    pub fn complete_explicit_route(
        &self,
        route: &ProviderRouteEntry,
        req: &ChatRequest,
    ) -> Result<ChatResponse, AiError> {
        if !route.enabled {
            return Err(AiError::Router(format!(
                "route '{}/{}' is disabled",
                route.provider, route.model
            )));
        }
        if let Some(kind) = CliAgentKind::from_provider_name(&route.provider) {
            ensure_chat_provider_allowed(req, kind.provider_name())?;
        }
        let route_health_key_pair = self.resolved_route_health_key(route);
        if self.home.db_path().exists() {
            if let Ok(db) = self.home.open_db() {
                if let Ok(rows) = db.list_router_health() {
                    let now = Utc::now();
                    let (health_provider, health_model) = &route_health_key_pair;
                    if let Some(h) = rows
                        .iter()
                        .find(|r| r.provider == *health_provider && r.model == *health_model)
                    {
                        if let Some(ref until) = h.cooldown_until {
                            if let Ok(dt) = DateTime::parse_from_rfc3339(until) {
                                if dt.with_timezone(&Utc) > now {
                                    return Err(AiError::Router(format!(
                                        "route '{}/{}' is in circuit-breaker cooldown until {until}",
                                        route.provider, route.model
                                    )));
                                }
                            }
                        }
                    }
                }
            }
        }
        let cfg_timeout = self.read_configured_default_timeout();
        let timeout_secs = self.resolve_total_timeout_secs(cfg_timeout, req);
        let profile = req.router_profile.unwrap_or(RouterProfile::Default);
        let task_kind = classify_prompt_task(&req.user_prompt, req.router_profile);
        let configured_default_thinking = self
            .home
            .load_router_config()
            .ok()
            .flatten()
            .map(|c| c.default_thinking)
            .unwrap_or(ThinkingLevel::Auto);
        let requested_thinking = req.thinking.unwrap_or(configured_default_thinking);
        let effective_thinking = if requested_thinking == ThinkingLevel::Auto {
            if route.provider.eq_ignore_ascii_case("anthropic") {
                ThinkingLevel::Auto
            } else {
                resolve_auto_thinking(profile, task_kind)
            }
        } else {
            requested_thinking
        };
        let mut route_req = req.clone();
        route_req.thinking = Some(effective_thinking);
        emit_progress(
            req,
            TaskProgressSignal::RouteSelected {
                provider: route.provider.clone(),
                model: route.model.clone(),
                profile: profile.as_str().to_string(),
                effective_thinking,
            },
        );
        let start = Instant::now();
        match self.execute_single_route(route, &route_req, Duration::from_secs(timeout_secs)) {
            Ok(mut resp) => {
                let lat_ms = start.elapsed().as_millis() as u64;
                let final_thinking = resp.thinking_level.unwrap_or(effective_thinking);
                resp.thinking_level = Some(final_thinking);
                if let Ok(db) = self.home.open_db() {
                    let (health_provider, health_model) = &route_health_key_pair;
                    let _ = db.record_router_success(health_provider, health_model, lat_ms, false);
                    let _ = db.append_router_audit_with_thinking(
                        profile.as_str(),
                        &route.provider,
                        &route.model,
                        0,
                        "ok",
                        lat_ms,
                        Some(final_thinking.as_str()),
                    );
                }
                resp.router_trace = Some(RouterExecutionTrace {
                    selected_provider: route.provider.clone(),
                    selected_model: resp.model.clone(),
                    profile,
                    task_kind,
                    strategy: RoutingStrategy::Priority,
                    effective_thinking: Some(final_thinking),
                    fallback_attempts: 0,
                    fallback_used: false,
                    latency_ms: lat_ms,
                    attempts: vec![RouterAttemptRecord {
                        provider: route.provider.clone(),
                        model: resp.model.clone(),
                        status: "ok".to_string(),
                        error_code: None,
                        error: None,
                        latency_ms: lat_ms,
                    }],
                });
                Ok(resp)
            }
            Err(err) => {
                let lat_ms = start.elapsed().as_millis() as u64;
                let action = classify_failure_for_route(&err, route, profile);
                let err_code = failure_code(&err);
                if let Ok(db) = self.home.open_db() {
                    if action == FailureAction::FailoverRecordHealth {
                        let (health_provider, health_model) = &route_health_key_pair;
                        let _ = db.record_router_failure(
                            health_provider,
                            health_model,
                            &err_code,
                            lat_ms,
                            route.cooldown_secs,
                            false,
                        );
                    }
                    let _ = db.append_router_audit_with_thinking(
                        profile.as_str(),
                        &route.provider,
                        &route.model,
                        0,
                        "error",
                        lat_ms,
                        Some(effective_thinking.as_str()),
                    );
                }
                Err(err)
            }
        }
    }

    fn execute_single_route(
        &self,
        route: &ProviderRouteEntry,
        base_req: &ChatRequest,
        remaining: Duration,
    ) -> Result<ChatResponse, AiError> {
        let mut req = base_req.clone();
        req.model = Some(route.model.clone());
        req.timeout_secs = Some(remaining.as_secs().max(1));

        let ai = {
            let base = AiRouter::with_claude_bin(&self.claude_bin)
                .with_home(self.home.clone())
                .with_agent_bins(self.agent_bins.clone());
            #[cfg(any(test, feature = "test-loopback"))]
            let base = base.with_test_loopback(self.test_loopback);
            base
        };

        match route.provider.as_str() {
            "mock" => {
                req.dry_run = true;
                req.provider = Some(ProviderKind::Mock);
                ai.complete(&req)
            }
            "claude-cli" => {
                let accounts = self
                    .home
                    .load_accounts_file()
                    .map_err(|e| AiError::Router(format!("failed to load accounts.json: {e}")))?;
                req.profile_dir = self.resolve_profile_dir_for_route(
                    CliAgentKind::Claude,
                    route.managed_account.as_deref(),
                    base_req.profile_dir.as_deref(),
                    &accounts,
                )?;
                req.provider = Some(ProviderKind::ClaudeCli);
                ai.complete(&req)
            }
            "agy-cli" | "codex-cli" | "jeo-cli" | "gemini-cli" | "opencode-cli" | "pi-cli"
            | "kimi-cli" => {
                let kind = CliAgentKind::from_provider_name(&route.provider)
                    .expect("known cli agent provider");
                let accounts = self
                    .home
                    .load_accounts_file()
                    .map_err(|e| AiError::Router(format!("failed to load accounts.json: {e}")))?;
                req.profile_dir = self.resolve_profile_dir_for_route(
                    kind,
                    route.managed_account.as_deref(),
                    base_req.profile_dir.as_deref(),
                    &accounts,
                )?;
                req.provider = Some(ProviderKind::from_cli_agent(kind));
                req.orca_account = route.orca_account.clone();
                req.agent_role = route.role;
                ai.complete(&req)
            }
            "anthropic" => {
                let (key, _) = self
                    .resolve_route_api_key("anthropic", route.api_key_env.as_deref())?
                    .ok_or_else(|| {
                        AiError::Router(
                            "missing stored key or env var for provider 'anthropic'".to_string(),
                        )
                    })?;
                let base = self.resolve_route_base_url("anthropic", route.base_url.as_deref())?;
                self.verify_url("anthropic", &base)?;
                let agent = ai.agent_for_duration(&base, remaining);
                ai.complete_anthropic_with_target(&agent, &req, &base, &key)
                    .map_err(|e| scrub_ai_error(e, &key))
            }
            "openai" => {
                let (key, _) = self
                    .resolve_route_api_key("openai", route.api_key_env.as_deref())?
                    .ok_or_else(|| {
                        AiError::Router(
                            "missing stored key or env var for provider 'openai'".to_string(),
                        )
                    })?;
                let base = self.resolve_route_base_url("openai", route.base_url.as_deref())?;
                self.verify_url("openai", &base)?;
                let agent = ai.agent_for_duration(&base, remaining);
                ai.complete_openai_with_target(&agent, &req, &base, &key)
                    .map_err(|e| scrub_ai_error(e, &key))
            }
            "gemini" => {
                let (key, _) = self
                    .resolve_route_api_key("gemini", route.api_key_env.as_deref())?
                    .ok_or(AiError::MissingApiKey("GEMINI_API_KEY", "gemini"))?;
                let base = self.resolve_route_base_url("gemini", route.base_url.as_deref())?;
                self.verify_url("gemini", &base)?;
                let agent = ai.agent_for_duration(&base, remaining);
                ai.complete_gemini_with_target(&agent, &req, &base, &key)
                    .map_err(|e| scrub_ai_error(e, &key))
            }
            "openrouter" => {
                let (key, _) = self
                    .resolve_route_api_key("openrouter", route.api_key_env.as_deref())?
                    .ok_or_else(|| {
                        AiError::Router(
                            "missing stored key or env var for provider 'openrouter'".to_string(),
                        )
                    })?;
                let base = self.resolve_route_base_url("openrouter", route.base_url.as_deref())?;
                self.verify_url("openrouter", &base)?;
                let agent = ai.agent_for_duration(&base, remaining);
                ai.complete_openrouter_with_target(&agent, &req, &base, &key)
                    .map_err(|e| scrub_ai_error(e, &key))
            }
            "ollama" => {
                let base = self.resolve_route_base_url("ollama", route.base_url.as_deref())?;
                self.verify_url("ollama", &base)?;
                let agent = ai.agent_for_duration(&base, remaining);
                ai.complete_ollama_with_target(&agent, &req, &base)
            }
            "llama-cpp" => {
                let base = self.resolve_route_base_url("llama-cpp", route.base_url.as_deref())?;
                self.verify_url("llama-cpp", &base)?;
                let key_opt = self
                    .resolve_route_api_key_for_url(
                        "llama-cpp",
                        route.api_key_env.as_deref(),
                        Some(&base),
                    )?
                    .map(|(k, _)| k);
                let safe_agent = ai.agent_for_duration(&base, remaining);
                let res =
                    ai.complete_llama_cpp_with_target(&safe_agent, &req, &base, key_opt.as_deref());
                match key_opt {
                    Some(k) => res.map_err(|e| scrub_ai_error(e, &k)),
                    None => res,
                }
            }
            "vllm" => {
                let base = self.resolve_route_base_url("vllm", route.base_url.as_deref())?;
                self.verify_url("vllm", &base)?;
                let key_opt = self
                    .resolve_route_api_key_for_url(
                        "vllm",
                        route.api_key_env.as_deref(),
                        Some(&base),
                    )?
                    .map(|(k, _)| k);
                let safe_agent = ai.agent_for_duration(&base, remaining);
                let res =
                    ai.complete_vllm_with_target(&safe_agent, &req, &base, key_opt.as_deref());
                match key_opt {
                    Some(k) => res.map_err(|e| scrub_ai_error(e, &k)),
                    None => res,
                }
            }
            other => Err(AiError::Router(format!(
                "unsupported route provider '{other}'"
            ))),
        }
    }
    fn resolved_route_health_key(&self, route: &ProviderRouteEntry) -> (String, String) {
        if route
            .managed_account
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || CliAgentKind::from_provider_name(&route.provider).is_none()
        {
            return route_health_key(route);
        }
        let accounts = self.home.load_accounts_file().ok();
        route_health_key_with_accounts(route, accounts.as_ref())
    }
}

pub(crate) fn route_health_key_with_accounts(
    route: &ProviderRouteEntry,
    accounts: Option<&ManagedAccountsFile>,
) -> (String, String) {
    let explicit = route
        .managed_account
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let resolved_acct = if let Some(acct) = explicit {
        Some(acct)
    } else if let Some(kind) = CliAgentKind::from_provider_name(&route.provider) {
        accounts.and_then(|file| {
            file.accounts
                .iter()
                .find(|a| a.agent == kind && a.active)
                .map(|a| a.id.as_str())
                .or(Some("system"))
        })
    } else {
        None
    };
    let model_key = match resolved_acct {
        Some(acct) => format!("{}@{acct}", route.model),
        None => route.model.clone(),
    };
    (route.provider.clone(), model_key)
}

pub(crate) fn route_health_key(route: &ProviderRouteEntry) -> (String, String) {
    route_health_key_with_accounts(route, None)
}

fn is_local_route(route: &ProviderRouteEntry) -> bool {
    jeo_bot_types::is_local_api_provider(&route.provider)
        || (route.profiles.contains(&RouterProfile::Local)
            && route.provider != "anthropic"
            && route.provider != "openai"
            && route.provider != "gemini"
            && route.provider != "openrouter")
}

fn profile_match_rank(route: &ProviderRouteEntry, profile: RouterProfile) -> u8 {
    if profile == RouterProfile::Default {
        return 0;
    }
    if route.profiles.contains(&profile) {
        0
    } else if route.profiles.is_empty() {
        1
    } else {
        2
    }
}

fn task_affinity_rank(route: &ProviderRouteEntry, task: TaskKind) -> u8 {
    match task {
        TaskKind::Fast => match route.cost_tier {
            CostTier::Free => 0,
            CostTier::Low => 1,
            CostTier::Medium => 2,
            CostTier::High => 3,
        },
        TaskKind::Coding => match route.provider.as_str() {
            "agy-cli" | "claude-cli" | "codex-cli" | "jeo-cli" | "gemini-cli" | "opencode-cli"
            | "pi-cli" | "kimi-cli" | "anthropic" => 0,
            "openai" | "openrouter" => 1,
            "gemini" | "vllm" => 2,
            "ollama" | "llama-cpp" => 3,
            _ => 4,
        },
        TaskKind::Reasoning => match route.provider.as_str() {
            "agy-cli" | "anthropic" | "claude-cli" | "codex-cli" | "jeo-cli" => 0,
            "gemini" | "gemini-cli" | "openai" | "openrouter" => 1,
            "ollama" | "llama-cpp" | "vllm" => 2,
            _ => 3,
        },
        TaskKind::Balanced => 0,
    }
}

fn ranking_key(
    route: &ProviderRouteEntry,
    strategy: RoutingStrategy,
    profile: RouterProfile,
    task: TaskKind,
    prof_rank: u8,
) -> (u8, u8, u8, u32, String, String) {
    if profile == RouterProfile::Cheap {
        return (
            prof_rank,
            route.cost_tier as u8,
            0,
            route.priority,
            route.provider.clone(),
            route.model.clone(),
        );
    }
    match strategy {
        RoutingStrategy::Priority => (
            0,
            prof_rank,
            0,
            route.priority,
            route.provider.clone(),
            route.model.clone(),
        ),
        RoutingStrategy::Cost => (
            0,
            route.cost_tier as u8,
            prof_rank,
            route.priority,
            route.provider.clone(),
            route.model.clone(),
        ),
        RoutingStrategy::LocalFirst => {
            let local_rank = if is_local_route(route) { 0 } else { 1 };
            (
                local_rank,
                prof_rank,
                route.cost_tier as u8,
                route.priority,
                route.provider.clone(),
                route.model.clone(),
            )
        }
        RoutingStrategy::TaskAuto => {
            let aff = task_affinity_rank(route, task);
            (
                prof_rank,
                aff,
                route.cost_tier as u8,
                route.priority,
                route.provider.clone(),
                route.model.clone(),
            )
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureAction {
    FailoverRecordHealth,
    BadRequestCheckContext,
    StopNoRetry,
}

fn is_write_capable_cli_route(route: &ProviderRouteEntry, profile: RouterProfile) -> bool {
    CliAgentKind::from_provider_name(&route.provider).is_some()
        && (profile == RouterProfile::Coding
            || route.role == Some(jeo_bot_types::AgentRole::Coding)
            || route.provider == "opencode-cli")
}

fn classify_failure_for_route(
    err: &AiError,
    route: &ProviderRouteEntry,
    profile: RouterProfile,
) -> FailureAction {
    if is_write_capable_cli_route(route, profile)
        && matches!(err, AiError::Timeout { .. } | AiError::BadResponse { .. })
    {
        return FailureAction::StopNoRetry;
    }
    classify_failure(err)
}

/// The router config without the routes this request's origin may not reach, and those
/// routes. Fails when no enabled route is left because of that.
fn split_off_routes_with_tools<'c>(
    req: &ChatRequest,
    cfg: &'c RouterConfig,
) -> Result<(Cow<'c, RouterConfig>, Vec<ProviderRouteEntry>), AiError> {
    let (allowed, refused): (Vec<_>, Vec<_>) = cfg
        .routes
        .iter()
        .cloned()
        .partition(|r| chat_provider_allowed(req.origin, &r.provider));
    if refused.is_empty() {
        return Ok((Cow::Borrowed(cfg), refused));
    }
    if !allowed.iter().any(|r| r.enabled) {
        if let Some(agent) = refused
            .iter()
            .filter(|r| r.enabled)
            .find_map(|r| CliAgentKind::from_provider_name(&r.provider))
        {
            ensure_chat_provider_allowed(req, agent.provider_name())?;
        }
    }
    let allowed_cfg = RouterConfig {
        routes: allowed,
        ..cfg.clone()
    };
    Ok((Cow::Owned(allowed_cfg), refused))
}

fn classify_failure(err: &AiError) -> FailureAction {
    match err {
        AiError::HttpStatus {
            status,
            message,
            context_overflow,
            ..
        } => match *status {
            401 | 402 | 403 | 404 | 408 | 429 | 500..=599 => FailureAction::FailoverRecordHealth,
            400 | 413 | 422 => {
                if *status == 413 || *context_overflow || is_context_overflow_raw(message) {
                    FailureAction::BadRequestCheckContext
                } else {
                    FailureAction::StopNoRetry
                }
            }
            _ => FailureAction::StopNoRetry,
        },
        AiError::Timeout { .. } | AiError::Http { .. } | AiError::BadResponse { .. } => {
            FailureAction::FailoverRecordHealth
        }
        AiError::Cli {
            message, retryable, ..
        } => {
            if *retryable || is_retryable_cli_error_raw(message) {
                FailureAction::FailoverRecordHealth
            } else {
                FailureAction::StopNoRetry
            }
        }
        AiError::MissingApiKey(_, _)
        | AiError::NotInstalled { .. }
        | AiError::NotAuthenticated { .. } => FailureAction::FailoverRecordHealth,
        AiError::NoProviderConfigured(_)
        | AiError::NotRouted(_)
        | AiError::Router(_)
        | AiError::Cancelled { .. }
        | AiError::ToollessChatRequired { .. } => FailureAction::StopNoRetry,
    }
}

/// The login of a coding CLI has expired or was never there.
pub const CLI_LOGIN: &str = "cli_login";
/// The plan behind the login of a coding CLI is used up for now.
pub const CLI_LIMIT: &str = "cli_limit";

/// `failure_code` for the error of a coding CLI. Its words are all there is to tell an
/// expired login or a used-up plan from trouble with the service.
pub fn cli_failure_code(message: &str, retryable: bool) -> &'static str {
    let lower = message
        .replace(['\u{2019}', '\u{2018}'], "'")
        .to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    // First, because a used-up plan is often reported as "unauthorized". A rate limit is over
    // in a moment.
    let used_up = says(&[
        "hit your limit",
        "session limit",
        "usage limit",
        "spend limit",
        "limit reached",
        "5-hour limit",
        "usage credits",
        "credit balance",
        "quota exceeded",
        "exceeded your current quota",
        "insufficient_quota",
    ]);
    if used_up && !says(&["rate limit", "rate_limit"]) {
        return CLI_LIMIT;
    }
    if is_cli_auth_error_raw(message)
        || says(&[
            "/login",
            "log in",
            "login required",
            "sign in",
            "invalid api key",
            "no credential for",
        ])
    {
        return CLI_LOGIN;
    }
    if says(&[
        "timed out",
        "request timeout",
        "deadline exceeded",
        "execution timed out",
    ]) {
        return "timeout";
    }
    if retryable {
        "cli_retryable"
    } else {
        "cli_error"
    }
}

/// Short, stable name of an error, for logs and for the choice of what to try next.
pub fn failure_code(err: &AiError) -> String {
    match err {
        AiError::HttpStatus { status, .. } => format!("http_{status}"),
        AiError::Timeout { .. } => "timeout".to_string(),
        AiError::Http { .. } => "transport_error".to_string(),
        AiError::Cli { .. } => "cli_error".to_string(),
        AiError::NotInstalled { .. } => "not_installed".to_string(),
        AiError::NotAuthenticated { .. } => "not_authenticated".to_string(),
        AiError::MissingApiKey(_, _) => "missing_api_key".to_string(),
        AiError::NoProviderConfigured(_) => "no_provider".to_string(),
        AiError::NotRouted(_) => "not_routed".to_string(),
        AiError::BadResponse { .. } => "bad_response".to_string(),
        AiError::Router(_) => "router_error".to_string(),
        AiError::Cancelled { .. } => "cancelled".to_string(),
        AiError::ToollessChatRequired { .. } => "toolless_chat_required".to_string(),
    }
}

fn scrub_ai_error(err: AiError, key: &str) -> AiError {
    match err {
        AiError::Http { provider, message } => AiError::Http {
            provider,
            message: redact_secrets(&scrub_key(&message, key)).text,
        },
        AiError::HttpStatus {
            provider,
            status,
            message,
            context_overflow,
        } => AiError::HttpStatus {
            provider,
            status,
            message: redact_secrets(&scrub_key(&message, key)).text,
            context_overflow,
        },
        AiError::BadResponse { provider, message } => AiError::BadResponse {
            provider,
            message: redact_secrets(&scrub_key(&message, key)).text,
        },
        AiError::Cli {
            provider,
            message,
            retryable,
        } => AiError::Cli {
            provider,
            message: redact_secrets(&scrub_key(&message, key)).text,
            retryable,
        },
        AiError::Router(msg) => AiError::Router(redact_secrets(&scrub_key(&msg, key)).text),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    fn read_http_request(stream: &mut std::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            match stream.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if buf.len() >= end + content_len {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&buf).to_string()
    }

    fn spawn_mock_http(
        responses: Vec<(u16, &'static str, String)>,
    ) -> (String, Arc<Mutex<usize>>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(Mutex::new(0usize));
        let count_c = Arc::clone(&count);
        let handle = thread::spawn(move || {
            for (status, reason, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                read_http_request(&mut stream);
                *count_c.lock().unwrap() += 1;
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
        });
        (format!("http://{addr}"), count, handle)
    }

    fn make_temp_home(prefix: &str) -> (std::path::PathBuf, BotHome) {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-router-test-{prefix}-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        (dir, home)
    }

    fn openai_ok(text: &str) -> String {
        serde_json::json!({
            "choices": [{ "message": { "content": text } }]
        })
        .to_string()
    }

    fn make_route(
        provider: &str,
        model: &str,
        base_url: Option<String>,
        priority: u32,
        cost_tier: CostTier,
        max_context_tokens: u32,
    ) -> ProviderRouteEntry {
        ProviderRouteEntry {
            provider: provider.into(),
            model: model.into(),
            api_key_env: match provider {
                "openai" => Some("OPENAI_API_KEY".into()),
                "anthropic" => Some("ANTHROPIC_API_KEY".into()),
                "gemini" => Some("GEMINI_API_KEY".into()),
                "openrouter" => Some("OPENROUTER_API_KEY".into()),
                _ => None,
            },
            base_url,
            cost_tier,
            max_context_tokens,
            priority,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![RouterProfile::Default],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        }
    }

    #[test]
    fn strategy_ordering_priority_cost_local_first_and_dry_run_non_mutating() {
        let (dir, home) = make_temp_home("order");
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-openai-key".into());
        env.insert("ANTHROPIC_API_KEY".into(), "test-anthropic-key".into());

        let routes = vec![
            make_route(
                "anthropic",
                "claude-sonnet-4-20250514",
                None,
                10,
                CostTier::High,
                200_000,
            ),
            make_route("openai", "gpt-4o-mini", None, 20, CostTier::Low, 128_000),
            make_route(
                "ollama",
                "llama3.2",
                Some("http://127.0.0.1:11434".into()),
                30,
                CostTier::Free,
                32_768,
            ),
        ];

        let router = SmartRouterProvider::new(home.clone())
            .with_test_env(env)
            .with_test_probes(Some(false), Some(true));

        let cfg_prio = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: routes.clone(),
            ..Default::default()
        };
        let (d_prio, _) = router
            .plan_routes(&cfg_prio, "hello", None, true, None)
            .unwrap();
        assert_eq!(d_prio.selected_provider.as_deref(), Some("anthropic"));

        let cfg_cost = RouterConfig {
            strategy: RoutingStrategy::Cost,
            routes: routes.clone(),
            ..Default::default()
        };
        let (d_cost, _) = router
            .plan_routes(&cfg_cost, "hello", None, true, None)
            .unwrap();
        assert_eq!(d_cost.selected_provider.as_deref(), Some("ollama"));

        let cfg_local = RouterConfig {
            strategy: RoutingStrategy::LocalFirst,
            routes: routes.clone(),
            ..Default::default()
        };
        let (d_local, _) = router
            .plan_routes(&cfg_local, "hello", None, true, None)
            .unwrap();
        assert_eq!(d_local.selected_provider.as_deref(), Some("ollama"));

        // Local profile excludes cloud providers completely
        let (d_only_local, exec_local) = router
            .plan_routes(&cfg_prio, "hello", Some(RouterProfile::Local), true, None)
            .unwrap();
        assert_eq!(d_only_local.selected_provider.as_deref(), Some("ollama"));
        assert_eq!(exec_local.len(), 1);

        // Non-mutating dry-run leaves router_health and router_audit completely empty
        let (resp, _) = router
            .complete_with_config(
                &cfg_prio,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "ping".into(),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(resp.dry_run);
        assert!(resp.router_trace.is_some());
        let db = home.open_db().unwrap();
        assert!(db.list_router_health().unwrap().is_empty());
        assert!(db.list_router_audit(10).unwrap().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_default_of_the_owner_is_asked_first_whatever_the_strategy_prefers() {
        let (dir, home) = make_temp_home("chosen");
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-openai-key".into());
        env.insert("ANTHROPIC_API_KEY".into(), "test-anthropic-key".into());
        let router = SmartRouterProvider::new(home)
            .with_test_env(env)
            .with_test_probes(Some(false), Some(true));
        let first = |strategy, openai, profile, prompt: &str| {
            let sonnet = "claude-sonnet-4-20250514";
            let ollama = Some("http://127.0.0.1:11434".into());
            let cfg = RouterConfig {
                strategy,
                routes: vec![
                    make_route("anthropic", sonnet, None, 10, CostTier::Medium, 200_000),
                    make_route("openai", "gpt-5", None, openai, CostTier::High, 128_000),
                    make_route("ollama", "llama3.2", ollama, 30, CostTier::Free, 32_768),
                ],
                ..Default::default()
            };
            let (d, _) = router
                .plan_routes(&cfg, prompt, profile, true, None)
                .unwrap();
            d.selected_provider.unwrap()
        };
        for strategy in [
            RoutingStrategy::TaskAuto,
            RoutingStrategy::Priority,
            RoutingStrategy::Cost,
            RoutingStrategy::LocalFirst,
        ] {
            for prompt in ["hi", "Refactor this Rust function and fix the bug"] {
                assert_eq!(first(strategy, 1, None, prompt), "openai", "{strategy:?}");
                assert_ne!(first(strategy, 40, None, prompt), "openai", "{strategy:?}");
            }
            // Somebody who asks for the cheapest gets the cheapest.
            let cheap = Some(RouterProfile::Cheap);
            assert_eq!(first(strategy, 1, cheap, "hi"), "ollama", "{strategy:?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fallback_chain_handles_429_503_500_401_and_respects_max_hops() {
        let (dir, home) = make_temp_home("fb");
        let (u1, c1, h1) = spawn_mock_http(vec![(
            429,
            "Too Many Requests",
            r#"{"error":"rate"}"#.into(),
        )]);
        let (u2, c2, h2) = spawn_mock_http(vec![(
            503,
            "Service Unavailable",
            r#"{"error":"down"}"#.into(),
        )]);
        let (u3, c3, h3) = spawn_mock_http(vec![(
            500,
            "Internal Server Error",
            r#"{"error":"boom"}"#.into(),
        )]);
        let (u4, c4, h4) = spawn_mock_http(vec![(
            401,
            "Unauthorized",
            r#"{"error":"bad key sk-ant-SECRET1234567890"}"#.into(),
        )]);
        let (u5, c5, h5) = spawn_mock_http(vec![(200, "OK", openai_ok("recovered-on-5"))]);
        let (u6, c6, _h6) = spawn_mock_http(vec![(200, "OK", openai_ok("never-called"))]);

        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key-openai".into());

        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            max_fallback_hops: 5,
            routes: vec![
                make_route("openai", "m1", Some(u1), 1, CostTier::Low, 128_000),
                make_route("openai", "m2", Some(u2), 2, CostTier::Low, 128_000),
                make_route("openai", "m3", Some(u3), 3, CostTier::Low, 128_000),
                make_route("openai", "m4", Some(u4), 4, CostTier::Low, 128_000),
                make_route("openai", "m5", Some(u5), 5, CostTier::Low, 128_000),
                make_route("openai", "m6", Some(u6), 6, CostTier::Low, 128_000),
            ],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env);
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "test fallback".into(),
                    timeout_secs: Some(10),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.text, "recovered-on-5");
        let trace = resp.router_trace.unwrap();
        assert_eq!(trace.selected_model, "m5");
        assert_eq!(trace.fallback_attempts, 4);
        assert!(trace.fallback_used);
        assert!(!format!("{trace:?}").contains("SECRET1234567890"));
        assert_eq!(*c1.lock().unwrap(), 1);
        assert_eq!(*c2.lock().unwrap(), 1);
        assert_eq!(*c3.lock().unwrap(), 1);
        assert_eq!(*c4.lock().unwrap(), 1);
        assert_eq!(*c5.lock().unwrap(), 1);
        assert_eq!(*c6.lock().unwrap(), 0);

        for h in [h1, h2, h3, h4, h5] {
            let _ = h.join();
        }

        // Verify MAX_ROUTER_FALLBACK_HOPS = 5 stops even if 6 routes fail
        let mut servers = Vec::new();
        let mut routes_fail = Vec::new();
        for i in 1..=6u32 {
            let (u, c, _h) =
                spawn_mock_http(vec![(502, "Bad Gateway", r#"{"error":"gw"}"#.into())]);
            routes_fail.push(make_route(
                "openai",
                &format!("f{i}"),
                Some(u),
                i,
                CostTier::Low,
                128_000,
            ));
            servers.push(c);
        }
        let cfg_fail = RouterConfig {
            strategy: RoutingStrategy::Priority,
            max_fallback_hops: 5,
            routes: routes_fail,
            ..Default::default()
        };
        let err = router
            .complete_with_config(
                &cfg_fail,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "all fail".into(),
                    timeout_secs: Some(10),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(matches!(err, AiError::HttpStatus { status: 502, .. }));
        let total_hits: usize = servers.iter().map(|c| *c.lock().unwrap()).sum();
        assert_eq!(total_hits, 5);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_request_400_no_retry_vs_context_overflow_fallback() {
        let (dir, home) = make_temp_home("400");
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());
        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env);

        // Deterministic 400 (non-context) must NOT retry next route
        let (u1, c1, h1) = spawn_mock_http(vec![(
            400,
            "Bad Request",
            r#"{"error":"invalid temperature"}"#.into(),
        )]);
        let (u2, c2, _h2) = spawn_mock_http(vec![(200, "OK", openai_ok("should-not-hit"))]);
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![
                make_route("openai", "small", Some(u1), 1, CostTier::Low, 32_000),
                make_route("openai", "large", Some(u2), 2, CostTier::Medium, 200_000),
            ],
            ..Default::default()
        };
        let err = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            matches!(err, AiError::HttpStatus { status: 400, .. }),
            "unexpected error: {err}"
        );
        assert_eq!(*c1.lock().unwrap(), 1);
        assert_eq!(*c2.lock().unwrap(), 0);
        let _ = h1.join();

        // 400 context overflow MUST jump to higher-context route
        let (u3, c3, h3) = spawn_mock_http(vec![(
            400,
            "Bad Request",
            r#"{"error":"maximum context length exceeded: too many tokens"}"#.into(),
        )]);
        let (u4, c4, _h4) = spawn_mock_http(vec![(400, "Bad Request", "unused".into())]);
        let (u5, c5, h5) = spawn_mock_http(vec![(200, "OK", openai_ok("big-ctx-ok"))]);
        let cfg_ctx = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![
                make_route("openai", "ctx-32k", Some(u3), 1, CostTier::Low, 32_000),
                make_route("openai", "ctx-16k", Some(u4), 2, CostTier::Low, 16_000),
                make_route("openai", "ctx-200k", Some(u5), 3, CostTier::Medium, 200_000),
            ],
            ..Default::default()
        };
        let (resp, _) = router
            .complete_with_config(
                &cfg_ctx,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "huge prompt".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.text, "big-ctx-ok");
        assert_eq!(*c3.lock().unwrap(), 1);
        assert_eq!(*c4.lock().unwrap(), 0);
        assert_eq!(*c5.lock().unwrap(), 1);
        let _ = h3.join();
        let _ = h5.join();

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn circuit_breaker_skips_cooling_route_and_falls_back_when_all_cooling() {
        let (dir, home) = make_temp_home("cb");
        let db = home.open_db().unwrap();
        for _ in 0..3 {
            db.record_router_failure("openai", "r1", "http_503", 50, 120, false)
                .unwrap();
        }
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());
        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env);

        let routes = vec![
            make_route("openai", "r1", None, 1, CostTier::Low, 128_000),
            make_route("openai", "r2", None, 2, CostTier::Low, 128_000),
        ];
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: routes.clone(),
            ..Default::default()
        };

        // r1 is cooling down -> r2 is selected first
        let (decision, exec) = router
            .plan_routes(&cfg, "hello", None, false, None)
            .unwrap();
        assert_eq!(decision.selected_model.as_deref(), Some("r2"));
        assert_eq!(exec.len(), 1);

        // Put r2 into shorter cooldown (15s) than r1 (120s) -> earliest-expiring r2 chosen
        for _ in 0..3 {
            db.record_router_failure("openai", "r2", "http_429", 50, 15, false)
                .unwrap();
        }
        let (decision_all, exec_all) = router
            .plan_routes(&cfg, "hello", None, false, None)
            .unwrap();
        assert_eq!(decision_all.selected_model.as_deref(), Some("r2"));
        assert_eq!(exec_all[0].model, "r2");
        assert!(decision_all.reason.contains("earliest-expiring"));

        let _ = fs::remove_dir_all(&dir);
    }

    fn spawn_delayed_mock_http(delay: Duration, body: String) -> (String, Arc<Mutex<usize>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(Mutex::new(0usize));
        let count_c = Arc::clone(&count);
        thread::spawn(move || {
            for incoming in listener.incoming().take(1) {
                let Ok(mut stream) = incoming else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                read_http_request(&mut stream);
                *count_c.lock().unwrap() += 1;
                if !delay.is_zero() {
                    thread::sleep(delay);
                }
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
        });
        (format!("http://{addr}"), count)
    }

    #[test]
    fn hung_http_primary_reserves_budget_for_instant_fallback_on_first_call() {
        let (dir, home) = make_temp_home("hung-http");
        let (u_hung, c_hung) = spawn_delayed_mock_http(Duration::from_secs(10), openai_ok("late"));
        let (u_ok, c_ok, h_ok) = spawn_mock_http(vec![(200, "OK", openai_ok("fallback-fast"))]);
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![
                make_route("openai", "hung", Some(u_hung), 1, CostTier::Low, 128_000),
                make_route("openai", "fast", Some(u_ok), 2, CostTier::Low, 128_000),
            ],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home)
            .with_test_loopback(true)
            .with_test_env(env);
        let start = Instant::now();
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(6),
                    ..Default::default()
                },
            )
            .unwrap();
        let elapsed = start.elapsed();
        assert_eq!(resp.text, "fallback-fast");
        let trace = resp.router_trace.unwrap();
        assert_eq!(trace.fallback_attempts, 1);
        assert!(trace.fallback_used);
        assert_eq!(*c_hung.lock().unwrap(), 1);
        assert_eq!(*c_ok.lock().unwrap(), 1);
        assert!(elapsed < Duration::from_millis(5500), "elapsed={elapsed:?}");
        let _ = h_ok.join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn hung_claude_cli_primary_reserves_budget_for_two_second_fallback() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, home) = make_temp_home("hung-cli");
        let shim = dir.join("claude-hung");
        fs::write(&shim, "#!/bin/sh\nexec sleep 10\n").unwrap();
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();

        let (u_slow_ok, c_ok) =
            spawn_delayed_mock_http(Duration::from_secs(2), openai_ok("fallback-2s"));
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![
                make_route("claude-cli", "sonnet", None, 1, CostTier::Free, 200_000),
                make_route(
                    "openai",
                    "backup-2s",
                    Some(u_slow_ok),
                    2,
                    CostTier::Low,
                    128_000,
                ),
            ],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home)
            .with_claude_bin(shim.to_string_lossy())
            .with_test_loopback(true)
            .with_test_env(env)
            .with_test_probes(Some(true), Some(false));
        let start = Instant::now();
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(8),
                    ..Default::default()
                },
            )
            .unwrap();
        let elapsed = start.elapsed();
        assert_eq!(resp.text, "fallback-2s");
        let trace = resp.router_trace.unwrap();
        assert_eq!(trace.fallback_attempts, 1);
        assert!(trace.fallback_used);
        assert_eq!(*c_ok.lock().unwrap(), 1);
        assert!(elapsed < Duration::from_millis(7500), "elapsed={elapsed:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn timeout_resolution_defaults_to_120s_with_config_env_and_req_precedence() {
        assert_eq!(DEFAULT_ROUTER_TIMEOUT_SECS, 120);
        assert_eq!(resolve_router_timeout_secs(None, None, None), 120);
        assert_eq!(resolve_router_timeout_secs(Some(90), None, None), 90);
        assert_eq!(
            resolve_router_timeout_secs(Some(90), Some("150"), None),
            150
        );
        assert_eq!(
            resolve_router_timeout_secs(Some(90), Some("150"), Some(45)),
            45
        );
        assert_eq!(resolve_router_timeout_secs(None, Some("9999"), None), 600);
        assert_eq!(resolve_router_timeout_secs(None, Some("0"), None), 120);
    }

    #[test]
    fn classify_failure_covers_all_cli_limit_api_errors_and_http_402_404() {
        for msg in [
            "You've hit your limit · resets 3pm",
            "You\u{2019}ve hit your limit · resets 3pm",
            "You've hit your session limit",
            "You've hit your usage limit",
            "You've hit your monthly spend limit",
            "You're out of usage credits",
            "Weekly limit reached",
            "Claude AI usage limit reached",
            "5-hour limit reached",
            "Credit balance is too low",
            "Credit balance too low",
            "API Error: 500 Internal server error",
            "API Error: 502 Bad Gateway",
            "API Error: 503 Service Unavailable",
            "API Error: 504 Gateway Timeout",
            "API Error: 529 Overloaded",
            "API Error: Connection error.",
            "quota exceeded",
            "insufficient_quota",
            "overloaded",
            "ECONNREFUSED",
            "ECONNRESET",
            "ETIMEDOUT",
            "fetch failed",
        ] {
            assert_eq!(
                classify_failure(&AiError::Cli {
                    provider: "claude-cli",
                    message: msg.to_string(),
                    retryable: false,
                }),
                FailureAction::FailoverRecordHealth,
                "expected failover for CLI error: {msg}"
            );
        }

        for status in [401, 402, 403, 404, 408, 429, 500, 502, 503, 504, 529] {
            assert_eq!(
                classify_failure(&AiError::HttpStatus {
                    provider: "openai",
                    status,
                    message: "err".into(),
                    context_overflow: false,
                }),
                FailureAction::FailoverRecordHealth,
                "expected failover for HTTP {status}"
            );
        }
        assert_eq!(
            classify_failure(&AiError::HttpStatus {
                provider: "openai",
                status: 400,
                message: "invalid temperature".into(),
                context_overflow: false,
            }),
            FailureAction::StopNoRetry
        );
        assert_eq!(
            classify_failure(&AiError::HttpStatus {
                provider: "openai",
                status: 400,
                message: "[redacted]".into(),
                context_overflow: true,
            }),
            FailureAction::BadRequestCheckContext
        );
    }

    #[cfg(unix)]
    #[test]
    fn cli_pre_redaction_classification_and_http_402_404_failover() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, home) = make_temp_home("cli-l2");
        let secret = "sk-ant-api03-DUMMYSECRET987654321";

        for (label, err_line) in [
            ("limit", "You've hit your limit · resets 3pm"),
            ("session-limit", "You've hit your session limit"),
            ("usage-limit", "You've hit your usage limit"),
            ("spend-limit", "You've hit your monthly spend limit"),
            ("out-of-credits", "You're out of usage credits"),
            ("weekly-limit", "Weekly limit reached"),
            ("credit", "Credit balance is too low"),
            (
                "redacted-rate-limit",
                "Rate limit exceeded for key sk-ant-api03-DUMMYSECRET987654321",
            ),
        ] {
            if let Ok(db) = home.open_db() {
                let _ = db.reset_router_health(None);
            }
            let shim = dir.join(format!("claude-{label}"));
            let script = format!(
                "#!/bin/sh\ncat >/dev/null\ncat <<'EOF'\n{{\"is_error\":true,\"result\":\"{}\"}}\nEOF\nexit 1\n",
                err_line
            );
            fs::write(&shim, script).unwrap();
            fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();

            let (u_ok, c_ok, h_ok) = spawn_mock_http(vec![(200, "OK", openai_ok(label))]);
            let mut env = BTreeMap::new();
            env.insert("OPENAI_API_KEY".into(), "test-key".into());
            let cfg = RouterConfig {
                strategy: RoutingStrategy::Priority,
                routes: vec![
                    make_route("claude-cli", "sonnet", None, 1, CostTier::Free, 200_000),
                    make_route("openai", "backup", Some(u_ok), 2, CostTier::Low, 128_000),
                ],
                ..Default::default()
            };
            let router = SmartRouterProvider::new(home.clone())
                .with_claude_bin(shim.to_string_lossy())
                .with_test_loopback(true)
                .with_test_env(env)
                .with_test_probes(Some(true), Some(false));
            let (resp, _) = router
                .complete_with_config(
                    &cfg,
                    &ChatRequest {
                        bot_slug: "sec".into(),
                        user_prompt: "ping".into(),
                        timeout_secs: Some(5),
                        ..Default::default()
                    },
                )
                .unwrap();
            assert_eq!(resp.text, label);
            let trace = resp.router_trace.unwrap();
            assert_eq!(trace.fallback_attempts, 1, "label={label}");
            assert!(!format!("{trace:?}").contains(secret));
            assert_eq!(*c_ok.lock().unwrap(), 1);
            let _ = h_ok.join();
        }

        // Verify HTTP 402 and 404 fail over to backup (L3)
        let (u402, c402, h402) = spawn_mock_http(vec![(
            402,
            "Payment Required",
            r#"{"error":"no credit"}"#.into(),
        )]);
        let (u404, c404, h404) = spawn_mock_http(vec![(
            404,
            "Not Found",
            r#"{"error":"model retired"}"#.into(),
        )]);
        let (u_ok, c_ok, h_ok) = spawn_mock_http(vec![(200, "OK", openai_ok("after-402-404"))]);
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());
        let cfg_http = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![
                make_route("openai", "m402", Some(u402), 1, CostTier::Low, 128_000),
                make_route("openai", "m404", Some(u404), 2, CostTier::Low, 128_000),
                make_route("openai", "mok", Some(u_ok), 3, CostTier::Low, 128_000),
            ],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env);
        let (resp, _) = router
            .complete_with_config(
                &cfg_http,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.text, "after-402-404");
        assert_eq!(*c402.lock().unwrap(), 1);
        assert_eq!(*c404.lock().unwrap(), 1);
        assert_eq!(*c_ok.lock().unwrap(), 1);
        for h in [h402, h404, h_ok] {
            let _ = h.join();
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ollama_route_honors_ollama_host_and_rejects_ssrf() {
        assert_eq!(default_ollama_base_url_from_env(None), None);
        assert_eq!(
            default_ollama_base_url_from_env(Some("http://127.0.0.1:22434")),
            Some("http://127.0.0.1:22434".to_string())
        );
        assert_eq!(
            default_ollama_base_url_from_env(Some("http://169.254.169.254/latest/meta-data/")),
            None
        );

        let (dir, home) = make_temp_home("ollama-host");
        let (u_ollama, c_ollama, h_ollama) =
            spawn_mock_http(vec![(200, "OK", openai_ok("custom-ollama-ok"))]);
        let mut env = BTreeMap::new();
        env.insert("OLLAMA_HOST".into(), u_ollama);
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![make_route(
                "ollama",
                "llama3.2",
                None,
                1,
                CostTier::Free,
                32_768,
            )],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home)
            .with_test_loopback(true)
            .with_test_env(env)
            .with_test_probes(Some(false), Some(true));
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "ping".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.text, "custom-ollama-ok");
        assert_eq!(*c_ollama.lock().unwrap(), 1);
        let _ = h_ollama.join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn explicit_route_respects_disabled_cooldown_and_records_health_audit() {
        let (dir, home) = make_temp_home("explicit-l8");
        let (u_ok, c_ok, h_ok) = spawn_mock_http(vec![(200, "OK", openai_ok("exp-ok"))]);
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());
        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env);
        let req = ChatRequest {
            bot_slug: "proxy".into(),
            user_prompt: "hi".into(),
            timeout_secs: Some(5),
            ..Default::default()
        };

        let mut disabled = make_route(
            "openai",
            "d1",
            Some(u_ok.clone()),
            1,
            CostTier::Low,
            128_000,
        );
        disabled.enabled = false;
        let err_dis = router.complete_explicit_route(&disabled, &req).unwrap_err();
        assert!(err_dis.to_string().contains("disabled"));
        assert_eq!(*c_ok.lock().unwrap(), 0);

        let route = make_route("openai", "e1", Some(u_ok), 1, CostTier::Low, 128_000);
        let resp = router.complete_explicit_route(&route, &req).unwrap();
        assert_eq!(resp.text, "exp-ok");
        let db = home.open_db().unwrap();
        let health = db.list_router_health().unwrap();
        assert_eq!(health.len(), 1);
        assert_eq!(health[0].provider, "openai");
        assert_eq!(health[0].model, "e1");
        assert_eq!(health[0].total_requests, 1);
        assert_eq!(db.list_router_audit(10).unwrap().len(), 1);

        // Trip cooldown and verify explicit route is refused without calling upstream
        for _ in 0..3 {
            db.record_router_failure("openai", "e1", "http_503", 10, 120, false)
                .unwrap();
        }
        let err_cd = router.complete_explicit_route(&route, &req).unwrap_err();
        assert!(err_cd.to_string().contains("cooldown"));
        assert_eq!(*c_ok.lock().unwrap(), 1);
        let _ = h_ok.join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn router_ignores_legacy_saved_model_in_chat_request() {
        let (dir, home) = make_temp_home("n1-legacy-model");
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![make_route(
                "mock",
                "mock-offline-v1",
                None,
                1,
                CostTier::Free,
                128_000,
            )],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home);
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hi".into(),
                    model: Some("opus".into()),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.provider, ProviderKind::Mock);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_auto_thinking_maps_profiles_and_task_kinds() {
        assert_eq!(
            resolve_auto_thinking(RouterProfile::Cheap, TaskKind::Coding),
            ThinkingLevel::Low
        );
        assert_eq!(
            resolve_auto_thinking(RouterProfile::Cheap, TaskKind::Reasoning),
            ThinkingLevel::Low
        );
        assert_eq!(
            resolve_auto_thinking(RouterProfile::Fast, TaskKind::Fast),
            ThinkingLevel::Low
        );
        assert_eq!(
            resolve_auto_thinking(RouterProfile::Default, TaskKind::Fast),
            ThinkingLevel::Low
        );
        assert_eq!(
            resolve_auto_thinking(RouterProfile::Default, TaskKind::Balanced),
            ThinkingLevel::Medium
        );
        assert_eq!(
            resolve_auto_thinking(RouterProfile::Coding, TaskKind::Coding),
            ThinkingLevel::High
        );
        assert_eq!(
            resolve_auto_thinking(RouterProfile::Reasoning, TaskKind::Reasoning),
            ThinkingLevel::High
        );
    }

    #[test]
    fn router_emits_route_selected_fallback_and_preserves_provider_clamp() {
        let (dir, home) = make_temp_home("progress-signals");
        let (u_fail, _c1, h1) = spawn_mock_http(vec![(
            429,
            "Too Many Requests",
            r#"{"error":"rate limit for sk-ant-SECRET999999999999"}"#.into(),
        )]);
        let (u_ok, _c2, h2) = spawn_mock_http(vec![(200, "OK", openai_ok("clamped-ok"))]);
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![
                make_route("openai", "m-fail", Some(u_fail), 1, CostTier::Low, 128_000),
                make_route("openai", "o3-mini", Some(u_ok), 2, CostTier::Low, 128_000),
            ],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home)
            .with_test_loopback(true)
            .with_test_env(env);
        let (tx, rx) = std::sync::mpsc::channel();
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "prove this theorem".into(),
                    thinking: Some(ThinkingLevel::Max),
                    progress_tx: Some(tx),
                    timeout_secs: Some(10),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.text, "clamped-ok");
        assert_eq!(resp.thinking_level, Some(ThinkingLevel::High));
        assert_eq!(
            resp.thinking_note.as_deref(),
            Some("clamped thinking max -> high for openai")
        );
        let trace = resp.router_trace.unwrap();
        assert_eq!(trace.effective_thinking, Some(ThinkingLevel::High));

        let signals: Vec<TaskProgressSignal> = rx.try_iter().collect();
        assert!(signals.iter().any(|s| matches!(
            s,
            TaskProgressSignal::RouteSelected {
                provider,
                model,
                effective_thinking: ThinkingLevel::Max,
                ..
            } if provider == "openai" && model == "m-fail"
        )));
        assert!(signals.iter().any(|s| matches!(
            s,
            TaskProgressSignal::Fallback {
                from_model,
                to_model,
                hop: 1,
                reason,
                ..
            } if from_model == "m-fail"
                && to_model == "o3-mini"
                && !reason.contains("SECRET999999999999")
        )));
        assert!(signals.iter().any(|s| matches!(
            s,
            TaskProgressSignal::RouteSelected {
                model,
                effective_thinking: ThinkingLevel::Max,
                ..
            } if model == "o3-mini"
        )));

        let _ = h1.join();
        let _ = h2.join();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn router_auto_keeps_anthropic_auto_and_updates_default_model() {
        let def = default_route_for_provider("anthropic").expect("anthropic default route");
        assert_eq!(def.model, "claude-sonnet-4-6");

        let (dir, home) = make_temp_home("auto_anthropic");
        let mut env = BTreeMap::new();
        env.insert("ANTHROPIC_API_KEY".into(), "test-ant-key".into());
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            default_profile: RouterProfile::Coding,
            default_thinking: ThinkingLevel::Auto,
            routes: vec![make_route(
                "anthropic",
                "claude-opus-4-7",
                None,
                10,
                CostTier::High,
                200_000,
            )],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home)
            .with_test_env(env)
            .with_test_probes(Some(false), Some(false));
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "refactor this rust function".into(),
                    dry_run: true,
                    thinking: Some(ThinkingLevel::Auto),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.thinking_level, Some(ThinkingLevel::Auto));
        assert_eq!(
            resp.router_trace.unwrap().effective_thinking,
            Some(ThinkingLevel::Auto)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_agent_routes_skip_logged_out_and_fail_actionably_when_none_available() {
        let (dir, home) = make_temp_home("cli-login-gate");
        let cfg = RouterConfig {
            routes: vec![
                default_route_for_provider("agy-cli").unwrap(),
                default_route_for_provider("codex-cli").unwrap(),
                default_route_for_provider("jeo-cli").unwrap(),
            ],
            ..Default::default()
        };

        // Only codex-cli logged in -> selects codex-cli, marks agy-cli & jeo-cli unavailable.
        let mut logins = BTreeMap::new();
        logins.insert(CliAgentKind::Agy, false);
        logins.insert(CliAgentKind::Codex, true);
        logins.insert(CliAgentKind::Jeo, false);
        let router = SmartRouterProvider::new(home.clone())
            .with_test_env(BTreeMap::new())
            .with_test_agent_logins(logins);
        let (decision, exec) = router
            .plan_routes(
                &cfg,
                "fix this rust bug",
                Some(RouterProfile::Coding),
                false,
                None,
            )
            .unwrap();
        assert_eq!(decision.selected_provider.as_deref(), Some("codex-cli"));
        assert_eq!(exec.len(), 1);
        assert_eq!(exec[0].provider, "codex-cli");
        assert!(decision
            .candidates
            .iter()
            .find(|c| c.provider == "agy-cli")
            .is_some_and(|c| !c.available));

        // Zero logged-in agents -> actionable remediation error (never fake success, even in dry-run).
        let mut none_logged = BTreeMap::new();
        none_logged.insert(CliAgentKind::Agy, false);
        none_logged.insert(CliAgentKind::Codex, false);
        none_logged.insert(CliAgentKind::Jeo, false);
        let router_none = SmartRouterProvider::new(home.clone())
            .with_test_env(BTreeMap::new())
            .with_test_agent_logins(none_logged);
        for dry_run in [false, true] {
            let err = router_none
                .complete_with_config(
                    &cfg,
                    &ChatRequest {
                        bot_slug: "sec".into(),
                        user_prompt: "hello".into(),
                        dry_run,
                        ..Default::default()
                    },
                )
                .unwrap_err();
            let msg = err.to_string();
            if dry_run {
                assert!(msg.contains("auth login"), "{msg}");
                assert!(msg.contains("sync-router"), "{msg}");
            } else {
                assert_eq!(failure_code(&err), "no_provider");
                assert!(msg.starts_with("no AI is connected"), "{msg}");
                assert!(msg.contains("`jbs login`"), "{msg}");
            }
        }

        // M8 & H3: role=Chat excluded from Coding profile; role=Coding and opencode-cli excluded from Default.
        let mut chat_only = default_route_for_provider("agy-cli").unwrap();
        chat_only.role = Some(jeo_bot_types::AgentRole::Chat);
        let mut coding_only = default_route_for_provider("codex-cli").unwrap();
        coding_only.role = Some(jeo_bot_types::AgentRole::Coding);
        let mut opencode_route = default_route_for_provider("opencode-cli").unwrap();
        opencode_route.role = None;
        let role_cfg = RouterConfig {
            routes: vec![chat_only, coding_only, opencode_route],
            ..Default::default()
        };
        let mut all_logged = BTreeMap::new();
        all_logged.insert(CliAgentKind::Agy, true);
        all_logged.insert(CliAgentKind::Codex, true);
        all_logged.insert(CliAgentKind::OpenCode, true);
        // Codex is signed in but left out of chat, so the answer is not "no AI is connected".
        let mut codex_only = all_logged.clone();
        codex_only.insert(CliAgentKind::Agy, false);
        let left_out = SmartRouterProvider::new(home.clone())
            .with_test_env(BTreeMap::new())
            .with_test_agent_logins(codex_only)
            .complete_with_config(&role_cfg, &ChatRequest::default())
            .unwrap_err();
        assert_eq!(failure_code(&left_out), "router_error");
        let router_roles = SmartRouterProvider::new(home)
            .with_test_env(BTreeMap::new())
            .with_test_agent_logins(all_logged);
        let (_dc, exec_code) = router_roles
            .plan_routes(
                &role_cfg,
                "patch bug",
                Some(RouterProfile::Coding),
                false,
                None,
            )
            .unwrap();
        assert!(exec_code.iter().all(|r| r.provider != "agy-cli"));
        assert!(exec_code.iter().any(|r| r.provider == "codex-cli"));
        let (_dd, exec_def) = router_roles
            .plan_routes(
                &role_cfg,
                "hello",
                Some(RouterProfile::Default),
                false,
                None,
            )
            .unwrap();
        assert!(exec_def.iter().any(|r| r.provider == "agy-cli"));
        assert!(exec_def.iter().all(|r| r.provider != "codex-cli"));
        assert!(exec_def.iter().all(|r| r.provider != "opencode-cli"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn api_key_precedence_and_loopback_completion_from_stored_credentials_vault() {
        let (dir, home) = make_temp_home("cred-vault-precedence");
        let stored_key = "sk-proj-STOREDVAULTKEY111222333";
        let explicit_env_key = "sk-proj-EXPLICITENVKEY444555666";
        let default_env_key = "sk-proj-DEFAULTENVKEY777888999";

        home.upsert_provider_credential(jeo_bot_types::ProviderCredentialEntry {
            provider: "openai".to_string(),
            auth_source: jeo_bot_types::ApiAuthSource::StoredKey,
            api_key: Some(stored_key.to_string()),
            api_key_env: None,
            base_url: None,
            default_model: "custom-vault-model".to_string(),
            enabled: true,
            updated_at: String::new(),
        })
        .unwrap();

        // Precedence 1: explicit route.api_key_env wins over stored key and default env.
        let mut env_all = BTreeMap::new();
        env_all.insert(
            "CUSTOM_OPENAI_KEY".to_string(),
            explicit_env_key.to_string(),
        );
        env_all.insert("OPENAI_API_KEY".to_string(), default_env_key.to_string());
        let r_all = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env_all);
        let (k1, src1) = r_all
            .resolve_route_api_key("openai", Some("CUSTOM_OPENAI_KEY"))
            .unwrap()
            .unwrap();
        assert_eq!(k1, explicit_env_key);
        assert!(src1.contains("CUSTOM_OPENAI_KEY"));

        // Precedence 2: stored key in credentials.json wins over default OPENAI_API_KEY when route.api_key_env is None (or unset).
        let mut env_def_only = BTreeMap::new();
        env_def_only.insert("OPENAI_API_KEY".to_string(), default_env_key.to_string());
        let r_def_only = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env_def_only.clone());
        let (k2, src2) = r_def_only
            .resolve_route_api_key("openai", None)
            .unwrap()
            .unwrap();
        assert_eq!(k2, stored_key);
        assert!(src2.contains("credentials.json"));
        let (k2b, _) = r_def_only
            .resolve_route_api_key("openai", Some("UNSET_CUSTOM_ENV"))
            .unwrap()
            .unwrap();
        assert_eq!(k2b, stored_key);

        // Precedence 3: default env var used when no stored key exists.
        let (_dir_empty, home_empty) = make_temp_home("cred-vault-empty");
        let r_empty = SmartRouterProvider::new(home_empty)
            .with_test_loopback(true)
            .with_test_env(env_def_only);
        let (k3, src3) = r_empty
            .resolve_route_api_key("openai", None)
            .unwrap()
            .unwrap();
        assert_eq!(k3, default_env_key);
        assert!(src3.contains("OPENAI_API_KEY"));

        // Live loopback mock HTTP completion using ONLY stored key in credentials.json (ZERO env vars set!).
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}/v1", addr.port());
        let captured_auth = Arc::new(Mutex::new(Vec::<String>::new()));
        let captured_clone = Arc::clone(&captured_auth);
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut hdr_end = None;
                let mut clen = 0usize;
                loop {
                    let n = stream.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if hdr_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            hdr_end = Some(pos + 4);
                            let h = String::from_utf8_lossy(&buf[..pos]);
                            for line in h.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("authorization") {
                                        captured_clone.lock().unwrap().push(v.trim().to_string());
                                    }
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        clen = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(e) = hdr_end {
                        if buf.len() >= e + clen {
                            break;
                        }
                    }
                }
                let body = openai_ok("vault-reply-ok");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        home.upsert_provider_credential(jeo_bot_types::ProviderCredentialEntry {
            provider: "openai".to_string(),
            auth_source: jeo_bot_types::ApiAuthSource::StoredKey,
            api_key: Some(stored_key.to_string()),
            api_key_env: None,
            base_url: None,
            default_model: "custom-vault-model".to_string(),
            enabled: true,
            updated_at: String::new(),
        })
        .unwrap();

        // (a) SmartRouterProvider completion with zero env vars
        let r_vault = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(BTreeMap::new());
        let mut route = make_route(
            "openai",
            "custom-vault-model",
            Some(base_url.clone()),
            1,
            CostTier::Low,
            128_000,
        );
        route.api_key_env = None;
        let cfg = RouterConfig {
            routes: vec![route],
            ..Default::default()
        };
        let (resp1, _) = r_vault
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "ping".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp1.text, "vault-reply-ok");
        assert!(!serde_json::to_string(&resp1).unwrap().contains(stored_key));

        // (b) Direct pinned AiRouter completion with zero API key env vars (base URL override only)
        let mut base_only_env = BTreeMap::new();
        base_only_env.insert("OPENAI_BASE_URL".to_string(), base_url);
        let direct_ai = AiRouter::new()
            .with_home(home)
            .with_test_loopback(true)
            .with_test_env(base_only_env);
        assert!(direct_ai.has_any_configured_api_provider());
        let resp2 = direct_ai
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "ping2".into(),
                provider: Some(ProviderKind::OpenAi),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(resp2.text, "vault-reply-ok");
        assert_eq!(resp2.model, "custom-vault-model");
        assert!(!serde_json::to_string(&resp2).unwrap().contains(stored_key));

        let _ = server.join();
        let auths = captured_auth.lock().unwrap();
        assert_eq!(auths.len(), 2);
        assert_eq!(auths[0], format!("Bearer {stored_key}"));
        assert_eq!(auths[1], format!("Bearer {stored_key}"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn direct_pinned_call_honors_matching_route_api_key_env_and_surfaces_corrupt_vault() {
        let (dir, home) = make_temp_home("direct-route-env-l5");
        let work_key = "sk-proj-WORKKEYPINNED123456";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}/v1", addr.port());
        let captured = Arc::new(Mutex::new(String::new()));
        let cap_clone = Arc::clone(&captured);
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut hdr_end = None;
            let mut clen = 0usize;
            loop {
                let n = stream.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if hdr_end.is_none() {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        hdr_end = Some(pos + 4);
                        let h = String::from_utf8_lossy(&buf[..pos]);
                        for line in h.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("authorization") {
                                    *cap_clone.lock().unwrap() = v.trim().to_string();
                                }
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    clen = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                }
                if let Some(e) = hdr_end {
                    if buf.len() >= e + clen {
                        break;
                    }
                }
            }
            let body = openai_ok("work-key-ok");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        });

        let mut route = make_route("openai", "gpt-fast", None, 10, CostTier::Low, 128_000);
        route.api_key_env = Some("WORK_KEY".to_string());
        home.save_router_config(&RouterConfig {
            routes: vec![route],
            ..Default::default()
        })
        .unwrap();

        let mut env = BTreeMap::new();
        env.insert("WORK_KEY".to_string(), work_key.to_string());
        env.insert("OPENAI_BASE_URL".to_string(), base_url);
        let direct_ai = AiRouter::new()
            .with_home(home.clone())
            .with_test_loopback(true)
            .with_test_env(env.clone());
        let resp = direct_ai
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi".into(),
                provider: Some(ProviderKind::OpenAi),
                model: Some("gpt-fast".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(resp.text, "work-key-ok");
        let _ = server.join();
        assert_eq!(*captured.lock().unwrap(), format!("Bearer {work_key}"));

        // L1: Corrupt credentials.json must surface an error across direct & routed APIs.
        fs::write(home.credentials_path(), "{corrupt sk-RAWVAULTSECRET123").unwrap();
        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env);
        let r_err = router
            .resolve_route_api_key("openai", None)
            .unwrap_err()
            .to_string();
        assert!(r_err.contains("credentials.json"), "{r_err}");
        assert!(!r_err.contains("RAWVAULTSECRET"), "{r_err}");

        let d_err = direct_ai
            .resolve_api_provider_runtime("openai", None, None)
            .unwrap_err()
            .to_string();
        assert!(d_err.contains("credentials.json"), "{d_err}");
        assert!(!d_err.contains("RAWVAULTSECRET"), "{d_err}");

        let c_err = direct_ai
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "hi".into(),
                provider: Some(ProviderKind::OpenAi),
                model: Some("gpt-fast".into()),
                ..Default::default()
            })
            .unwrap_err()
            .to_string();
        assert!(c_err.contains("credentials.json"), "{c_err}");
        assert!(!c_err.contains("RAWVAULTSECRET"), "{c_err}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn probe_openai_compat_models_and_local_first_routing() {
        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}/v1");
        let handle = thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = srv.accept() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let req = read_http_request(&mut stream);
                    let body = if req.starts_with("GET /v1/models") {
                        r#"{"object":"list","data":[{"id":"qwen2.5-coder"},{"id":"../bad"},{"id":"sk-secret-bad"}]}"#.to_string()
                    } else {
                        openai_ok("local-llama-route-ok")
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                }
            }
        });

        let (ok, models) = probe_openai_compat_models("llama-cpp", &base, None, 1000);
        assert!(ok);
        assert_eq!(models, vec!["qwen2.5-coder".to_string()]);

        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-router-local-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let router = SmartRouterProvider::new(home)
            .with_test_loopback(true)
            .with_test_env(BTreeMap::new())
            .with_test_probes(Some(false), Some(true));
        let cfg = RouterConfig {
            strategy: RoutingStrategy::LocalFirst,
            routes: vec![
                make_route("openai", "gpt-4o-mini", None, 10, CostTier::Low, 128_000),
                make_route(
                    "llama-cpp",
                    "qwen2.5-coder",
                    Some(base),
                    60,
                    CostTier::Free,
                    32_768,
                ),
            ],
            ..Default::default()
        };
        let (resp, decision) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(decision.selected_provider.as_deref(), Some("llama-cpp"));
        assert_eq!(resp.provider, ProviderKind::LlamaCpp);
        assert_eq!(resp.text, "local-llama-route-ok");
        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_local_server_that_refuses_the_key_is_told_from_one_that_is_off() {
        let ask = |port: u16| {
            let base = format!("http://127.0.0.1:{port}/v1");
            ask_openai_compat_models("vllm", &base, Some("wrong"), 1000)
        };
        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = srv.accept().unwrap();
            let _ = read_http_request(&mut stream);
            let _ = stream.write_all(
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            );
        });
        assert_eq!(ask(port), Err(Some(401)));
        handle.join().unwrap();
        assert_eq!(ask(port), Err(None), "nobody listens there any more");
    }

    #[test]
    fn probe_openai_compat_rejects_html_and_strips_chat_completions_suffix() {
        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let responses = [
                ("text/html", "<html>not a model server</html>"),
                (
                    "application/json",
                    r#"{"object":"list","data":[{"id":"vllm-qwen"}]}"#,
                ),
            ];
            for (ct, body) in responses {
                if let Ok((mut stream, _)) = srv.accept() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let req = read_http_request(&mut stream);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                    if body.contains("vllm-qwen") {
                        assert!(req.starts_with("GET /v1/models "), "{req}");
                    }
                }
            }
        });
        let (ok_html, models_html) = probe_openai_compat_models(
            "llama-cpp",
            &format!("http://127.0.0.1:{port}/v1"),
            None,
            1000,
        );
        assert!(!ok_html);
        assert!(models_html.is_empty());

        let (ok_cc, models_cc) = probe_openai_compat_models(
            "vllm",
            &format!("http://127.0.0.1:{port}/v1/chat/completions"),
            None,
            1000,
        );
        assert!(ok_cc);
        assert_eq!(models_cc, vec!["vllm-qwen".to_string()]);
        handle.join().unwrap();
    }

    #[test]
    fn fallback_handles_cloudflare_522_413_overflow_and_bad_response() {
        assert_eq!(
            classify_failure(&AiError::HttpStatus {
                provider: "openai",
                status: 522,
                message: "origin connection timed out".into(),
                context_overflow: false,
            }),
            FailureAction::FailoverRecordHealth
        );
        assert_eq!(
            classify_failure(&AiError::HttpStatus {
                provider: "openai",
                status: 413,
                message: "payload too large".into(),
                context_overflow: false,
            }),
            FailureAction::BadRequestCheckContext
        );
        assert_eq!(
            classify_failure(&AiError::HttpStatus {
                provider: "openai",
                status: 422,
                message: "maximum context length exceeded".into(),
                context_overflow: false,
            }),
            FailureAction::BadRequestCheckContext
        );
        assert_eq!(
            classify_failure(&AiError::BadResponse {
                provider: "openai",
                message: "invalid json".into(),
            }),
            FailureAction::FailoverRecordHealth
        );

        let (dir, home) = make_temp_home("cf-522-413-badresp");
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());
        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(env);
        // 522 -> 413 (skips equal context) -> BadResponse -> 200 OK on larger context
        let (u1, c1, h1) = spawn_mock_http(vec![(522, "Origin Timed Out", "cf 522".into())]);
        let (u2, c2, h2) = spawn_mock_http(vec![(413, "Payload Too Large", "too big".into())]);
        let (u3, c3, h3) = spawn_mock_http(vec![(200, "OK", "not-valid-json".into())]);
        let (u4, c4, h4) = spawn_mock_http(vec![(200, "OK", openai_ok("recovered-ok"))]);
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            max_fallback_hops: 5,
            routes: vec![
                make_route("openai", "m-522", Some(u1), 1, CostTier::Low, 32_000),
                make_route("openai", "m-413", Some(u2), 2, CostTier::Low, 32_000),
                make_route("openai", "m-bad", Some(u3), 3, CostTier::Low, 128_000),
                make_route("openai", "m-ok", Some(u4), 4, CostTier::Low, 200_000),
            ],
            ..Default::default()
        };
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hi".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.text, "recovered-ok");
        assert_eq!(*c1.lock().unwrap(), 1);
        assert_eq!(*c2.lock().unwrap(), 1);
        assert_eq!(*c3.lock().unwrap(), 1);
        assert_eq!(*c4.lock().unwrap(), 1);
        let _ = (h1.join(), h2.join(), h3.join(), h4.join());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_account_cooldown_tracks_each_managed_account_independently() {
        use jeo_bot_types::{ManagedAccountEntry, ManagedAccountsFile};

        let (dir, home) = make_temp_home("multi-acct-cd");
        let prof_a = home
            .ensure_account_profile_dir(CliAgentKind::Claude, "acct-a")
            .unwrap();
        let prof_b = home
            .ensure_account_profile_dir(CliAgentKind::Claude, "acct-b")
            .unwrap();
        let _ = (prof_a, prof_b);
        home.save_accounts_file(&ManagedAccountsFile {
            version: 1,
            accounts: vec![
                ManagedAccountEntry {
                    id: "acct-a".into(),
                    agent: CliAgentKind::Claude,
                    label: "Acct A".into(),
                    jeo_provider: None,
                    active: true,
                    created_at_ms: 1,
                    last_verified_at_ms: Some(1),
                    last_logged_in: true,
                    last_model_count: 1,
                },
                ManagedAccountEntry {
                    id: "acct-b".into(),
                    agent: CliAgentKind::Claude,
                    label: "Acct B".into(),
                    jeo_provider: None,
                    active: false,
                    created_at_ms: 2,
                    last_verified_at_ms: Some(2),
                    last_logged_in: true,
                    last_model_count: 1,
                },
            ],
            updated_at: String::new(),
        })
        .unwrap();

        let route_a = ProviderRouteEntry {
            managed_account: Some("acct-a".into()),
            ..make_route("claude-cli", "sonnet", None, 1, CostTier::Medium, 200_000)
        };
        let route_b = ProviderRouteEntry {
            managed_account: Some("acct-b".into()),
            ..make_route("claude-cli", "sonnet", None, 1, CostTier::Medium, 200_000)
        };
        assert_eq!(
            route_health_key(&route_a),
            ("claude-cli".to_string(), "sonnet@acct-a".to_string())
        );
        assert_eq!(
            route_health_key(&route_b),
            ("claude-cli".to_string(), "sonnet@acct-b".to_string())
        );

        let db = home.open_db().unwrap();
        for _ in 0..3 {
            let (hp, hm) = route_health_key(&route_b);
            db.record_router_failure(&hp, &hm, "cli_error", 10, 120, false)
                .unwrap();
        }
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![make_route(
                "claude-cli",
                "sonnet",
                None,
                1,
                CostTier::Medium,
                200_000,
            )],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home.clone())
            .with_test_probes(Some(true), None)
            .with_test_agent_logins([(CliAgentKind::Claude, true)].into_iter().collect());
        let (decision, ordered) = router.plan_routes(&cfg, "hi", None, false, None).unwrap();
        let entry_b = decision
            .candidates
            .iter()
            .find(|c| c.provider == "claude-cli" && c.in_cooldown);
        assert!(
            entry_b.is_some(),
            "synthesized failover acct-b must reflect cooldown in health_map: {:?}",
            decision.candidates
        );
        let healthy_primary = decision
            .candidates
            .iter()
            .find(|c| c.provider == "claude-cli" && c.available && !c.in_cooldown);
        assert!(
            healthy_primary.is_some(),
            "primary unpinned route must stay healthy when only sonnet@acct-b cooled down: {:?}",
            decision.candidates
        );
        // Primary unpinned route stays healthy (first in ordered) because only sonnet@acct-b cooled down
        assert_eq!(ordered[0].provider, "claude-cli");
        assert_eq!(ordered[0].managed_account, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn router_coding_cli_does_not_failover_on_timeout_or_bad_response() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, home) = make_temp_home("coding-no-failover");

        let timeout_shim = dir.join("claude-timeout");
        fs::write(&timeout_shim, "#!/bin/sh\nsleep 5\n").unwrap();
        fs::set_permissions(&timeout_shim, fs::Permissions::from_mode(0o755)).unwrap();

        let bad_resp_shim = dir.join("claude-bad-resp");
        fs::write(
            &bad_resp_shim,
            "#!/bin/sh\necho '{\"is_error\":false}'\nexit 0\n",
        )
        .unwrap();
        fs::set_permissions(&bad_resp_shim, fs::Permissions::from_mode(0o755)).unwrap();

        let (u_ok, c_ok, h_ok) = spawn_mock_http(vec![(200, "OK", openai_ok("should-not-run"))]);
        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key".into());

        let mut claude_route = make_route("claude-cli", "sonnet", None, 1, CostTier::Free, 200_000);
        claude_route.profiles = vec![RouterProfile::Coding];
        claude_route.role = Some(jeo_bot_types::AgentRole::Coding);
        let mut backup_route =
            make_route("openai", "backup", Some(u_ok), 2, CostTier::Low, 128_000);
        backup_route.profiles = vec![RouterProfile::Coding];

        // Direct policy helper checks.
        assert_eq!(
            classify_failure_for_route(
                &AiError::Timeout {
                    provider: "claude-cli",
                    timeout_secs: 1,
                },
                &claude_route,
                RouterProfile::Coding,
            ),
            FailureAction::StopNoRetry
        );
        assert_eq!(
            classify_failure_for_route(
                &AiError::BadResponse {
                    provider: "claude-cli",
                    message: "unparseable".into(),
                },
                &claude_route,
                RouterProfile::Coding,
            ),
            FailureAction::StopNoRetry
        );
        // Non-coding CLI route still fails over on timeout/bad_response.
        let chat_cli_route = make_route("claude-cli", "sonnet", None, 1, CostTier::Free, 200_000);
        assert_eq!(
            classify_failure_for_route(
                &AiError::Timeout {
                    provider: "claude-cli",
                    timeout_secs: 1,
                },
                &chat_cli_route,
                RouterProfile::Default,
            ),
            FailureAction::FailoverRecordHealth
        );
        // End-to-end: coding profile CLI timeout does not fail over to backup.
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            default_profile: RouterProfile::Coding,
            routes: vec![claude_route, backup_route],
            ..Default::default()
        };
        let router_timeout = SmartRouterProvider::new(home.clone())
            .with_claude_bin(timeout_shim.to_string_lossy())
            .with_test_loopback(true)
            .with_test_env(env.clone())
            .with_test_probes(Some(true), Some(false));
        let err_timeout = router_timeout
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "refactor code".into(),
                    router_profile: Some(RouterProfile::Coding),
                    timeout_secs: Some(1),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            matches!(err_timeout, AiError::Timeout { .. }),
            "expected Timeout, got {err_timeout:?}"
        );
        assert_eq!(
            *c_ok.lock().unwrap(),
            0,
            "coding CLI timeout must never fail over to backup route"
        );

        // End-to-end: coding profile CLI bad response does not fail over to backup.
        let router_bad = SmartRouterProvider::new(home.clone())
            .with_claude_bin(bad_resp_shim.to_string_lossy())
            .with_test_loopback(true)
            .with_test_env(env)
            .with_test_probes(Some(true), Some(false));
        let err_bad = router_bad
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "fix bug".into(),
                    router_profile: Some(RouterProfile::Coding),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            matches!(err_bad, AiError::BadResponse { .. }),
            "expected BadResponse, got {err_bad:?}"
        );
        assert_eq!(
            *c_ok.lock().unwrap(),
            0,
            "coding CLI timeout/bad_response must never fail over to backup route"
        );
        drop(h_ok);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn account_select_clears_old_account_cooldown() {
        use jeo_bot_types::ManagedAccountEntry;

        let (dir, home) = make_temp_home("unpinned-acct-cooldown");
        let _ = home
            .ensure_account_profile_dir(CliAgentKind::Claude, "acct-a")
            .unwrap();
        let _ = home
            .ensure_account_profile_dir(CliAgentKind::Claude, "acct-b")
            .unwrap();
        let accounts_a = ManagedAccountsFile {
            version: 1,
            accounts: vec![
                ManagedAccountEntry {
                    id: "acct-a".into(),
                    agent: CliAgentKind::Claude,
                    label: "Acct A".into(),
                    jeo_provider: None,
                    active: true,
                    created_at_ms: 1,
                    last_verified_at_ms: Some(1),
                    last_logged_in: true,
                    last_model_count: 1,
                },
                ManagedAccountEntry {
                    id: "acct-b".into(),
                    agent: CliAgentKind::Claude,
                    label: "Acct B".into(),
                    jeo_provider: None,
                    active: false,
                    created_at_ms: 2,
                    last_verified_at_ms: Some(2),
                    last_logged_in: true,
                    last_model_count: 1,
                },
            ],
            updated_at: String::new(),
        };
        home.save_accounts_file(&accounts_a).unwrap();

        let unpinned = make_route("claude-cli", "sonnet", None, 1, CostTier::Medium, 200_000);
        let key_a = route_health_key_with_accounts(&unpinned, Some(&accounts_a));
        assert_eq!(
            key_a,
            ("claude-cli".to_string(), "sonnet@acct-a".to_string())
        );

        // Trip circuit breaker for acct-a only.
        let db = home.open_db().unwrap();
        for _ in 0..3 {
            db.record_router_failure(&key_a.0, &key_a.1, "cli_error", 10, 120, false)
                .unwrap();
        }
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            routes: vec![unpinned.clone()],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home.clone())
            .with_test_probes(Some(true), None)
            .with_test_agent_logins([(CliAgentKind::Claude, true)].into_iter().collect());

        let (dec_a, _) = router.plan_routes(&cfg, "hi", None, false, None).unwrap();
        let primary_a = dec_a
            .candidates
            .iter()
            .find(|c| c.provider == "claude-cli" && c.in_cooldown);
        assert!(primary_a.is_some(), "active acct-a must be in cooldown");

        // Switch active account to acct-b (simulating account_select_with_bins).
        let mut accounts_b = accounts_a.clone();
        accounts_b.accounts[0].active = false;
        accounts_b.accounts[1].active = true;
        home.save_accounts_file(&accounts_b).unwrap();

        assert_eq!(
            route_health_key_with_accounts(&unpinned, Some(&accounts_b)),
            ("claude-cli".to_string(), "sonnet@acct-b".to_string())
        );
        let (dec_b, ordered_b) = router.plan_routes(&cfg, "hi", None, false, None).unwrap();
        assert_eq!(ordered_b[0].provider, "claude-cli");
        assert_eq!(ordered_b[0].managed_account, None);
        assert!(
            !dec_b.candidates[0].in_cooldown,
            "switching active account to acct-b must not inherit acct-a cooldown: {:?}",
            dec_b.candidates
        );

        // Switching to implicit system account also uses its own health key.
        let mut accounts_sys = accounts_b;
        accounts_sys.accounts[1].active = false;
        home.save_accounts_file(&accounts_sys).unwrap();
        assert_eq!(
            route_health_key_with_accounts(&unpinned, Some(&accounts_sys)),
            ("claude-cli".to_string(), "sonnet@system".to_string())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cli_error_names_an_expired_login_and_a_used_up_plan() {
        for (message, code) in [
            ("Not logged in \u{b7} Please run /login", CLI_LOGIN),
            ("Invalid API key", CLI_LOGIN),
            (
                "Error: No credential for provider 'anthropic'. Run 'jeo setup'",
                CLI_LOGIN,
            ),
            ("401 Unauthorized: token expired", CLI_LOGIN),
            ("You\u{2019}ve hit your limit \u{b7} resets 3pm", CLI_LIMIT),
            ("403: usage limit reached for your plan", CLI_LIMIT),
            ("Credit balance is too low", CLI_LIMIT),
            ("Rate limit reached, try again in 2s", "cli_retryable"),
            ("503 overloaded", "cli_retryable"),
            ("fetch failed", "cli_retryable"),
            ("deadline exceeded", "timeout"),
            ("execution timed out after 5s", "timeout"),
        ] {
            assert_eq!(cli_failure_code(message, true), code, "{message}");
        }
        assert_eq!(
            cli_failure_code("request timed out after 2s", false),
            "timeout"
        );
        assert_eq!(cli_failure_code("it crashed", false), "cli_error");
        assert_eq!(cli_failure_code("temporary error", true), "cli_retryable");
        assert_eq!(
            cli_failure_code("mention of timeout config flag", false),
            "cli_error"
        );
    }

    #[test]
    fn primary_timeout_is_preserved_when_fallback_fails_with_non_timeout() {
        let (dir, home) = make_temp_home("primary-to");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let hang_url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let hang_srv = thread::spawn(move || {
            if let Ok((mut sock, _)) = listener.accept() {
                let _ = sock.set_read_timeout(Some(Duration::from_secs(3)));
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf);
                thread::sleep(Duration::from_secs(3));
            }
        });
        let (fb_url, fb_calls, fb_handle) = spawn_mock_http(vec![(
            400,
            "Bad Request",
            r#"{"error":"bad_request"}"#.into(),
        )]);

        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "test-key-openai".into());
        let cfg = RouterConfig {
            strategy: RoutingStrategy::Priority,
            max_fallback_hops: 2,
            routes: vec![
                make_route(
                    "openai",
                    "m-hang",
                    Some(hang_url),
                    1,
                    CostTier::Low,
                    128_000,
                ),
                make_route("openai", "m-fb", Some(fb_url), 2, CostTier::Low, 128_000),
            ],
            ..Default::default()
        };
        let router = SmartRouterProvider::new(home)
            .with_test_loopback(true)
            .with_test_env(env);
        let err = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hang test".into(),
                    timeout_secs: Some(2),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert_eq!(failure_code(&err), "timeout", "got err: {err}");
        assert!(*fb_calls.lock().unwrap() >= 1);
        let _ = fb_handle.join();
        let _ = hang_srv.join();
        let _ = fs::remove_dir_all(&dir);
    }
}
