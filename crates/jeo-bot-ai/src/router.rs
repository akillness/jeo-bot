//! Smart router provider & auto-fallback engine with circuit breaker,
//! deterministic zero-LLM task classification, deadline budgeting,
//! SSRF host pinning, and metadata-only audit persistence.

use crate::{
    classify_cooldown_trigger_error, emit_progress, env_key_origin_matches,
    execute_http_request_with_deadline, is_context_overflow_raw, is_retryable_cli_error_raw,
    origin_bound_stored_key, probe_claude_cli_with_bin, scrub_key, verify_runtime_dns_not_private,
    AgentBinaryOverrides, AgentLoginManager, AiError, AiRouter, ChatRequest, ChatResponse,
    HttpRequestSpec, ProviderKind, DEFAULT_CLAUDE_BIN, MAX_CLI_TIMEOUT_SECS,
};
use chrono::{DateTime, Utc};
use jeo_bot_jev::{cap_thinking_level, jev_route_model, JevRouter};
#[cfg(test)]
use jeo_bot_policy::canonical_url_origin;
use jeo_bot_policy::{
    clamp_fallback_hops, classify_prompt_task, compute_account_cooldown_secs,
    default_api_key_env_for_provider, is_exact_loopback_host, parse_http_url_host, redact_secrets,
    validate_managed_profile_dir_containment, validate_provider_base_url,
    validate_provider_base_url_with_local_opt_in, validate_router_config,
    validate_router_provider_name,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    api_provider_base_url_env, api_provider_default_base_url, api_provider_is_keyless_local,
    api_provider_is_openai_compat_wire, api_provider_is_strict_pinned, api_provider_spec,
    api_provider_supports_local, AccountRotationTrace, CliAgentKind, CostTier, ManagedAccountEntry,
    ManagedAccountsFile, ProviderRouteEntry, RouteCandidateInfo, RouteDecision,
    RouterAttemptRecord, RouterConfig, RouterExecutionTrace, RouterHealthRow, RouterProfile,
    RoutingStrategy, TaskKind, TaskProgressSignal, ThinkingLevel,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_OLLAMA_HOST: &str = "http://127.0.0.1:11434";
pub const DEFAULT_OLLAMA_PROBE_TIMEOUT_MS: u64 = 500;
pub const DEFAULT_ROUTER_TIMEOUT_SECS: u64 = 120;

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
        "deepseek" => ProviderRouteEntry {
            provider: "deepseek".to_string(),
            model: "deepseek-chat".to_string(),
            api_key_env: Some("DEEPSEEK_API_KEY".to_string()),
            base_url: None,
            cost_tier: CostTier::Low,
            max_context_tokens: 128_000,
            priority: 35,
            enabled: true,
            cooldown_secs: 60,
            profiles: vec![
                RouterProfile::Default,
                RouterProfile::Fast,
                RouterProfile::Cheap,
                RouterProfile::Coding,
                RouterProfile::Reasoning,
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "lmstudio" => ProviderRouteEntry {
            provider: "lmstudio".to_string(),
            model: "default".to_string(),
            api_key_env: Some("LM_STUDIO_API_KEY".to_string()),
            base_url: None,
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
            ],
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        },
        "llama-cpp" => ProviderRouteEntry {
            provider: "llama-cpp".to_string(),
            model: "default".to_string(),
            api_key_env: Some("LLAMA_CPP_API_KEY".to_string()),
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 32_768,
            priority: 64,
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
        "vllm" => ProviderRouteEntry {
            provider: "vllm".to_string(),
            model: "default".to_string(),
            api_key_env: Some("VLLM_API_KEY".to_string()),
            base_url: None,
            cost_tier: CostTier::Free,
            max_context_tokens: 65_536,
            priority: 66,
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
        "openai-compat" => ProviderRouteEntry {
            provider: "openai-compat".to_string(),
            model: "default".to_string(),
            api_key_env: Some("OPENAI_COMPAT_API_KEY".to_string()),
            base_url: None,
            cost_tier: CostTier::Medium,
            max_context_tokens: 128_000,
            priority: 68,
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
        other => {
            let kind = CliAgentKind::from_provider_name(other)?;
            if !kind.is_acp() {
                return None;
            }
            ProviderRouteEntry {
                provider: kind.provider_name().to_string(),
                model: "default".to_string(),
                api_key_env: None,
                base_url: None,
                cost_tier: CostTier::Free,
                max_context_tokens: 128_000,
                priority: 19,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default, RouterProfile::Coding],
                agent: Some(kind),
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            }
        }
    };
    Some(entry)
}

pub fn probe_ollama_reachable(base_url: &str, timeout_ms: u64) -> bool {
    let normalized = normalize_ollama_host(base_url);
    if validate_provider_base_url("ollama", &normalized).is_err() {
        return false;
    }
    let timeout = Duration::from_millis(timeout_ms.max(50));
    let url = format!("{}/api/tags", normalized.trim_end_matches('/'));
    execute_http_request_with_deadline(
        "ollama",
        timeout,
        512 * 1024,
        None,
        HttpRequestSpec {
            method: "GET",
            url,
            headers: Vec::new(),
            body: None,
        },
    )
    .is_ok()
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
        self.verify_url_with_local(provider, url, false)
    }

    fn verify_url_with_local(
        &self,
        provider: &str,
        url: &str,
        allow_local: bool,
    ) -> Result<(), AiError> {
        #[cfg(any(test, feature = "test-loopback"))]
        if self.test_loopback {
            if validate_provider_base_url_with_local_opt_in(provider, url, allow_local).is_ok() {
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
        validate_provider_base_url_with_local_opt_in(provider, url, allow_local)
            .map_err(|e| AiError::Router(e.to_string()))?;
        if api_provider_supports_local(provider) && !api_provider_is_keyless_local(provider) {
            let is_loop =
                parse_http_url_host(url).is_some_and(|(_, h, _)| is_exact_loopback_host(&h));
            if !is_loop {
                verify_runtime_dns_not_private(url).map_err(AiError::Router)?;
            }
        }
        Ok(())
    }

    fn resolve_provider_allow_local(&self, provider: &str) -> bool {
        self.home
            .load_provider_credentials()
            .ok()
            .and_then(|f| f.providers.get(provider).map(|e| e.allow_local))
            .unwrap_or(false)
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
                    "router.json is not configured; run `jeo-bot setup` or `jeo-bot router init`"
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
        self.resolve_route_api_key_for_base(provider, route_api_key_env, None)
    }

    pub fn resolve_route_api_key_for_base(
        &self,
        provider: &str,
        route_api_key_env: Option<&str>,
        target_base_url: Option<&str>,
    ) -> Result<Option<(String, String)>, AiError> {
        // 1. Explicit route.api_key_env env var (if set & non-empty)
        if let Some(env_name) = route_api_key_env.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(val) = self.read_env(env_name) {
                return Ok(Some((val, format!("api key env {env_name} set"))));
            }
        }
        // 2. Secure local ~/.jeo-bot/credentials.json stored key (STRICT origin-binding!)
        let file = self.home.load_provider_credentials().map_err(|e| {
            AiError::Router(format!(
                "failed to load credentials.json: {}",
                redact_secrets(&e.to_string()).text
            ))
        })?;
        let effective_base = target_base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                file.providers
                    .get(provider)
                    .filter(|e| e.enabled)
                    .and_then(|e| e.base_url.clone())
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| api_provider_default_base_url(provider).to_string());
        let entry_opt = file.providers.get(provider).filter(|e| e.enabled);
        let env_base_opt = api_provider_spec(provider)
            .and_then(|s| s.base_url_env)
            .and_then(|k| self.read_env(k));
        let env_origin_ok = env_key_origin_matches(
            provider,
            entry_opt,
            &effective_base,
            env_base_opt.as_deref(),
        );
        if let Some(entry) = entry_opt {
            if let Some(k) = origin_bound_stored_key(provider, entry, &effective_base) {
                return Ok(Some((k, "stored key in credentials.json".to_string())));
            }
            if env_origin_ok {
                if let Some(env_name) = entry
                    .api_key_env
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if let Some(val) = self.read_env(env_name) {
                        return Ok(Some((val, format!("api key env {env_name} set"))));
                    }
                }
            }
        }
        // 3. Standard default env var (strictly origin-bound, S-L3)
        if env_origin_ok {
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
        let env_base = api_provider_base_url_env(provider).and_then(|env_name| {
            self.read_env(env_name).map(|val| {
                if api_provider_supports_local(provider) && provider != "openai-compat" {
                    normalize_ollama_host(&val)
                } else {
                    val
                }
            })
        });
        Ok(env_base.unwrap_or_else(|| api_provider_default_base_url(provider).to_string()))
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
            | "grok-acp" | "cursor-acp" | "copilot-acp" | "kimi-acp" | "kiro-acp" | "goose-acp"
            | "hermes-acp" | "qwen-code-acp" | "cline-acp" | "droid-acp" | "devin-acp" => {
                let kind = CliAgentKind::from_provider_name(&route.provider)
                    .expect("known cli/acp agent provider");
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
            "anthropic" | "openai" | "gemini" | "openrouter" | "deepseek" => {
                let base =
                    match self.resolve_route_base_url(&route.provider, route.base_url.as_deref()) {
                        Ok(b) => b,
                        Err(e) => return (false, format!("credentials.json error: {e}")),
                    };
                match self.resolve_route_api_key_for_base(
                    &route.provider,
                    route.api_key_env.as_deref(),
                    Some(&base),
                ) {
                    Ok(Some((_key, reason))) => (true, reason),
                    Ok(None) => {
                        let expected = route
                            .api_key_env
                            .as_deref()
                            .or_else(|| default_api_key_env_for_provider(&route.provider))
                            .unwrap_or("API_KEY");
                        (
                            false,
                            format!(
                                "missing origin-bound key in credentials.json or env {expected}"
                            ),
                        )
                    }
                    Err(e) => (false, format!("credentials.json error: {e}")),
                }
            }
            p if api_provider_supports_local(p) && p != "ollama" => {
                let base =
                    match self.resolve_route_base_url(&route.provider, route.base_url.as_deref()) {
                        Ok(b) => b,
                        Err(e) => return (false, format!("credentials.json error: {e}")),
                    };
                let allow_local = self.resolve_provider_allow_local(&route.provider);
                if self
                    .verify_url_with_local(&route.provider, &base, allow_local)
                    .is_err()
                {
                    return (
                        false,
                        format!("{} base_url rejected by SSRF policy", route.provider),
                    );
                }
                let keyless_local = api_provider_supports_local(&route.provider)
                    && (route.provider != "openai-compat" || allow_local);
                match self.resolve_route_api_key_for_base(
                    &route.provider,
                    route.api_key_env.as_deref(),
                    Some(&base),
                ) {
                    Ok(Some((_key, reason))) => (true, reason),
                    Ok(None) if keyless_local => (
                        true,
                        format!("{} local endpoint configured", route.provider),
                    ),
                    Ok(None) => {
                        let expected = route
                            .api_key_env
                            .as_deref()
                            .or_else(|| default_api_key_env_for_provider(&route.provider))
                            .unwrap_or("OPENAI_COMPAT_API_KEY");
                        (
                            false,
                            format!(
                                "missing origin-bound key in credentials.json or env {expected}"
                            ),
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
            let health = health_map.get(&(route.provider.clone(), route.model.clone()));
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
            // Cooldown-aware: mark active entry cooling if its account cooldown_until is in the future,
            // and skip cooling alternative accounts when auto-switch is eligible.
            if profile != RouterProfile::Coding
                && base_profile_dir.is_none()
                && route.managed_account.is_none()
                && route.enabled
            {
                if let Some(kind) = CliAgentKind::from_provider_name(&route.provider) {
                    let active_entry = accounts
                        .accounts
                        .iter()
                        .find(|a| a.agent == kind && a.active);
                    let active_id = active_entry.map(|a| a.id.as_str());
                    if let Some(ae) = active_entry {
                        if let Some(ev) = evaluated.last_mut() {
                            if is_account_in_cooldown(ae, now) && kind.supports_auto_switch() {
                                ev.in_cooldown = true;
                                ev.cooldown_until = ae.cooldown_until.clone();
                                ev.cooldown_dt = ae
                                    .cooldown_until
                                    .as_deref()
                                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                                    .map(|dt| dt.with_timezone(&Utc));
                                ev.reason = format!(
                                    "account '{}' in cooldown until {}",
                                    ae.id,
                                    ae.cooldown_until.as_deref().unwrap_or("later")
                                );
                            }
                        }
                    }
                    for extra in accounts.accounts.iter().filter(|a| {
                        a.agent == kind && a.last_logged_in && a.is_auto_switch_eligible()
                    }) {
                        if active_id == Some(extra.id.as_str()) {
                            continue;
                        }
                        if is_account_in_cooldown(extra, now) {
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
                            evaluated.push(EvaluatedRoute {
                                entry: alt,
                                available: true,
                                in_cooldown: false,
                                cooldown_until: None,
                                cooldown_dt: None,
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
                                evaluated.push(EvaluatedRoute {
                                    entry: sys_alt,
                                    available: true,
                                    in_cooldown: false,
                                    cooldown_until: None,
                                    cooldown_dt: None,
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
        evaluated.sort_by(|a, b| {
            let a_prof = profile_match_rank(&a.entry, profile);
            let b_prof = profile_match_rank(&b.entry, profile);
            let key_a = ranking_key(&a.entry, effective_strategy, profile, task_kind, a_prof);
            let key_b = ranking_key(&b.entry, effective_strategy, profile, task_kind, b_prof);
            (
                key_a.0,
                key_a.1,
                key_a.2,
                key_a.3,
                &key_a.4,
                a.failover_rank,
                &key_a.5,
            )
                .cmp(&(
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
        let (decision, mut candidates) = self.plan_routes_with_profile(
            cfg,
            &req.user_prompt,
            req.router_profile.or(jev_profile),
            req.dry_run,
            req.claude_config_dir.as_deref(),
            req.profile_dir.as_deref(),
        )?;
        if req.requires_tools_or_images() {
            candidates.retain(|r| {
                api_provider_spec(&r.provider).is_some_and(|s| s.supports_tools_and_images)
            });
            if candidates.is_empty() {
                return Err(AiError::UnsupportedCapability {
                    provider: "router",
                    message: "no enabled route supports structured tools or image inputs; configure openai, anthropic, openrouter, deepseek, lmstudio, llama-cpp, vllm, or openai-compat".to_string(),
                });
            }
        }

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
                    "no logged-in agents or available routes for profile '{}' (strategy '{}'); run `jeo-bot auth login <agy|claude|codex|jeo>` and `jeo-bot auth sync-router`, or configure a provider API key",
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
                    tool_calls: Vec::new(),
                    stop_reason: None,
                    account_rotation: None,
                    usage: None,
                    review_status: None,
                    native_session_id: None,
                    needs_confirm: false,
                },
                decision,
            ));
        }

        if candidates.is_empty() {
            return Err(AiError::Router(format!(
                "no logged-in agents or available routes for profile '{}' (strategy '{}'); run `jeo-bot auth login <agy|claude|codex|jeo>` and `jeo-bot auth sync-router`, or configure a provider API key",
                decision.profile.as_str(),
                decision.strategy.as_str()
            )));
        }

        let max_hops = clamp_fallback_hops(cfg.max_fallback_hops) as usize;
        let total_timeout_secs = self.resolve_total_timeout_secs(cfg.default_timeout_secs, req);
        let overall_start = Instant::now();
        let deadline = overall_start + Duration::from_secs(total_timeout_secs);

        let mut attempts: Vec<RouterAttemptRecord> = Vec::new();
        let mut last_err: Option<AiError> = None;
        let mut pending_rotation: Option<AccountRotationTrace> = None;
        let mut hop_count = 0usize;
        let mut idx = 0usize;
        let accounts_snapshot = self.home.load_accounts_file().ok();
        let req_acct_override = req
            .managed_account_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let force_system_acct = req_acct_override.is_some_and(|s| s.eq_ignore_ascii_case("system"));
        let pinned_accounts: BTreeMap<CliAgentKind, bool> = cfg
            .routes
            .iter()
            .filter_map(|r| {
                CliAgentKind::from_provider_name(&r.provider).map(|k| {
                    (
                        k,
                        r.managed_account.is_some()
                            || req.profile_dir.is_some()
                            || req_acct_override.is_some(),
                    )
                })
            })
            .collect();

        while idx < candidates.len() && hop_count < max_hops {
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

            match self.execute_single_route(route, &route_req, hop_budget) {
                Ok(mut resp) => {
                    let lat_ms = attempt_start.elapsed().as_millis() as u64;
                    let total_lat = overall_start.elapsed().as_millis() as u64;
                    let fallback_attempts = hop_count.saturating_sub(1);
                    let fallback_used = fallback_attempts > 0;
                    let final_thinking = resp.thinking_level.unwrap_or(effective_thinking);
                    resp.thinking_level = Some(final_thinking);
                    // S-M2 / S-M3: Credit success strictly to the actual executed managed account
                    // (never when --account system forced system credentials).
                    if !force_system_acct {
                        if let Some(kind) = CliAgentKind::from_provider_name(&route.provider) {
                            let effective_sel =
                                req_acct_override.or(route.managed_account.as_deref());
                            if let Some(acct_id) = resolve_attempt_account_id(
                                kind,
                                effective_sel,
                                accounts_snapshot.as_ref(),
                            ) {
                                let _ = self.home.record_account_success(kind, &acct_id);
                                if let Some(ref mut rot) = pending_rotation {
                                    if rot.agent == kind && rot.to_account.is_empty() {
                                        rot.to_account = acct_id;
                                    }
                                }
                            }
                        }
                    }
                    if resp.account_rotation.is_none() {
                        resp.account_rotation =
                            pending_rotation.take().filter(|r| !r.to_account.is_empty());
                    }
                    attempts.push(RouterAttemptRecord {
                        provider: route.provider.clone(),
                        model: resp.model.clone(),
                        status: "ok".to_string(),
                        error_code: None,
                        error: None,
                        latency_ms: lat_ms,
                    });
                    if let Ok(db) = self.home.open_db() {
                        let _ = db.record_router_success(
                            &route.provider,
                            &route.model,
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
                    let lat_ms = attempt_start.elapsed().as_millis() as u64;
                    let action = classify_failure(&err);
                    let err_code = failure_code(&err);
                    if let Some(rot_reason) = is_rotation_trigger_error(&err) {
                        if !force_system_acct {
                            if let Some(kind) = CliAgentKind::from_provider_name(&route.provider) {
                                let is_pinned =
                                    pinned_accounts.get(&kind).copied().unwrap_or(false);
                                if !is_pinned && kind.supports_auto_switch() {
                                    let effective_sel =
                                        req_acct_override.or(route.managed_account.as_deref());
                                    if let Some(acct_id) = resolve_attempt_account_id(
                                        kind,
                                        effective_sel,
                                        accounts_snapshot.as_ref(),
                                    ) {
                                        let prev_failures = accounts_snapshot
                                            .as_ref()
                                            .and_then(|f| {
                                                f.accounts
                                                    .iter()
                                                    .find(|a| a.agent == kind && a.id == acct_id)
                                            })
                                            .map(|a| a.consecutive_failures)
                                            .unwrap_or(0);
                                        // S-L1: Pass None (never route.cooldown_secs) as Retry-After
                                        // hint so exponential backoff progresses 60->120->240s.
                                        let (cd_secs, cd_until) = match self
                                            .home
                                            .mark_account_cooldown(kind, &acct_id, rot_reason, None)
                                        {
                                            Ok(Some((_failures, secs, until))) => {
                                                (secs, Some(until))
                                            }
                                            _ => (
                                                compute_account_cooldown_secs(
                                                    prev_failures.saturating_add(1),
                                                    None,
                                                ),
                                                None,
                                            ),
                                        };
                                        pending_rotation = Some(AccountRotationTrace {
                                            agent: kind,
                                            from_account: acct_id,
                                            to_account: String::new(),
                                            reason: rot_reason.to_string(),
                                            cooldown_secs: cd_secs,
                                            cooldown_until: cd_until.unwrap_or_default(),
                                        });
                                    }
                                }
                            }
                        }
                    }
                    let safe_err = redact_secrets(&err.to_string()).text;
                    let has_more_hops = hop_count < max_hops && idx + 1 < candidates.len();

                    match action {
                        FailureAction::FailoverRecordHealth => {
                            if let Ok(db) = self.home.open_db() {
                                let _ = db.record_router_failure(
                                    &route.provider,
                                    &route.model,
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
        Err(last_err
            .unwrap_or_else(|| AiError::Router("all router fallback attempts failed".to_string())))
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
        if self.home.db_path().exists() {
            if let Ok(db) = self.home.open_db() {
                if let Ok(rows) = db.list_router_health() {
                    let now = Utc::now();
                    if let Some(h) = rows
                        .iter()
                        .find(|r| r.provider == route.provider && r.model == route.model)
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
                    let _ = db.record_router_success(&route.provider, &route.model, lat_ms, false);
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
                let action = classify_failure(&err);
                let err_code = failure_code(&err);
                if let Ok(db) = self.home.open_db() {
                    if action == FailureAction::FailoverRecordHealth {
                        let _ = db.record_router_failure(
                            &route.provider,
                            &route.model,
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
        if base_req.requires_tools_or_images()
            && !api_provider_spec(&route.provider).is_some_and(|s| s.supports_tools_and_images)
        {
            return Err(AiError::UnsupportedCapability {
                provider: "router",
                message: format!(
                    "provider '{}' does not support structured tools or image inputs; route to openai, anthropic, openrouter, deepseek, lmstudio, llama-cpp, vllm, or openai-compat",
                    route.provider
                ),
            });
        }
        let effective_acct_override = base_req
            .managed_account_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let force_system_acct =
            effective_acct_override.is_some_and(|s| s.eq_ignore_ascii_case("system"));
        let mut req = base_req.clone();
        req.model = Some(route.model.clone());
        req.timeout_secs = Some(remaining.as_secs().max(1));

        let timeout = remaining.max(Duration::from_millis(100));
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .max_idle_connections(0)
            .max_idle_connections_per_host(0)
            .redirects(0)
            .build();
        let ai = AiRouter::with_claude_bin(&self.claude_bin)
            .with_home(self.home.clone())
            .with_agent_bins(self.agent_bins.clone());

        match route.provider.as_str() {
            "mock" => {
                req.dry_run = true;
                req.provider = Some(ProviderKind::Mock);
                ai.complete(&req)
            }
            "claude-cli" => {
                if force_system_acct {
                    req.profile_dir = None;
                } else {
                    let accounts = self.home.load_accounts_file().map_err(|e| {
                        AiError::Router(format!("failed to load accounts.json: {e}"))
                    })?;
                    let acct_sel = effective_acct_override.or(route.managed_account.as_deref());
                    req.profile_dir = self.resolve_profile_dir_for_route(
                        CliAgentKind::Claude,
                        acct_sel,
                        base_req.profile_dir.as_deref(),
                        &accounts,
                    )?;
                }
                req.provider = Some(ProviderKind::ClaudeCli);
                ai.complete(&req)
            }
            "agy-cli" | "codex-cli" | "jeo-cli" | "gemini-cli" | "opencode-cli" | "pi-cli"
            | "grok-acp" | "cursor-acp" | "copilot-acp" | "kimi-acp" | "kiro-acp" | "goose-acp"
            | "hermes-acp" | "qwen-code-acp" | "cline-acp" | "droid-acp" | "devin-acp" => {
                let kind = CliAgentKind::from_provider_name(&route.provider)
                    .expect("known cli/acp agent provider");
                if force_system_acct {
                    req.profile_dir = None;
                } else {
                    let accounts = self.home.load_accounts_file().map_err(|e| {
                        AiError::Router(format!("failed to load accounts.json: {e}"))
                    })?;
                    let acct_sel = effective_acct_override.or(route.managed_account.as_deref());
                    req.profile_dir = self.resolve_profile_dir_for_route(
                        kind,
                        acct_sel,
                        base_req.profile_dir.as_deref(),
                        &accounts,
                    )?;
                }
                req.provider = Some(ProviderKind::from_cli_agent(kind));
                req.orca_account = route.orca_account.clone();
                req.agent_role = route.role;
                ai.complete(&req)
            }
            "anthropic" => {
                let base = self.resolve_route_base_url("anthropic", route.base_url.as_deref())?;
                self.verify_url("anthropic", &base)?;
                let (key, _) = self
                    .resolve_route_api_key_for_base(
                        "anthropic",
                        route.api_key_env.as_deref(),
                        Some(&base),
                    )?
                    .ok_or_else(|| {
                        AiError::Router(
                            "missing origin-bound key or env var for provider 'anthropic'"
                                .to_string(),
                        )
                    })?;
                ai.complete_anthropic_with_target(&agent, &req, &base, &key)
                    .map_err(|e| scrub_ai_error(e, &key))
            }
            "openai" => {
                let base = self.resolve_route_base_url("openai", route.base_url.as_deref())?;
                self.verify_url("openai", &base)?;
                let (key, _) = self
                    .resolve_route_api_key_for_base(
                        "openai",
                        route.api_key_env.as_deref(),
                        Some(&base),
                    )?
                    .ok_or_else(|| {
                        AiError::Router(
                            "missing origin-bound key or env var for provider 'openai'".to_string(),
                        )
                    })?;
                ai.complete_openai_with_target(&agent, &req, &base, &key)
                    .map_err(|e| scrub_ai_error(e, &key))
            }
            "gemini" => {
                let base = self.resolve_route_base_url("gemini", route.base_url.as_deref())?;
                self.verify_url("gemini", &base)?;
                let (key, _) = self
                    .resolve_route_api_key_for_base(
                        "gemini",
                        route.api_key_env.as_deref(),
                        Some(&base),
                    )?
                    .ok_or(AiError::MissingApiKey("GEMINI_API_KEY", "gemini"))?;
                ai.complete_gemini_with_target(&agent, &req, &base, &key)
                    .map_err(|e| scrub_ai_error(e, &key))
            }
            "openrouter" => {
                let base = self.resolve_route_base_url("openrouter", route.base_url.as_deref())?;
                self.verify_url("openrouter", &base)?;
                let (key, _) = self
                    .resolve_route_api_key_for_base(
                        "openrouter",
                        route.api_key_env.as_deref(),
                        Some(&base),
                    )?
                    .ok_or_else(|| {
                        AiError::Router(
                            "missing origin-bound key or env var for provider 'openrouter'"
                                .to_string(),
                        )
                    })?;
                ai.complete_openrouter_with_target(&agent, &req, &base, &key)
                    .map_err(|e| scrub_ai_error(e, &key))
            }
            "deepseek" => {
                let base = self.resolve_route_base_url("deepseek", route.base_url.as_deref())?;
                self.verify_url("deepseek", &base)?;
                let (key, _) = self
                    .resolve_route_api_key_for_base(
                        "deepseek",
                        route.api_key_env.as_deref(),
                        Some(&base),
                    )?
                    .ok_or(AiError::MissingApiKey("DEEPSEEK_API_KEY", "deepseek"))?;
                ai.complete_openai_compat_with_target(
                    &agent,
                    &req,
                    ProviderKind::DeepSeek,
                    "deepseek",
                    &base,
                    Some(&key),
                )
                .map_err(|e| scrub_ai_error(e, &key))
            }
            p if api_provider_supports_local(p) && p != "ollama" => {
                let spec = api_provider_spec(p).ok_or_else(|| {
                    AiError::Router(format!("unsupported local/compat provider '{p}'"))
                })?;
                let prov_kind = ProviderKind::from_str(spec.name).map_err(AiError::Router)?;
                let prov_label = spec.name;
                let allow_keyless_default = spec.name != "openai-compat";
                let base = self.resolve_route_base_url(prov_label, route.base_url.as_deref())?;
                let allow_local = self.resolve_provider_allow_local(prov_label);
                self.verify_url_with_local(prov_label, &base, allow_local)?;
                let key_opt = self
                    .resolve_route_api_key_for_base(
                        prov_label,
                        route.api_key_env.as_deref(),
                        Some(&base),
                    )?
                    .map(|(k, _)| k);
                if key_opt.is_none() && !allow_keyless_default && !allow_local {
                    return Err(AiError::MissingApiKey("OPENAI_COMPAT_API_KEY", prov_label));
                }
                let res = ai.complete_openai_compat_with_target(
                    &agent,
                    &req,
                    prov_kind,
                    prov_label,
                    &base,
                    key_opt.as_deref(),
                );
                match (res, key_opt.as_deref()) {
                    (Err(e), Some(k)) => Err(scrub_ai_error(e, k)),
                    (other, _) => other,
                }
            }
            "ollama" => {
                let base = self.resolve_route_base_url("ollama", route.base_url.as_deref())?;
                self.verify_url("ollama", &base)?;
                ai.complete_ollama_with_target(&agent, &req, &base)
            }
            other => Err(AiError::Router(format!(
                "unsupported route provider '{other}'"
            ))),
        }
    }
}

fn is_account_in_cooldown(entry: &ManagedAccountEntry, now: DateTime<Utc>) -> bool {
    entry
        .cooldown_until
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .is_some_and(|dt| dt.with_timezone(&Utc) > now)
}

fn resolve_attempt_account_id(
    kind: CliAgentKind,
    route_managed_account: Option<&str>,
    accounts: Option<&ManagedAccountsFile>,
) -> Option<String> {
    if let Some(sel) = route_managed_account
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if sel.eq_ignore_ascii_case("system") {
            return None;
        }
        return accounts
            .and_then(|f| {
                f.accounts
                    .iter()
                    .find(|a| a.agent == kind && (a.id == sel || a.label.eq_ignore_ascii_case(sel)))
                    .map(|a| a.id.clone())
            })
            .or_else(|| Some(sel.to_string()));
    }
    accounts.and_then(|f| {
        f.accounts
            .iter()
            .find(|a| a.agent == kind && a.active)
            .map(|a| a.id.clone())
    })
}

fn is_rotation_trigger_error(err: &AiError) -> Option<&'static str> {
    classify_cooldown_trigger_error(err)
}

fn is_local_route(route: &ProviderRouteEntry) -> bool {
    (api_provider_supports_local(&route.provider) && route.provider != "openai-compat")
        || (route.profiles.contains(&RouterProfile::Local)
            && !api_provider_is_strict_pinned(&route.provider))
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
            | "pi-cli" | "anthropic" | "deepseek" => 0,
            p if p.ends_with("-acp") => 0,
            p if api_provider_is_openai_compat_wire(p) && !api_provider_supports_local(p) => 1,
            "openai-compat" => 1,
            "gemini" => 2,
            p if api_provider_supports_local(p) => 3,
            _ => 4,
        },
        TaskKind::Reasoning => match route.provider.as_str() {
            "agy-cli" | "anthropic" | "claude-cli" | "codex-cli" | "jeo-cli" | "deepseek" => 0,
            p if p.ends_with("-acp") => 0,
            "gemini" | "gemini-cli" | "openai" | "openrouter" | "openai-compat" => 1,
            p if api_provider_supports_local(p) => 2,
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

fn classify_failure(err: &AiError) -> FailureAction {
    match err {
        AiError::HttpStatus {
            status,
            message,
            context_overflow,
            ..
        } => match *status {
            401 | 402 | 403 | 404 | 408 | 429 | 500 | 502 | 503 | 504 | 529 => {
                FailureAction::FailoverRecordHealth
            }
            400 => {
                if *context_overflow || is_context_overflow_raw(message) {
                    FailureAction::BadRequestCheckContext
                } else {
                    FailureAction::StopNoRetry
                }
            }
            _ => FailureAction::StopNoRetry,
        },
        AiError::Timeout { .. } | AiError::Http { .. } => FailureAction::FailoverRecordHealth,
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
        | AiError::BadResponse { .. }
        | AiError::UnsupportedCapability { .. }
        | AiError::Router(_) => FailureAction::StopNoRetry,
    }
}

fn failure_code(err: &AiError) -> String {
    match err {
        AiError::HttpStatus { status, .. } => format!("http_{status}"),
        AiError::Timeout { .. } => "timeout".to_string(),
        AiError::Http { .. } => "transport_error".to_string(),
        AiError::Cli { .. } => "cli_error".to_string(),
        AiError::NotInstalled { .. } => "not_installed".to_string(),
        AiError::NotAuthenticated { .. } => "not_authenticated".to_string(),
        AiError::MissingApiKey(_, _) => "missing_api_key".to_string(),
        AiError::NoProviderConfigured(_) => "no_provider".to_string(),
        AiError::BadResponse { .. } => "bad_response".to_string(),
        AiError::UnsupportedCapability { .. } => "unsupported_capability".to_string(),
        AiError::Router(_) => "router_error".to_string(),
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

    fn read_http_request(stream: &mut std::net::TcpStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        while Instant::now() < deadline {
            let rres = {
                let _io_read = crate::test_http_spawn_rwlock()
                    .read()
                    .unwrap_or_else(|e| e.into_inner());
                stream.read(&mut tmp)
            };
            match rres {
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
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e)
                    if cfg!(target_os = "macos")
                        && e.raw_os_error() == Some(9)
                        && stream.peer_addr().is_ok() =>
                {
                    let rem = deadline.saturating_duration_since(Instant::now());
                    if rem.is_zero() {
                        break;
                    }
                    thread::sleep(rem.min(Duration::from_millis(5)));
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                Err(_) => break,
            }
        }
    }

    fn spawn_mock_http(
        responses: Vec<(u16, &'static str, String)>,
    ) -> (String, Arc<Mutex<usize>>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(Mutex::new(0usize));
        let count_c = Arc::clone(&count);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<()>(0);
        let handle = thread::spawn(move || {
            let _ = ready_tx.send(());
            for (status, reason, body) in responses {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::Interrupted
                                    | std::io::ErrorKind::ConnectionAborted
                                    | std::io::ErrorKind::ConnectionReset
                                    | std::io::ErrorKind::WouldBlock
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => return,
                    }
                };
                read_http_request(&mut stream);
                *count_c.lock().unwrap() += 1;
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let _ = stream.set_read_timeout(Some(Duration::from_millis(2000)));
                let mut drain = [0u8; 256];
                while matches!(stream.read(&mut drain), Ok(n) if n > 0) {}
            }
        });
        let _ = ready_rx.recv();
        (format!("http://{addr}"), count, handle)
    }

    struct TempDirGuard(std::path::PathBuf);

    impl std::ops::Deref for TempDirGuard {
        type Target = std::path::Path;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl AsRef<std::path::Path> for TempDirGuard {
        fn as_ref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_temp_home(prefix: &str) -> (TempDirGuard, BotHome) {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-router-test-{prefix}-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        (TempDirGuard(dir), home)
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
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<()>(0);
        thread::spawn(move || {
            let _ = ready_tx.send(());
            let mut stream = loop {
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::Interrupted
                                | std::io::ErrorKind::ConnectionAborted
                                | std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::WouldBlock
                        ) =>
                    {
                        continue;
                    }
                    Err(_) => return,
                }
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            read_http_request(&mut stream);
            *count_c.lock().unwrap() += 1;
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if stream.write_all(resp.as_bytes()).is_ok() {
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let _ = stream.set_read_timeout(Some(Duration::from_millis(2000)));
                let mut drain = [0u8; 256];
                while matches!(stream.read(&mut drain), Ok(n) if n > 0) {}
            }
        });
        let _ = ready_rx.recv();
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
            assert!(msg.contains("auth login"), "dry_run={dry_run}: {msg}");
            assert!(msg.contains("sync-router"), "dry_run={dry_run}: {msg}");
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
            allow_local: false,
            key_origin: canonical_url_origin("https://api.openai.com"),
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
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<()>(0);
        let server = thread::spawn(move || {
            let _ = ready_tx.send(());
            for _ in 0..2 {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::Interrupted
                                    | std::io::ErrorKind::ConnectionAborted
                                    | std::io::ErrorKind::ConnectionReset
                                    | std::io::ErrorKind::WouldBlock
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => return,
                    }
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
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
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let _ = stream.set_read_timeout(Some(Duration::from_millis(2000)));
                let mut drain = [0u8; 256];
                while matches!(stream.read(&mut drain), Ok(n) if n > 0) {}
            }
        });
        let _ = ready_rx.recv();

        home.upsert_provider_credential(jeo_bot_types::ProviderCredentialEntry {
            provider: "openai-compat".to_string(),
            auth_source: jeo_bot_types::ApiAuthSource::StoredKey,
            api_key: Some(stored_key.to_string()),
            api_key_env: None,
            base_url: Some(base_url.clone()),
            default_model: "custom-vault-model".to_string(),
            enabled: true,
            allow_local: true,
            key_origin: canonical_url_origin(&base_url),
            updated_at: String::new(),
        })
        .unwrap();

        // (a) SmartRouterProvider completion with zero env vars
        let r_vault = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(BTreeMap::new());
        let mut route = make_route(
            "openai-compat",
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
        base_only_env.insert("OPENAI_COMPAT_BASE_URL".to_string(), base_url);
        let direct_ai = AiRouter::new()
            .with_home(home)
            .with_test_loopback(true)
            .with_test_env(base_only_env);
        assert!(direct_ai.has_any_configured_api_provider());
        let resp2 = direct_ai
            .complete(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "ping2".into(),
                provider: Some(ProviderKind::OpenAiCompat),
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
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<()>(0);
        let server = thread::spawn(move || {
            let _ = ready_tx.send(());
            let mut stream = loop {
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::Interrupted
                                | std::io::ErrorKind::ConnectionAborted
                                | std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::WouldBlock
                        ) =>
                    {
                        continue;
                    }
                    Err(_) => return,
                }
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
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
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(2000)));
            let mut drain = [0u8; 256];
            while matches!(stream.read(&mut drain), Ok(n) if n > 0) {}
        });
        let _ = ready_rx.recv();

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

    #[cfg(unix)]
    #[test]
    fn wave2_acp_mock_adapter_scrubs_env_and_exposes_capabilities() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, _home) = make_temp_home("wave2-acp");
        let shim = dir.join("mock-grok");
        let script = r#"#!/usr/bin/env python3
import json, os, sys
if sys.argv[1:] == ["--version"]:
    print("grok-mock 1.0.0")
    sys.exit(0)
if sys.argv[1:] == ["models"]:
    print('{"data":[{"id":"grok-4-custom","name":"Grok 4 Custom"}]}')
    sys.exit(0)
if os.environ.get("ANTHROPIC_API_KEY") or os.environ.get("OPENAI_API_KEY"):
    print("LEAKED_SECRET_ENV")
    sys.exit(2)
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    mid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1}}), flush=True)
    elif method == "session/new":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"s-wave2-acp","model":"grok-4-custom"}}), flush=True)
    elif method == "session/prompt":
        assert msg.get("params", {}).get("sessionId") == "s-wave2-acp"
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"text":"acp-reply-ok","model":"grok-4-custom"}}), flush=True)
        sys.exit(0)
"#;
        fs::write(&shim, script).unwrap();
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).unwrap();

        let bins = AgentBinaryOverrides::all_missing(dir.join("missing").to_string_lossy())
            .with_bin(CliAgentKind::Grok, shim.to_string_lossy().to_string());
        let caps = CliAgentKind::Grok.session_capabilities();
        assert_eq!(caps.protocol, "acp-jsonrpc-stdio");
        let mgr = AgentLoginManager::new(bins);
        let resp = mgr
            .execute_chat(
                CliAgentKind::Grok,
                &ChatRequest {
                    bot_slug: "dev".into(),
                    user_prompt: "ping acp".into(),
                    model: Some("grok-4-custom".into()),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.provider, ProviderKind::GrokAcp);
        assert_eq!(resp.text, "acp-reply-ok");
        assert_eq!(resp.model, "grok-4-custom");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave2_origin_bound_key_never_leaks_to_mismatched_origin() {
        let (dir, home) = make_temp_home("wave2-origin-bind");
        let secret = "sk-proj-BOUNDORIGINSECRET998877";
        home.upsert_provider_credential(jeo_bot_types::ProviderCredentialEntry {
            provider: "openai".to_string(),
            auth_source: jeo_bot_types::ApiAuthSource::StoredKey,
            api_key: Some(secret.to_string()),
            api_key_env: None,
            base_url: Some("https://api.openai.com/v1".to_string()),
            default_model: "gpt-4o-mini".to_string(),
            enabled: true,
            allow_local: false,
            key_origin: canonical_url_origin("https://api.openai.com"),
            updated_at: String::new(),
        })
        .unwrap();

        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(BTreeMap::new());
        // Matching origin releases key
        assert!(router
            .resolve_route_api_key_for_base("openai", None, Some("https://api.openai.com/v1"))
            .unwrap()
            .is_some());
        // Different origin MUST NOT release stored key
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let other_url = format!("http://127.0.0.1:{}/v1", addr.port());
        drop(listener);
        assert!(
            router
                .resolve_route_api_key_for_base("openai", None, Some(&other_url))
                .unwrap()
                .is_none(),
            "stored key must never be released to a different origin"
        );
        let direct = AiRouter::new()
            .with_home(home)
            .with_test_loopback(true)
            .with_test_env(BTreeMap::new());
        let (k, _, _) = direct
            .resolve_api_provider_runtime("openai", None, Some(&other_url))
            .unwrap();
        assert!(
            k.is_none(),
            "direct runtime leaked key to mismatched origin"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave2_keyless_local_providers_and_unsupported_capability_error() {
        let (dir, home) = make_temp_home("wave2-local-cap");
        let (u_ok, c_ok, h_ok) = spawn_mock_http(vec![(200, "OK", openai_ok("lmstudio-ok"))]);
        home.upsert_provider_credential(jeo_bot_types::ProviderCredentialEntry {
            provider: "openai-compat".to_string(),
            auth_source: jeo_bot_types::ApiAuthSource::Local,
            api_key: None,
            api_key_env: None,
            base_url: Some(u_ok.clone()),
            default_model: "local-qwen".to_string(),
            enabled: true,
            allow_local: true,
            key_origin: None,
            updated_at: String::new(),
        })
        .unwrap();
        let router = SmartRouterProvider::new(home.clone())
            .with_test_loopback(true)
            .with_test_env(BTreeMap::new());
        let cfg = RouterConfig {
            routes: vec![make_route(
                "lmstudio",
                "local-qwen",
                Some(u_ok),
                1,
                CostTier::Free,
                32_768,
            )],
            ..Default::default()
        };
        let (resp, _) = router
            .complete_with_config(
                &cfg,
                &ChatRequest {
                    bot_slug: "dev".into(),
                    user_prompt: "hi local".into(),
                    timeout_secs: Some(5),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp.provider, ProviderKind::LmStudio);
        assert_eq!(resp.text, "lmstudio-ok");
        assert_eq!(*c_ok.lock().unwrap(), 1);
        let _ = h_ok.join();

        // Text-only routes must fail explicitly with UnsupportedCapability when tools/images present.
        let text_only_cfg = RouterConfig {
            routes: vec![make_route(
                "ollama",
                "llama3.2",
                Some("http://127.0.0.1:11434".into()),
                1,
                CostTier::Free,
                32_768,
            )],
            ..Default::default()
        };
        let router_ol = SmartRouterProvider::new(home)
            .with_test_loopback(true)
            .with_test_env(BTreeMap::new())
            .with_test_probes(Some(false), Some(true));
        let err = router_ol
            .complete_with_config(
                &text_only_cfg,
                &ChatRequest {
                    bot_slug: "dev".into(),
                    user_prompt: "use tool".into(),
                    tools: vec![crate::ToolDefinition {
                        name: "calc".into(),
                        description: Some("add".into()),
                        input_schema: serde_json::json!({"type":"object"}),
                    }],
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            matches!(err, AiError::UnsupportedCapability { .. }),
            "expected UnsupportedCapability, got {err:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
