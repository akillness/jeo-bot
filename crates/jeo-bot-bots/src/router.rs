//! Smart router orchestration, setup environment detection (boolean-only),
//! and `router` management helpers on `BotOrchestrator`.

use crate::{BotOrchestrator, BotsError};
use chrono::{DateTime, Utc};
use jeo_bot_ai::{
    default_route_for_provider, probe_claude_cli, probe_ollama_reachable, AiError, ChatRequest,
    ChatResponse, ClaudeCliStatus, ProviderKind, SmartRouterProvider, DEFAULT_OLLAMA_HOST,
    DEFAULT_OLLAMA_PROBE_TIMEOUT_MS,
};
use jeo_bot_policy::{
    clamp_fallback_hops, validate_env_var_name, validate_provider_base_url, validate_router_config,
    validate_router_model_name, validate_router_provider_name, MAX_ROUTER_FALLBACK_HOPS,
    ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS,
};
use jeo_bot_types::{
    AgentAuthStatus, ApiAuthSource, ApiProviderStatus, CliAgentKind, CostTier, LoginRouterSnapshot,
    ProviderRouteEntry, RouteDecision, RouterAuditRow, RouterConfig, RouterProfile,
    RoutingStrategy, ThinkingLevel,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::str::FromStr;
use std::time::{Duration, Instant};

const ROUTER_CONFIG_LEASE_TTL_MS: i64 = 30_000;
const ROUTER_CONFIG_LEASE_WAIT_SECS: u64 = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupDetectionReport {
    pub home_exists: bool,
    pub router_configured: bool,
    pub claude_cli: ClaudeCliStatus,
    pub env_keys_present: BTreeMap<String, bool>,
    pub ollama_host_env_set: bool,
    pub ollama_reachable: bool,
    #[serde(default)]
    pub llama_cpp_reachable: bool,
    #[serde(default)]
    pub vllm_reachable: bool,
    pub discord_env_present: BTreeMap<String, bool>,
    pub slack_env_present: BTreeMap<String, bool>,
    pub suggested_providers: Vec<String>,
    #[serde(default)]
    pub cli_agents: Vec<AgentAuthStatus>,
    #[serde(default)]
    pub orca_available: bool,
    #[serde(default)]
    pub stored_credentials_present: BTreeMap<String, bool>,
    #[serde(default)]
    pub api_providers: Vec<ApiProviderStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credentials_vault_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterRouteStatus {
    pub provider: String,
    pub model: String,
    pub enabled: bool,
    pub available: bool,
    pub availability_reason: String,
    pub priority: u32,
    pub cost_tier: CostTier,
    pub max_context_tokens: u32,
    pub cooldown_secs: u64,
    pub profiles: Vec<RouterProfile>,
    pub consecutive_failures: u32,
    pub in_cooldown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_latency_ms: Option<u64>,
    pub total_requests: u64,
    pub total_fallbacks: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterStatusReport {
    pub configured: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<RoutingStrategy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_profile: Option<RouterProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_thinking: Option<ThinkingLevel>,
    pub max_fallback_hops: u32,
    pub total_routes: usize,
    pub available_routes: usize,
    pub routes: Vec<RouterRouteStatus>,
    #[serde(default)]
    pub recent_audit: Vec<RouterAuditRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterTestResult {
    pub dry_run: bool,
    pub decision: RouteDecision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<ChatResponse>,
}

#[derive(Debug, Clone)]
pub struct AddRouteParams {
    pub provider: String,
    pub model: String,
    pub profiles: Vec<RouterProfile>,
    pub priority: Option<u32>,
    pub cost_tier: Option<CostTier>,
    pub api_key_env: Option<String>,
    pub base_url: Option<String>,
    pub max_context_tokens: Option<u32>,
    pub cooldown_secs: Option<u64>,
}

fn env_present(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

impl BotOrchestrator {
    fn enabled_routes(&self) -> Vec<ProviderRouteEntry> {
        let cfg = self.home.load_router_config().ok().flatten();
        let routes = cfg.map(|c| c.routes).unwrap_or_default();
        routes.into_iter().filter(|r| r.enabled).collect()
    }

    /// Whether a bot without a fixed AI would find none, going by the same places as
    /// `complete_chat`. `None` when only a login check could tell; this starts none.
    pub(crate) fn no_ai_connected(&self, logins: Option<&LoginRouterSnapshot>) -> Option<bool> {
        let routes = self.enabled_routes();
        // What cannot be read counts as connected: the attempt then says what is wrong.
        let other_than_an_agent = if routes.is_empty() {
            self.ai.has_any_ready_cloud_api_provider().unwrap_or(true)
                || self.ai.has_configured_local_api_provider().unwrap_or(true)
        } else {
            let kinds = routes.iter().map(|r| ProviderKind::from_str(&r.provider));
            kinds.flatten().any(|kind| match kind {
                ProviderKind::Anthropic
                | ProviderKind::OpenAi
                | ProviderKind::Gemini
                | ProviderKind::OpenRouter => self.may_have_api_key(kind),
                kind => kind.cli_agent().is_none(),
            })
        };
        if other_than_an_agent {
            return Some(false);
        }
        let asked = |agent: CliAgentKind| {
            routes.is_empty() || routes.iter().any(|r| r.provider == agent.provider_name())
        };
        let accounts = self.home.load_accounts_file().unwrap_or_default().accounts;
        if accounts.iter().any(|a| a.last_logged_in && asked(a.agent)) {
            return Some(false);
        }
        let ready = |a: &AgentAuthStatus| a.logged_in && a.supports_chat && asked(a.agent);
        logins.map(|snap| !snap.agents.iter().any(ready))
    }

    /// A model without its provider can end as "no AI" although one is connected.
    fn or_unnamed_ai(&self, req: &ChatRequest, error: AiError) -> BotsError {
        let model = match (&error, &req.model) {
            (AiError::NoProviderConfigured(_), Some(model)) => model,
            _ => return error.into(),
        };
        let logins = self.auth_status(false, req.claude_config_dir.as_deref());
        if self.no_ai_connected(Some(&logins)) != Some(false) {
            return error.into();
        }
        BotsError::InvalidArg(format!(
            "nothing says which AI runs the model '{model}'; name it too with \
             `jbs edit {} --provider <name>` (`jbs provider list` shows the names)",
            req.bot_slug
        ))
    }

    /// Check the logins once when nothing was ever set up, because a newcomer has to hear that
    /// no AI is connected before the first request fails. Every other home skips this wait.
    pub(crate) fn look_for_a_first_ai(&self) {
        let known = self.runtime_hub().team.recent_logins().is_some();
        if !known && self.enabled_routes().is_empty() && self.no_ai_connected(None).is_none() {
            let _ = self.auth_status(false, None);
        }
    }

    pub(crate) fn complete_chat(&self, req: &ChatRequest) -> Result<ChatResponse, BotsError> {
        let should_use_router = if req.provider == Some(ProviderKind::Router) {
            true
        } else if req.provider.is_none() && req.model.is_none() {
            // M3: Treat a router.json with zero enabled routes as unconfigured for neutral Auto fallback.
            let has_cfg = self
                .home
                .load_router_config()?
                .is_some_and(|cfg| cfg.routes.iter().any(|r| r.enabled));
            if req.dry_run {
                has_cfg && req.router_profile.is_some()
            } else {
                has_cfg
            }
        } else {
            false
        };
        if should_use_router {
            let mut router = SmartRouterProvider::new(self.home.clone())
                .with_agent_bins(self.binary_overrides.clone());
            // L4: Surface corrupt jev.json instead of silently running as Off.
            let jev_cfg = self.load_jev_config()?;
            let route_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::RouteModel);
            let mut active_jev: Option<std::sync::Arc<jeo_bot_jev::JevRouter>> = None;
            let shadow_jev = match route_mode {
                jeo_bot_types::JevRuntimeMode::Off => None,
                jeo_bot_types::JevRuntimeMode::Shadow => self.shared_jev_router(&jev_cfg),
                jeo_bot_types::JevRuntimeMode::Advisory
                | jeo_bot_types::JevRuntimeMode::Enforce => {
                    if let Some(jev) = self.shared_jev_router(&jev_cfg) {
                        active_jev = Some(std::sync::Arc::clone(&jev));
                        router = router.with_jev_router(jev);
                    }
                    None
                }
            };
            if let Ok(bot) = self.home.load_bot(&req.bot_slug) {
                if let Some(cap) = bot.thinking {
                    router = router.with_thinking_cap(cap);
                }
            }
            let base_start = Instant::now();
            let complete_res = router.complete(req);
            if let Some(ref jev) = active_jev {
                self.record_router_snapshot(jev);
            }
            if let Some(ref advice) = router.take_last_jev_route_advice() {
                self.record_jev_route_advice_audit(Some(&req.bot_slug), advice);
            }
            let (resp, decision) = complete_res?;
            let base_ms = base_start.elapsed().as_millis() as u64;
            // M4: In Shadow mode, NEVER alter routing/thinking — only log comparison to jev_shadow_log.
            if let Some(ref jev) = shadow_jev {
                if req.router_profile.is_none() {
                    let jev_start = Instant::now();
                    let advice = jeo_bot_jev::jev_route_model(
                        jev,
                        &req.user_prompt,
                        &req.bot_slug,
                        Instant::now() + Duration::from_millis(300),
                    );
                    let jev_ms = jev_start.elapsed().as_millis() as u64;
                    self.record_router_snapshot(jev);
                    self.record_jev_route_advice_audit(Some(&req.bot_slug), &advice);
                    let base_choice = decision.profile.as_str();
                    let jev_choice = advice.profile.as_str();
                    let agreement = base_choice == jev_choice;
                    if let Ok(kg) = self.open_kg() {
                        let _ = kg.record_jev_shadow(
                            &req.bot_slug,
                            "route_model",
                            base_choice,
                            jev_choice,
                            agreement,
                            base_ms,
                            jev_ms,
                            if advice.fallback_used { 0.5 } else { 0.85 },
                            advice.tier.as_str(),
                        );
                    }
                }
            }
            Ok(resp)
        } else {
            // Neutral ExecutionMode::Auto fallback (L4 + N2):
            // 1. If a ready cloud API/env provider exists, invoke it (also surfacing corrupt vault errors, L1).
            // 2. Otherwise check configured Ollama + logged-in chat-capable OAuth CLI agents.
            //    - If an OAuth agent exists: skip slow/unreachable Ollama and fall back cleanly to OAuth (L4).
            //    - If NO other real provider exists: call AiRouter directly so a healthy-but-slow Ollama
            //      returns a real reply and a stopped/unreachable Ollama returns a real error (never Mock, N2).
            if req.provider.is_none() && req.model.is_none() && !req.dry_run {
                let has_ready_cloud = self.ai.has_any_ready_cloud_api_provider()?;
                if has_ready_cloud {
                    return Ok(self.ai.complete(req)?);
                }
                let has_local = self.ai.has_configured_local_api_provider()?;
                let snap = self.auth_status(false, req.claude_config_dir.as_deref());
                // An agent can be signed in to a service that has none of its models; it comes
                // after those that surely have one.
                let has_model = |a: &AgentAuthStatus| a.models.iter().any(|m| m.available);
                let mut signed_in: Vec<_> = snap.agents.iter().collect();
                signed_in.retain(|a| a.logged_in && a.supports_chat);
                signed_in.sort_by_key(|a| !has_model(a));
                let ready = || signed_in.iter().copied();
                // Agents with tools may only answer the owner. When nothing else could
                // answer either, picking one of them yields the readable refusal.
                let picked = ready()
                    .find(|a| {
                        jeo_bot_ai::chat_provider_allowed(req.origin, a.agent.provider_name())
                    })
                    .or_else(|| ready().next().filter(|_| !has_local));
                if let Some(agent_st) = picked {
                    if has_local {
                        if let Some(local_kind) =
                            self.ai.first_reachable_local_api_provider_for_auto()?
                        {
                            let mut local_req = req.clone();
                            local_req.provider = Some(local_kind);
                            match self.ai.complete(&local_req) {
                                Ok(resp) => return Ok(resp),
                                Err(jeo_bot_ai::AiError::Http {
                                    provider: "ollama" | "llama-cpp" | "vllm",
                                    ..
                                }) => {}
                                Err(err) => return Err(err.into()),
                            }
                        }
                    }
                    let mut eff_req = req.clone();
                    eff_req.provider = Some(ProviderKind::from_cli_agent(agent_st.agent));
                    if eff_req.model.is_none() {
                        eff_req.model = agent_st.default_model.clone();
                    }
                    return Ok(self.ai.complete(&eff_req)?);
                }
                return Ok(self.ai.complete(req)?);
            }
            self.ai
                .complete(req)
                .map_err(|e| self.or_unnamed_ai(req, e))
        }
    }

    pub fn detect_local_environment(
        &self,
        probe_ollama: bool,
        claude_config_dir: Option<&str>,
    ) -> SetupDetectionReport {
        let claude_cli = if let Some(bin) = self
            .binary_overrides
            .bins
            .get(&jeo_bot_types::CliAgentKind::Claude)
        {
            jeo_bot_ai::probe_claude_cli_with_bin(bin, claude_config_dir)
        } else {
            probe_claude_cli(claude_config_dir)
        };
        let mut env_keys_present = BTreeMap::new();
        for key in [
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "GEMINI_API_KEY",
            "OPENROUTER_API_KEY",
            "LLAMA_CPP_API_KEY",
            "VLLM_API_KEY",
        ] {
            env_keys_present.insert(key.to_string(), env_present(key));
        }
        let ollama_host_env_set = env_present("OLLAMA_HOST");
        let ollama_reachable = if probe_ollama {
            let host = std::env::var("OLLAMA_HOST")
                .ok()
                .map(|v| jeo_bot_ai::normalize_ollama_host(&v))
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| DEFAULT_OLLAMA_HOST.to_string());
            probe_ollama_reachable(&host, DEFAULT_OLLAMA_PROBE_TIMEOUT_MS)
        } else {
            false
        };

        let mut discord_env_present = BTreeMap::new();
        for key in [
            "DISCORD_WEBHOOK_URL",
            "DISCORD_BOT_TOKEN",
            "DISCORD_PUBLIC_KEY",
        ] {
            discord_env_present.insert(key.to_string(), env_present(key));
        }
        let mut slack_env_present = BTreeMap::new();
        for key in [
            "SLACK_WEBHOOK_URL",
            "SLACK_BOT_TOKEN",
            "SLACK_SIGNING_SECRET",
        ] {
            slack_env_present.insert(key.to_string(), env_present(key));
        }

        let login_snap = self.auth_status(false, claude_config_dir);
        let (api_providers, credentials_vault_error) =
            match self.try_list_api_providers(probe_ollama) {
                Ok(list) => (list, None),
                Err(e) => (
                    Vec::new(),
                    Some(jeo_bot_policy::redact_secrets(&e.to_string()).text),
                ),
            };
        let mut stored_credentials_present = BTreeMap::new();
        for st in &api_providers {
            stored_credentials_present.insert(st.provider.clone(), st.has_stored_key);
        }

        let mut suggested_providers = Vec::new();
        for st in &login_snap.agents {
            if st.logged_in {
                let p = st.agent.provider_name().to_string();
                if !suggested_providers.contains(&p) {
                    suggested_providers.push(p);
                }
            }
        }
        if claude_cli.available
            && claude_cli.logged_in
            && !suggested_providers.iter().any(|p| p == "claude-cli")
        {
            suggested_providers.push("claude-cli".to_string());
        }
        for st in &api_providers {
            if st.available && !suggested_providers.contains(&st.provider) {
                suggested_providers.push(st.provider.clone());
            }
        }
        if ollama_reachable && !suggested_providers.iter().any(|p| p == "ollama") {
            suggested_providers.push("ollama".to_string());
        }

        let llama_cpp_reachable = probe_ollama
            && api_providers
                .iter()
                .any(|p| p.provider == "llama-cpp" && p.available);
        let vllm_reachable = probe_ollama
            && api_providers
                .iter()
                .any(|p| p.provider == "vllm" && p.available);
        let router_configured = self.home.load_router_config().ok().flatten().is_some();

        SetupDetectionReport {
            home_exists: self.home.root.is_dir(),
            router_configured,
            claude_cli,
            env_keys_present,
            ollama_host_env_set,
            ollama_reachable,
            llama_cpp_reachable,
            vllm_reachable,
            discord_env_present,
            slack_env_present,
            suggested_providers,
            cli_agents: login_snap.agents,
            orca_available: login_snap.orca_available,
            stored_credentials_present,
            api_providers,
            credentials_vault_error,
        }
    }

    pub fn build_router_config_from_providers(
        &self,
        strategy: RoutingStrategy,
        providers: &[String],
    ) -> Result<RouterConfig, BotsError> {
        self.build_router_config_from_providers_with_thinking(
            strategy,
            providers,
            ThinkingLevel::Auto,
        )
    }

    pub fn build_router_config_from_providers_with_thinking(
        &self,
        strategy: RoutingStrategy,
        providers: &[String],
        default_thinking: ThinkingLevel,
    ) -> Result<RouterConfig, BotsError> {
        let creds = self.home.load_provider_credentials().unwrap_or_default();
        let mut routes = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (idx, raw) in providers.iter().enumerate() {
            let norm = validate_router_provider_name(raw)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            if !seen.insert(norm.clone()) {
                continue;
            }
            let mut entry = default_route_for_provider(&norm).ok_or_else(|| {
                BotsError::InvalidArg(format!("unsupported router provider '{norm}'"))
            })?;
            if let Some(cred) = creds.providers.get(&norm).filter(|e| e.enabled) {
                if !cred.default_model.trim().is_empty() {
                    entry.model = cred.default_model.clone();
                }
                if cred.base_url.is_some() {
                    entry.base_url = cred.base_url.clone();
                }
                entry.api_key_env = if matches!(
                    cred.auth_source,
                    ApiAuthSource::StoredKey | ApiAuthSource::Local
                ) {
                    None
                } else {
                    cred.api_key_env.clone().or(entry.api_key_env)
                };
            }
            entry.priority = ((idx + 1) as u32) * 10;
            routes.push(entry);
        }
        if routes.is_empty() {
            return Err(BotsError::InvalidArg(
                "at least one provider route is required".to_string(),
            ));
        }
        let cfg = RouterConfig {
            version: 1,
            strategy,
            default_profile: RouterProfile::Default,
            default_thinking,
            max_fallback_hops: MAX_ROUTER_FALLBACK_HOPS,
            default_timeout_secs: None,
            routes,
            updated_at: String::new(),
        };
        validate_router_config(&cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        Ok(cfg)
    }

    fn router_config_lease_key(&self) -> Result<String, BotsError> {
        let canon =
            std::fs::canonicalize(&self.home.root).unwrap_or_else(|_| self.home.root.clone());
        Ok(format!("router-config:{}", canon.to_string_lossy()))
    }

    pub(crate) fn with_router_config_lease<T, F>(&self, op: F) -> Result<T, BotsError>
    where
        F: FnOnce() -> Result<T, BotsError>,
    {
        self.home.init()?;
        let db = self.home.open_db()?;
        let lease_key = self.router_config_lease_key()?;
        let deadline = Instant::now() + Duration::from_secs(ROUTER_CONFIG_LEASE_WAIT_SECS);
        let mut attempt = 0u64;
        loop {
            match db.try_acquire_lease(&lease_key, ROUTER_CONFIG_LEASE_TTL_MS) {
                Ok(true) => {
                    let _guard = crate::LeaseGuard::new(&db, lease_key);
                    return op();
                }
                Ok(false) => {
                    if db.is_lease_held_by_current_thread_for_db(&lease_key)
                        || Instant::now() >= deadline
                    {
                        return Err(BotsError::InvalidArg(
                            "router config is busy (timed out acquiring router-config lease)"
                                .to_string(),
                        ));
                    }
                    attempt = attempt.wrapping_add(1);
                    let tid_hash = {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        std::thread::current().id().hash(&mut h);
                        attempt.hash(&mut h);
                        h.finish()
                    };
                    let jitter_ms = 10 + (tid_hash % 26);
                    std::thread::sleep(Duration::from_millis(jitter_ms));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub fn router_init(
        &self,
        strategy: RoutingStrategy,
        providers: &[String],
        force: bool,
    ) -> Result<RouterConfig, BotsError> {
        self.router_init_with_thinking(strategy, providers, ThinkingLevel::Auto, force)
    }

    pub fn router_init_with_thinking(
        &self,
        strategy: RoutingStrategy,
        providers: &[String],
        default_thinking: ThinkingLevel,
        force: bool,
    ) -> Result<RouterConfig, BotsError> {
        let cfg = self.build_router_config_from_providers_with_thinking(
            strategy,
            providers,
            default_thinking,
        )?;
        self.with_router_config_lease(|| {
            if !force && self.home.router_config_path().exists() {
                return Err(BotsError::InvalidArg(
                    "router.json already exists; pass --force to overwrite".to_string(),
                ));
            }
            Ok(self.home.save_router_config(&cfg)?)
        })
    }

    pub fn router_show(&self) -> Result<RouterConfig, BotsError> {
        self.home.load_router_config()?.ok_or_else(|| {
            BotsError::InvalidArg(
                "router.json is not configured; run `jbs setup` or `jbs router init`".to_string(),
            )
        })
    }

    pub fn router_add(&self, params: AddRouteParams) -> Result<RouterConfig, BotsError> {
        let norm_provider = validate_router_provider_name(&params.provider)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        validate_router_model_name(&params.model)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if let Some(ref env_name) = params.api_key_env {
            validate_env_var_name("api_key_env", env_name)?;
        }
        if let Some(ref url) = params.base_url {
            validate_provider_base_url(&norm_provider, url)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        }
        let base_default = default_route_for_provider(&norm_provider);
        let uses_vault_stored_or_local = self
            .home
            .load_provider_credentials()
            .ok()
            .and_then(|f| f.providers.get(&norm_provider).cloned())
            .is_some_and(|e| {
                e.enabled
                    && (matches!(
                        e.auth_source,
                        jeo_bot_types::ApiAuthSource::StoredKey
                            | jeo_bot_types::ApiAuthSource::Local
                    ) || e.has_stored_key())
            });
        let entry = ProviderRouteEntry {
            provider: norm_provider.clone(),
            model: params.model.trim().to_string(),
            api_key_env: params.api_key_env.or_else(|| {
                if uses_vault_stored_or_local {
                    None
                } else {
                    base_default.as_ref().and_then(|d| d.api_key_env.clone())
                }
            }),
            base_url: params
                .base_url
                .or_else(|| base_default.as_ref().and_then(|d| d.base_url.clone())),
            cost_tier: params.cost_tier.unwrap_or_else(|| {
                base_default
                    .as_ref()
                    .map_or(CostTier::Medium, |d| d.cost_tier)
            }),
            max_context_tokens: params.max_context_tokens.unwrap_or_else(|| {
                base_default
                    .as_ref()
                    .map_or(128_000, |d| d.max_context_tokens)
            }),
            priority: params
                .priority
                .unwrap_or_else(|| base_default.as_ref().map_or(100, |d| d.priority)),
            enabled: true,
            cooldown_secs: params
                .cooldown_secs
                .unwrap_or(ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS),
            profiles: if params.profiles.is_empty() {
                vec![RouterProfile::Default]
            } else {
                params.profiles
            },
            agent: jeo_bot_types::CliAgentKind::from_provider_name(&norm_provider),
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
        };

        self.with_router_config_lease(|| {
            let mut cfg = self.home.load_router_config()?.unwrap_or_default();
            cfg.max_fallback_hops = clamp_fallback_hops(cfg.max_fallback_hops);
            if let Some(existing) = cfg
                .routes
                .iter_mut()
                .find(|r| r.provider == entry.provider && r.model == entry.model)
            {
                *existing = entry;
            } else {
                cfg.routes.push(entry);
            }
            Ok(self.home.save_router_config(&cfg)?)
        })
    }

    pub fn router_remove(&self, provider: &str, model: &str) -> Result<RouterConfig, BotsError> {
        let norm_provider = validate_router_provider_name(provider)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        self.with_router_config_lease(|| {
            let mut cfg = self.router_show()?;
            let before = cfg.routes.len();
            cfg.routes
                .retain(|r| !(r.provider == norm_provider && r.model == model.trim()));
            if cfg.routes.len() == before {
                return Err(BotsError::InvalidArg(format!(
                    "route '{norm_provider}/{model}' not found in router.json"
                )));
            }
            Ok(self.home.save_router_config(&cfg)?)
        })
    }

    pub fn router_test(
        &self,
        prompt: &str,
        profile: Option<RouterProfile>,
        dry_run: bool,
        timeout_secs: Option<u64>,
        claude_config_dir: Option<&str>,
    ) -> Result<RouterTestResult, BotsError> {
        let router = SmartRouterProvider::new(self.home.clone());
        let cfg = router.load_config_or_err()?;
        if dry_run {
            let (decision, _exec) =
                router.plan_routes(&cfg, prompt, profile, true, claude_config_dir)?;
            return Ok(RouterTestResult {
                dry_run: true,
                decision,
                response: None,
            });
        }
        let (resp, decision) = router.complete_with_config(
            &cfg,
            &ChatRequest {
                bot_slug: "router-test".to_string(),
                system_prompt: String::new(),
                user_prompt: prompt.to_string(),
                model: None,
                provider: Some(ProviderKind::Router),
                thinking: None,
                dry_run: false,
                mock_replies: BTreeMap::new(),
                claude_config_dir: claude_config_dir.map(str::to_string),
                profile_dir: None,
                workspace: None,
                timeout_secs,
                messages: None,
                max_tokens: None,
                temperature: None,
                router_profile: profile,
                agent_role: None,
                orca_account: None,
                require_agent_login_even_in_dry_run: false,
                progress_tx: None,
                ..ChatRequest::default()
            },
        )?;
        Ok(RouterTestResult {
            dry_run: false,
            decision,
            response: Some(resp),
        })
    }

    pub fn router_status(
        &self,
        probe_ollama: bool,
        audit_limit: usize,
        claude_config_dir: Option<&str>,
    ) -> Result<RouterStatusReport, BotsError> {
        let Some(cfg) = self.home.load_router_config()? else {
            return Ok(RouterStatusReport {
                configured: false,
                strategy: None,
                default_profile: None,
                default_thinking: None,
                max_fallback_hops: MAX_ROUTER_FALLBACK_HOPS,
                total_routes: 0,
                available_routes: 0,
                routes: Vec::new(),
                recent_audit: Vec::new(),
            });
        };
        let (health_rows, recent_audit) = if self.home.db_path().exists() {
            let db = self.home.open_db()?;
            (
                db.list_router_health().unwrap_or_default(),
                db.list_router_audit(audit_limit).unwrap_or_default(),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        let health_map: BTreeMap<(String, String), _> = health_rows
            .into_iter()
            .map(|r| ((r.provider.clone(), r.model.clone()), r))
            .collect();
        let router = SmartRouterProvider::new(self.home.clone());
        let mut claude_cache = None;
        let mut ollama_cache = BTreeMap::new();
        let now = Utc::now();

        let mut routes = Vec::with_capacity(cfg.routes.len());
        let mut available_routes = 0usize;
        for r in &cfg.routes {
            let (available, availability_reason) = router.is_route_available(
                r,
                &mut claude_cache,
                &mut ollama_cache,
                probe_ollama,
                claude_config_dir,
            );
            if available {
                available_routes += 1;
            }
            let h = health_map.get(&(r.provider.clone(), r.model.clone()));
            let cooldown_until = h.and_then(|row| row.cooldown_until.clone());
            let in_cooldown = cooldown_until
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .is_some_and(|dt| dt.with_timezone(&Utc) > now);
            routes.push(RouterRouteStatus {
                provider: r.provider.clone(),
                model: r.model.clone(),
                enabled: r.enabled,
                available,
                availability_reason,
                priority: r.priority,
                cost_tier: r.cost_tier,
                max_context_tokens: r.max_context_tokens,
                cooldown_secs: r.cooldown_secs,
                profiles: r.profiles.clone(),
                consecutive_failures: h.map_or(0, |row| row.consecutive_failures),
                in_cooldown,
                cooldown_until: if in_cooldown { cooldown_until } else { None },
                last_error_code: h.and_then(|row| row.last_error_code.clone()),
                last_latency_ms: h.and_then(|row| row.last_latency_ms),
                total_requests: h.map_or(0, |row| row.total_requests),
                total_fallbacks: h.map_or(0, |row| row.total_fallbacks),
            });
        }

        Ok(RouterStatusReport {
            configured: true,
            strategy: Some(cfg.strategy),
            default_profile: Some(cfg.default_profile),
            default_thinking: Some(cfg.default_thinking),
            max_fallback_hops: cfg.max_fallback_hops,
            total_routes: routes.len(),
            available_routes,
            routes,
            recent_audit,
        })
    }

    pub fn router_reset_health(&self, provider: Option<&str>) -> Result<usize, BotsError> {
        let norm = match provider {
            Some(p) => Some(
                validate_router_provider_name(p)
                    .map_err(|e| BotsError::InvalidArg(e.to_string()))?,
            ),
            None => None,
        };
        if !self.home.db_path().exists() {
            return Ok(0);
        }
        let db = self.home.open_db()?;
        Ok(db.reset_router_health(norm.as_deref())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::{random_hex, BotHome};
    use std::fs;
    use std::thread;

    #[test]
    fn router_add_12_parallel_threads_preserves_all_routes() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-router-par-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();

        let mut handles = Vec::new();
        for i in 1..=12u32 {
            let h = home.clone();
            handles.push(thread::spawn(move || {
                let orch = BotOrchestrator::new(h);
                orch.router_add(AddRouteParams {
                    provider: "openai".to_string(),
                    model: format!("m{i}"),
                    profiles: vec![RouterProfile::Default],
                    priority: Some(i * 10),
                    cost_tier: Some(CostTier::Low),
                    api_key_env: Some("OPENAI_API_KEY".to_string()),
                    base_url: None,
                    max_context_tokens: Some(128_000),
                    cooldown_secs: Some(60),
                })
                .unwrap();
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        let orch = BotOrchestrator::new(home);
        let cfg = orch.router_show().unwrap();
        assert_eq!(cfg.routes.len(), 12);
        for i in 1..=12u32 {
            let want = format!("m{i}");
            assert!(
                cfg.routes
                    .iter()
                    .any(|r| r.provider == "openai" && r.model == want),
                "missing route openai/{want}"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn router_model_guard_blocks_explicit_flags_clears_on_edit_and_supports_legacy_bot() {
        use crate::{AskOptions, CreateBotParams, EditBotParams};
        use jeo_bot_types::AccessMode;

        let dir =
            std::env::temp_dir().join(format!("jeo-bot-router-n1-{}", random_hex(6).unwrap()));
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());

        // Configure a mock router route so dry_run and live router asks succeed deterministically.
        orch.router_init(RoutingStrategy::Priority, &["mock".to_string()], true)
            .unwrap();

        // (a) create with provider=router + model=opus rejected
        let err_create = orch
            .create_bot(CreateBotParams {
                name: "bad".into(),
                slug: Some("bad".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: Some("opus".into()),
                provider: Some("router".into()),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
                thinking: None,
                template_id: None,
                soul: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
            })
            .unwrap_err();
        assert!(err_create.to_string().contains("--profile"), "{err_create}");

        // (b) edit --provider router clears previously saved model; router + model rejected; --model '' clears
        orch.create_bot(CreateBotParams {
            name: "cc".into(),
            slug: Some("cc".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
            model: Some("opus".into()),
            provider: Some("claude-cli".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // Explicit ask --provider router --model opus is rejected
        let err_ask = orch
            .ask(
                "cc",
                "hi",
                &AskOptions {
                    provider: Some(ProviderKind::Router),
                    model: Some("opus".into()),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err_ask.to_string().contains("--profile"), "{err_ask}");

        // ask --provider router on a claude-cli bot with saved model=opus succeeds (clears saved model)
        let resp_override = orch
            .ask(
                "cc",
                "hi",
                &AskOptions {
                    provider: Some(ProviderKind::Router),
                    dry_run: false,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(resp_override.provider, ProviderKind::Mock);
        assert!(resp_override.router_trace.is_some());

        // edit --provider router + --model opus rejected
        let err_edit = orch
            .edit_bot(
                "cc",
                EditBotParams {
                    provider: Some("router".into()),
                    model: Some("opus".into()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err_edit.to_string().contains("--profile"), "{err_edit}");

        // edit --provider router without --model clears saved model
        let edited = orch
            .edit_bot(
                "cc",
                EditBotParams {
                    provider: Some("router".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(edited.provider.as_deref(), Some("router"));
        assert_eq!(edited.model, None);

        // edit --model '' clears model on any bot
        let mut with_m = orch
            .edit_bot(
                "cc",
                EditBotParams {
                    provider: Some("claude-cli".into()),
                    model: Some("sonnet".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(with_m.model.as_deref(), Some("sonnet"));
        with_m = orch
            .edit_bot(
                "cc",
                EditBotParams {
                    model: Some("".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(with_m.model, None);

        // (c) legacy bot.json with provider="router" + saved model="opus" succeeds in ask (live + dry_run)
        let mut legacy = edited;
        legacy.model = Some("opus".into());
        home.save_bot(&legacy).unwrap();

        let resp_dry = orch
            .ask(
                "cc",
                "hi",
                &AskOptions {
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(resp_dry.dry_run);
        assert!(resp_dry.router_trace.is_some());

        let resp_live = orch.ask("cc", "hi", &AskOptions::default()).unwrap();
        assert_eq!(resp_live.provider, ProviderKind::Mock);
        assert!(resp_live.router_trace.is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parallel_auth_sync_and_router_add_preserve_all_routes() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-router-race-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        orch.router_init(RoutingStrategy::Priority, &["mock".to_string()], true)
            .unwrap();

        let empty_bins =
            crate::AgentBinaryOverrides::default().with_orca_bin("/nonexistent-orca-bin");
        let handles: Vec<_> = (0..6)
            .map(|i| {
                let h = home.clone();
                let bins = empty_bins.clone();
                std::thread::spawn(move || {
                    let o = BotOrchestrator::new(h);
                    if i % 2 == 0 {
                        o.router_add(AddRouteParams {
                            provider: "openai".into(),
                            model: format!("gpt-test-{i}"),
                            api_key_env: None,
                            base_url: None,
                            cost_tier: None,
                            max_context_tokens: None,
                            priority: None,
                            cooldown_secs: None,
                            profiles: vec![],
                        })
                        .unwrap();
                    } else {
                        o.auth_sync_router_with_bins(&bins, None).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let cfg = home.load_router_config().unwrap().unwrap();
        assert!(cfg.routes.iter().any(|r| r.provider == "mock"));
        for i in [0, 2, 4] {
            let expected = format!("gpt-test-{i}");
            assert!(
                cfg.routes
                    .iter()
                    .any(|r| r.provider == "openai" && r.model == expected),
                "missing route {expected} in {:?}",
                cfg.routes
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn router_add_leaves_api_key_env_none_when_stored_key_exists() {
        use jeo_bot_types::{ApiAuthSource, ProviderCredentialEntry, ProviderCredentialsFile};

        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-router-stored-key-{}",
            random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let mut creds = ProviderCredentialsFile::default();
        creds.providers.insert(
            "openai".into(),
            ProviderCredentialEntry {
                provider: "openai".into(),
                auth_source: ApiAuthSource::StoredKey,
                api_key: Some("sk-stored-vault-key-1234".into()),
                api_key_env: None,
                base_url: None,
                default_model: "gpt-4o-mini".into(),
                enabled: true,
                updated_at: String::new(),
            },
        );
        home.save_provider_credentials(&creds).unwrap();
        let orch = BotOrchestrator::new(home.clone());
        let cfg = orch
            .router_add(AddRouteParams {
                provider: "openai".into(),
                model: "gpt-4o-mini".into(),
                api_key_env: None,
                base_url: None,
                cost_tier: None,
                max_context_tokens: None,
                priority: None,
                cooldown_secs: None,
                profiles: vec![],
            })
            .unwrap();
        let route = cfg
            .routes
            .iter()
            .find(|r| r.provider == "openai" && r.model == "gpt-4o-mini")
            .unwrap();
        assert_eq!(
            route.api_key_env, None,
            "api_key_env should stay None when vault stored key exists"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
