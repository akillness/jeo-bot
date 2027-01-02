//! Unified OAuth + API/local provider & model management on `BotOrchestrator`.

use crate::{BotOrchestrator, BotsError, EditBotParams};
use jeo_bot_ai::{
    ask_openai_compat_models, default_route_for_provider, normalize_openai_compat_base_url,
    probe_cloud_provider_models, probe_ollama_models, probe_openai_compat_models, AiRouter,
    DEFAULT_LOCAL_PROBE_TIMEOUT_MS, DEFAULT_OLLAMA_HOST, DEFAULT_OLLAMA_PROBE_TIMEOUT_MS,
};
use jeo_bot_policy::{
    default_api_key_env_for_provider, redact_secrets, validate_api_key_secret_format,
    validate_api_vault_provider_name, validate_env_var_name, validate_provider_base_url,
    validate_router_config, validate_router_model_name, validate_router_provider_name,
};
use jeo_bot_store::now_iso;
use jeo_bot_types::{
    api_provider_default_base_url, api_provider_default_model, api_provider_display_name,
    curated_models_for_api_provider, is_local_api_provider, provider_supports_api_key,
    provider_supports_keyless_local, AgentRole, ApiAuthSource, ApiProviderStatus, CliAgentKind,
    LoginRouterSnapshot, ProviderCredentialEntry, ProviderRouteEntry, RouterConfig, RouterProfile,
    RoutingStrategy, ThinkingLevel, API_PROVIDER_NAMES, DEFAULT_CHOICE_PRIORITY,
};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::hash::BuildHasher;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderListResult {
    pub oauth_providers: LoginRouterSnapshot,
    pub api_providers: Vec<ApiProviderStatus>,
    pub router_configured: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_model: Option<String>,
    pub ready_oauth_count: usize,
    pub ready_api_count: usize,
}

#[derive(Clone, Default)]
pub struct ProviderSetParams {
    pub provider: String,
    pub model: Option<String>,
    pub auth_source: Option<ApiAuthSource>,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    pub base_url: Option<String>,
    pub enabled: Option<bool>,
    pub sync_router: bool,
}

impl fmt::Debug for ProviderSetParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key_repr = if self.api_key.is_some() {
            "[REDACTED]"
        } else {
            "None"
        };
        f.debug_struct("ProviderSetParams")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("auth_source", &self.auth_source)
            .field("api_key", &key_repr)
            .field("api_key_env", &self.api_key_env)
            .field("base_url", &self.base_url)
            .field("enabled", &self.enabled)
            .field("sync_router", &self.sync_router)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSetResult {
    pub provider: ApiProviderStatus,
    pub synced_router: bool,
    pub total_routes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderUnsetResult {
    pub provider: String,
    pub removed_credentials: bool,
    pub removed_routes: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ProviderSelectParams {
    pub provider: String,
    pub model: Option<String>,
    pub bot_slug: Option<String>,
    pub sync_router: bool,
    pub claude_config_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSelectResult {
    pub provider: String,
    pub kind: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_slug: Option<String>,
    pub updated_router: bool,
    pub router_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifiedModelEntry {
    pub provider: String,
    pub kind: String,
    pub id: String,
    pub display_name: String,
    pub source: String,
    pub available: bool,
    pub is_default: bool,
    pub execution_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderModelsResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_filter: Option<String>,
    pub include_all: bool,
    pub count: usize,
    pub models: Vec<UnifiedModelEntry>,
}

/// Safe public result DTO for `provider_test`. Structurally omits `api_key`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderTestResult {
    pub provider: String,
    pub kind: String,
    pub ok: bool,
    pub auth_source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub message: String,
    #[serde(default)]
    pub discovered_models: Vec<String>,
    pub latency_ms: u64,
}

fn non_empty_env(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

fn api_provider_env_ready(provider: &str, custom_env: Option<&str>) -> (Option<String>, bool) {
    if provider == "ollama" {
        return (None, non_empty_env("OLLAMA_HOST"));
    }
    if let Some(env_name) = custom_env.map(str::trim).filter(|s| !s.is_empty()) {
        let ok = non_empty_env(env_name)
            || (provider == "gemini"
                && env_name == "GEMINI_API_KEY"
                && non_empty_env("GOOGLE_API_KEY"));
        return (Some(env_name.to_string()), ok);
    }
    if let Some(def_env) = default_api_key_env_for_provider(provider) {
        let ok =
            non_empty_env(def_env) || (provider == "gemini" && non_empty_env("GOOGLE_API_KEY"));
        let reported =
            if provider == "gemini" && !non_empty_env(def_env) && non_empty_env("GOOGLE_API_KEY") {
                "GOOGLE_API_KEY".to_string()
            } else {
                def_env.to_string()
            };
        return (Some(reported), ok);
    }
    (None, false)
}

fn is_non_default_api_key_env(provider: &str, env_opt: Option<&str>) -> bool {
    env_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some_and(|v| default_api_key_env_for_provider(provider) != Some(v))
}

fn collect_api_models(
    provider: &str,
    default_model: &str,
    router_cfg: Option<&RouterConfig>,
    discovered: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |m: &str| {
        let trimmed = m.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    };
    for m in discovered {
        push(m);
    }
    push(default_model);
    if let Some(cfg) = router_cfg {
        for r in &cfg.routes {
            if r.provider == provider {
                push(&r.model);
            }
        }
    }
    for curated in curated_models_for_api_provider(provider) {
        push(curated);
    }
    out
}

/// A key that its service did not accept when it was tested last.
struct RefusedKey {
    mark: u64,
    reason: String,
}

/// By home folder and provider, as long as this program runs. A file could not tell whether the
/// key was replaced since; here a new key, address or variable has another mark.
fn refused_keys() -> &'static Mutex<BTreeMap<(PathBuf, String), RefusedKey>> {
    static REFUSED: OnceLock<Mutex<BTreeMap<(PathBuf, String), RefusedKey>>> = OnceLock::new();
    REFUSED.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Tells one key and address from another, and is of no use to anybody who wants the key: it is
/// hashed with a secret that only this process has.
fn key_mark(base_url: &str, key: &str) -> u64 {
    static SECRET: OnceLock<RandomState> = OnceLock::new();
    SECRET
        .get_or_init(RandomState::new)
        .hash_one((base_url, key))
}

/// Whether the answer to a test says that the key is wrong. No network, a busy service or a key
/// that may not list the models says nothing about that. Google answers 400 to a wrong key.
fn is_key_refused(provider: &str, message: &str) -> bool {
    let status = |code: u16| message == format!("HTTP {code} from provider '{provider}'");
    status(401) || (provider == "gemini" && status(400))
}

/// Makes `chosen` the default. The others keep their order: by priority, and by place when equal.
pub(crate) fn put_route_first(
    routes: &mut Vec<ProviderRouteEntry>,
    mut chosen: ProviderRouteEntry,
) {
    chosen.priority = DEFAULT_CHOICE_PRIORITY;
    renumber_routes(routes);
    routes.insert(0, chosen);
}

/// The same for an agent that only changes files: it comes first for that work, and the default for
/// messages stays, because this one never answers them.
fn put_coding_route_first(routes: &mut Vec<ProviderRouteEntry>, mut chosen: ProviderRouteEntry) {
    let default = routes
        .iter()
        .position(|r| r.priority == DEFAULT_CHOICE_PRIORITY)
        .map(|at| routes.remove(at));
    renumber_routes(routes);
    routes.splice(0..0, default);
    chosen.priority = DEFAULT_CHOICE_PRIORITY - 1;
    routes.insert(0, chosen);
}

fn renumber_routes(routes: &mut [ProviderRouteEntry]) {
    routes.sort_by_key(|r| r.priority);
    for (pos, r) in routes.iter_mut().enumerate() {
        r.priority = ((pos + 1) as u32).saturating_mul(10);
    }
}

impl BotOrchestrator {
    /// Keep what a test said about this key. `failure`: why it failed.
    fn note_key_test(&self, provider: &str, base_url: &str, key: &str, failure: Option<&str>) {
        let at = (self.home.root.clone(), provider.to_string());
        let mut refused = refused_keys().lock().unwrap_or_else(|e| e.into_inner());
        match failure {
            None => {
                refused.remove(&at);
            }
            Some(reason) if is_key_refused(provider, reason) => {
                let mark = key_mark(base_url, key);
                let reason = reason.to_string();
                refused.insert(at, RefusedKey { mark, reason });
            }
            Some(_) => {}
        }
    }

    /// Why the key that would be used now is known not to work.
    fn refused_reason(&self, provider: &str) -> Option<String> {
        let at = (self.home.root.clone(), provider.to_string());
        let refused = || refused_keys().lock().unwrap_or_else(|e| e.into_inner());
        let (mark, reason) = refused().get(&at).map(|k| (k.mark, k.reason.clone()))?;
        let ai = AiRouter::new().with_home(self.home.clone());
        let (key, base_url, _) = ai.resolve_api_provider_runtime(provider, None, None).ok()?;
        if key.is_some_and(|key| key_mark(&base_url, &key) == mark) {
            return Some(reason);
        }
        // Another key by now. Its own test may have been faster.
        let mut refused = refused();
        if refused.get(&at).is_some_and(|k| k.mark == mark) {
            refused.remove(&at);
        }
        None
    }

    /// Every provider with a key or an address, and whether it can answer as far as is known. A
    /// key that was refused in its last test does not work, also when the page is loaded anew.
    pub fn try_list_api_providers(
        &self,
        probe_local: bool,
    ) -> Result<Vec<ApiProviderStatus>, BotsError> {
        let mut list = self.api_providers_as_set_up(probe_local)?;
        for status in list.iter_mut().filter(|s| s.kind == "api" && s.available) {
            if let Some(reason) = self.refused_reason(&status.provider) {
                status.available = false;
                status.availability_reason = Some(reason);
            }
        }
        Ok(list)
    }

    /// The same, only from the settings: enough to choose a provider or to write its routes.
    pub(crate) fn api_providers_as_set_up(
        &self,
        probe_local: bool,
    ) -> Result<Vec<ApiProviderStatus>, BotsError> {
        let creds = self.home.load_provider_credentials()?;
        let router_cfg = self.home.load_router_config().ok().flatten();
        let mut out = Vec::with_capacity(API_PROVIDER_NAMES.len());

        for prov in API_PROVIDER_NAMES {
            let entry = creds.providers.get(prov);
            let default_base = api_provider_default_base_url(prov).to_string();
            let base_url = entry
                .and_then(|e| e.base_url.clone())
                .map(|s| match prov {
                    "ollama" => jeo_bot_ai::normalize_ollama_host(&s),
                    "llama-cpp" | "vllm" => normalize_openai_compat_base_url(&s),
                    _ => s,
                })
                .or_else(|| match prov {
                    "ollama" => std::env::var("OLLAMA_HOST")
                        .ok()
                        .map(|s| jeo_bot_ai::normalize_ollama_host(&s))
                        .filter(|s| !s.is_empty())
                        .filter(|u| validate_provider_base_url("ollama", u).is_ok()),
                    "llama-cpp" => std::env::var("LLAMA_CPP_BASE_URL")
                        .ok()
                        .map(|s| normalize_openai_compat_base_url(&s))
                        .filter(|s| !s.is_empty())
                        .filter(|u| validate_provider_base_url("llama-cpp", u).is_ok()),
                    "vllm" => std::env::var("VLLM_BASE_URL")
                        .ok()
                        .map(|s| normalize_openai_compat_base_url(&s))
                        .filter(|s| !s.is_empty())
                        .filter(|u| validate_provider_base_url("vllm", u).is_ok()),
                    _ => None,
                });
            let router_model = router_cfg.as_ref().and_then(|cfg| {
                cfg.routes
                    .iter()
                    .find(|r| r.provider == prov)
                    .map(|r| r.model.clone())
            });
            let default_model = entry
                .map(|e| e.default_model.clone())
                .filter(|m| !m.trim().is_empty())
                .or(router_model)
                .unwrap_or_else(|| api_provider_default_model(prov).to_string());
            let has_stored_key = entry.is_some_and(ProviderCredentialEntry::has_stored_key);
            let enabled = entry.is_none_or(|e| e.enabled);
            let custom_env = entry.and_then(|e| e.api_key_env.as_deref());
            let (api_key_env, env_key_present) = api_provider_env_ready(prov, custom_env);
            let mut discovered_models = Vec::new();

            let (kind, configured, auth_source, available, availability_reason) = if prov
                == "ollama"
            {
                let enabled = entry.is_none_or(|e| e.enabled);
                let host = base_url.as_deref().unwrap_or(DEFAULT_OLLAMA_HOST);
                let host_ok = validate_provider_base_url("ollama", host).is_ok();
                let reachable = if !enabled || !host_ok {
                    false
                } else if probe_local {
                    let (ok, models) = probe_ollama_models(host, DEFAULT_OLLAMA_PROBE_TIMEOUT_MS);
                    discovered_models = models;
                    ok
                } else {
                    false
                };
                let is_cfg = entry.is_some() || env_key_present || reachable;
                let (avail, reason) = if !enabled {
                    (false, "disabled".to_string())
                } else if !host_ok {
                    (false, "ollama base_url rejected by SSRF policy".to_string())
                } else if probe_local {
                    if reachable {
                        (true, "ollama reachable".to_string())
                    } else if entry.is_some() || env_key_present {
                        (false, "ollama configured but unreachable".to_string())
                    } else {
                        (false, "ollama unreachable".to_string())
                    }
                } else if entry.is_some() || env_key_present {
                    (true, "ollama configured (probe skipped)".to_string())
                } else {
                    (false, "ollama not configured (probe skipped)".to_string())
                };
                (
                    "local".to_string(),
                    is_cfg,
                    if is_cfg {
                        "local".to_string()
                    } else {
                        "none".to_string()
                    },
                    avail,
                    Some(reason),
                )
            } else if matches!(prov, "llama-cpp" | "vllm") {
                let base_env_var = if prov == "llama-cpp" {
                    "LLAMA_CPP_BASE_URL"
                } else {
                    "VLLM_BASE_URL"
                };
                let base_env_set = non_empty_env(base_env_var);
                let effective_host = base_url.as_deref().unwrap_or(default_base.as_str());
                let host_ok = validate_provider_base_url(prov, effective_host).is_ok();
                let explicit_local = entry.is_some_and(|e| e.auth_source == ApiAuthSource::Local);
                let is_remote = jeo_bot_policy::parse_http_url_host(effective_host)
                    .is_some_and(|(_, h, _)| !jeo_bot_policy::is_exact_loopback_host(&h));
                let probe_key = if !enabled || explicit_local {
                    None
                } else {
                    // A stored key is bound to the origin it was saved for; `effective_host` may
                    // come from `*_BASE_URL` instead, and must not receive that key.
                    entry
                        .filter(|e| {
                            jeo_bot_policy::base_url_origin_key(&default_base, Some(effective_host))
                                == jeo_bot_policy::base_url_origin_key(
                                    &default_base,
                                    e.base_url.as_deref(),
                                )
                        })
                        .and_then(|e| e.api_key.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| {
                            api_key_env
                                .as_deref()
                                .filter(|env_name| {
                                    !is_remote
                                        || jeo_bot_policy::is_allowed_remote_env_var(prov, env_name)
                                })
                                .and_then(|env_name| std::env::var(env_name).ok())
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                        })
                };
                let reachable = if !enabled || !host_ok {
                    false
                } else if probe_local {
                    let (ok, models) = probe_openai_compat_models(
                        prov,
                        effective_host,
                        probe_key.as_deref(),
                        DEFAULT_LOCAL_PROBE_TIMEOUT_MS,
                    );
                    discovered_models = models;
                    ok
                } else {
                    false
                };
                let is_cfg = entry.is_some()
                    || base_env_set
                    || (!explicit_local && env_key_present)
                    || reachable;
                let explicit_env_missing = entry
                    .is_some_and(|e| e.auth_source == ApiAuthSource::EnvVar)
                    && !env_key_present;
                let auth_src = if explicit_local {
                    "local"
                } else if has_stored_key {
                    "stored_key"
                } else if entry.is_some_and(|e| e.auth_source == ApiAuthSource::EnvVar)
                    || env_key_present
                {
                    "env_var"
                } else if is_cfg {
                    "local"
                } else {
                    "none"
                };
                let (avail, reason) = if !enabled {
                    (false, "disabled".to_string())
                } else if !host_ok {
                    (false, format!("{prov} base_url rejected by SSRF policy"))
                } else if explicit_env_missing {
                    (
                        false,
                        format!(
                            "missing api key env {}",
                            api_key_env
                                .as_deref()
                                .or_else(|| default_api_key_env_for_provider(prov))
                                .unwrap_or("API_KEY")
                        ),
                    )
                } else if probe_local {
                    if reachable {
                        (true, format!("{prov} reachable"))
                    } else if entry.is_some() || base_env_set || env_key_present {
                        (false, format!("{prov} configured but unreachable"))
                    } else {
                        (false, format!("{prov} unreachable"))
                    }
                } else if entry.is_some() || base_env_set || env_key_present {
                    (true, format!("{prov} configured (probe skipped)"))
                } else {
                    (false, format!("{prov} not configured (probe skipped)"))
                };
                (
                    "local".to_string(),
                    is_cfg,
                    auth_src.to_string(),
                    avail,
                    Some(reason),
                )
            } else {
                let is_cfg = has_stored_key || env_key_present || entry.is_some();
                let auth_src = if has_stored_key {
                    "stored_key"
                } else if env_key_present {
                    "env_var"
                } else if let Some(e) = entry {
                    e.auth_source.as_str()
                } else {
                    "none"
                };
                let (avail, reason) = if !enabled {
                    (false, "disabled".to_string())
                } else if has_stored_key {
                    (true, "stored key in credentials.json".to_string())
                } else if env_key_present {
                    (
                        true,
                        format!(
                            "api key env {} set",
                            api_key_env.as_deref().unwrap_or("API_KEY")
                        ),
                    )
                } else {
                    (
                        false,
                        format!(
                            "missing stored key or env {}",
                            api_key_env
                                .as_deref()
                                .or_else(|| default_api_key_env_for_provider(prov))
                                .unwrap_or("API_KEY")
                        ),
                    )
                };
                (
                    "api".to_string(),
                    is_cfg,
                    auth_src.to_string(),
                    avail,
                    Some(reason),
                )
            };

            let models = collect_api_models(
                prov,
                &default_model,
                router_cfg.as_ref(),
                &discovered_models,
            );
            out.push(ApiProviderStatus {
                provider: prov.to_string(),
                display_name: api_provider_display_name(prov).to_string(),
                kind,
                configured,
                auth_source,
                has_stored_key,
                api_key_env,
                env_key_present,
                base_url,
                default_base_url: default_base,
                default_model,
                enabled,
                available,
                supports_api_key: provider_supports_api_key(prov),
                supports_keyless_local: provider_supports_keyless_local(prov),
                availability_reason,
                models,
                updated_at: entry
                    .map(|e| e.updated_at.clone())
                    .filter(|s| !s.is_empty()),
            });
        }
        Ok(out)
    }

    pub fn list_api_providers(&self, probe_ollama: bool) -> Vec<ApiProviderStatus> {
        self.try_list_api_providers(probe_ollama)
            .unwrap_or_default()
    }

    pub fn provider_list(
        &self,
        refresh_oauth: bool,
        probe_ollama: bool,
        claude_config_dir: Option<&str>,
    ) -> Result<ProviderListResult, BotsError> {
        let oauth_providers = self
            .auth_status(refresh_oauth, claude_config_dir)
            .sanitized();
        let api_providers = self.try_list_api_providers(probe_ollama)?;
        let router_cfg = self.home.load_router_config().ok().flatten();
        let primary_route = router_cfg.as_ref().and_then(|c| {
            c.routes
                .iter()
                .filter(|r| r.enabled)
                .min_by_key(|r| r.priority)
        });
        let ready_oauth_count = oauth_providers.logged_in_agents.len();
        let ready_api_count = api_providers.iter().filter(|p| p.available).count();

        Ok(ProviderListResult {
            oauth_providers,
            api_providers,
            router_configured: router_cfg.is_some(),
            primary_provider: primary_route.map(|r| r.provider.clone()),
            primary_model: primary_route.map(|r| r.model.clone()),
            ready_oauth_count,
            ready_api_count,
        })
    }

    pub fn provider_set(&self, params: ProviderSetParams) -> Result<ProviderSetResult, BotsError> {
        let norm = validate_api_vault_provider_name(&params.provider)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        // Validate explicit inputs before taking leases or touching disk (M2).
        let explicit_model = params
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|m| {
                validate_router_model_name(m).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                Ok::<String, BotsError>(m.to_string())
            })
            .transpose()?;
        let explicit_base_url_opt = match params.base_url.as_deref() {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    Some(None)
                } else {
                    let candidate = if matches!(norm.as_str(), "llama-cpp" | "vllm") {
                        normalize_openai_compat_base_url(trimmed)
                    } else {
                        trimmed.to_string()
                    };
                    validate_provider_base_url(&norm, &candidate)
                        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                    Some(Some(candidate))
                }
            }
            None => None,
        };
        let explicit_key = if norm == "ollama" {
            if params.api_key.is_some() || params.api_key_env.is_some() {
                return Err(BotsError::InvalidArg(
                    "ollama is a local provider and does not accept api_key or api_key_env"
                        .to_string(),
                ));
            }
            None
        } else {
            params
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(validate_api_key_secret_format)
                .transpose()
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?
        };
        let explicit_env = if norm == "ollama" {
            None
        } else {
            params
                .api_key_env
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|v| {
                    validate_env_var_name("api_key_env", v)?;
                    Ok::<String, BotsError>(v.to_string())
                })
                .transpose()?
        };

        let has_explicit_base_url = explicit_base_url_opt.is_some();
        let has_explicit_api_key_env = explicit_env.is_some();

        let run_inner = || -> Result<(bool, usize), jeo_bot_store::StoreError> {
            let mut file = self.home.load_provider_credentials()?;
            let prev = file.providers.get(&norm);
            let prev_default_model = prev
                .map(|e| e.default_model.trim().to_string())
                .filter(|m| !m.is_empty());
            let base_url = match explicit_base_url_opt.clone() {
                Some(b) => b,
                None => prev.and_then(|e| e.base_url.clone()),
            };
            let discovered_local_model = if explicit_model.is_none()
                && is_local_api_provider(&norm)
                && prev_default_model
                    .as_deref()
                    .is_none_or(|m| m == api_provider_default_model(&norm))
            {
                let probe_url = base_url.as_deref().unwrap_or(match norm.as_str() {
                    "ollama" => "http://127.0.0.1:11434",
                    "vllm" => "http://127.0.0.1:8000/v1",
                    _ => "http://127.0.0.1:8080/v1",
                });
                if norm == "ollama" {
                    let (ok, models) = jeo_bot_ai::probe_ollama_models(probe_url, 1500);
                    ok.then(|| models.into_iter().next()).flatten()
                } else {
                    let (ok, models) = jeo_bot_ai::probe_openai_compat_models(
                        &norm,
                        probe_url,
                        explicit_key.as_deref(),
                        1500,
                    );
                    ok.then(|| models.into_iter().next()).flatten()
                }
            } else {
                None
            };
            let default_model = explicit_model
                .clone()
                .or(discovered_local_model)
                .unwrap_or_else(|| {
                    prev_default_model
                        .clone()
                        .unwrap_or_else(|| api_provider_default_model(&norm).to_string())
                });
            let enabled = params
                .enabled
                .unwrap_or_else(|| prev.is_none_or(|e| e.enabled));

            let entry = if norm == "ollama" {
                ProviderCredentialEntry {
                    provider: norm.clone(),
                    auth_source: ApiAuthSource::Local,
                    api_key: None,
                    api_key_env: None,
                    base_url,
                    default_model,
                    enabled,
                    updated_at: now_iso(),
                }
            } else {
                let default_src = if matches!(norm.as_str(), "llama-cpp" | "vllm") {
                    ApiAuthSource::Local
                } else {
                    ApiAuthSource::EnvVar
                };
                let desired_source = match params.auth_source {
                    Some(src) => src,
                    None if explicit_key.is_some() => ApiAuthSource::StoredKey,
                    None if explicit_env.is_some() => ApiAuthSource::EnvVar,
                    None => prev.map(|e| e.auth_source).unwrap_or(default_src),
                };
                match desired_source {
                    ApiAuthSource::Local => {
                        if !matches!(norm.as_str(), "llama-cpp" | "vllm") {
                            return Err(jeo_bot_store::StoreError::InvalidArg(
                                "cloud API providers cannot use auth_source 'local'".to_string(),
                            ));
                        }
                        if explicit_key.is_some() || explicit_env.is_some() {
                            return Err(jeo_bot_store::StoreError::InvalidArg(
                                "local auth_source does not accept api_key or api_key_env"
                                    .to_string(),
                            ));
                        }
                        ProviderCredentialEntry {
                            provider: norm.clone(),
                            auth_source: ApiAuthSource::Local,
                            api_key: None,
                            api_key_env: None,
                            base_url,
                            default_model,
                            enabled,
                            updated_at: now_iso(),
                        }
                    }
                    ApiAuthSource::StoredKey => {
                        if let Some(p) = prev {
                            if explicit_key.is_none()
                                && jeo_bot_policy::base_url_origin_key(
                                    api_provider_default_base_url(&norm),
                                    base_url.as_deref(),
                                ) != jeo_bot_policy::base_url_origin_key(
                                    api_provider_default_base_url(&norm),
                                    p.base_url.as_deref(),
                                )
                            {
                                return Err(jeo_bot_store::StoreError::InvalidArg(
                                    "changing base_url origin requires re-entering the API key"
                                        .to_string(),
                                ));
                            }
                        }
                        let key_to_store = explicit_key
                            .clone()
                            .or_else(|| prev.and_then(|e| e.api_key.clone()))
                            .ok_or_else(|| {
                                jeo_bot_store::StoreError::InvalidArg(
                                    "stored_key requires an API key (via --api-key-stdin, TTY prompt, or Web UI password field)"
                                        .to_string(),
                                )
                            })?;
                        ProviderCredentialEntry {
                            provider: norm.clone(),
                            auth_source: ApiAuthSource::StoredKey,
                            api_key: Some(key_to_store),
                            api_key_env: None,
                            base_url,
                            default_model,
                            enabled,
                            updated_at: now_iso(),
                        }
                    }
                    ApiAuthSource::EnvVar => {
                        let env_name = explicit_env
                            .clone()
                            .or_else(|| prev.and_then(|e| e.api_key_env.clone()))
                            .or_else(|| {
                                default_api_key_env_for_provider(&norm).map(str::to_string)
                            });
                        if matches!(norm.as_str(), "llama-cpp" | "vllm") {
                            let effective_base = base_url
                                .as_deref()
                                .unwrap_or_else(|| api_provider_default_base_url(&norm));
                            let is_remote = jeo_bot_policy::parse_http_url_host(effective_base)
                                .is_some_and(|(_, h, _)| {
                                    !jeo_bot_policy::is_exact_loopback_host(&h)
                                });
                            if is_remote {
                                if let Some(ref en) = env_name {
                                    if !jeo_bot_policy::is_allowed_remote_env_var(&norm, en) {
                                        return Err(jeo_bot_store::StoreError::InvalidArg(format!(
                                            "non-loopback {norm} endpoint cannot use env var '{en}' (use provider-specific prefix)"
                                        )));
                                    }
                                }
                            }
                        }
                        ProviderCredentialEntry {
                            provider: norm.clone(),
                            auth_source: ApiAuthSource::EnvVar,
                            api_key: None,
                            api_key_env: env_name,
                            base_url,
                            default_model,
                            enabled,
                            updated_at: now_iso(),
                        }
                    }
                }
            };

            // Validate full entry (including raw-secret checks on default_model, base_url, api_key_env) before any write (M2).
            jeo_bot_policy::validate_provider_credential_entry(&entry)?;

            // Pre-build and pre-validate router.json BEFORE committing credentials.json (M2 atomic validation, H1 exact (provider, model) match, N1 retarget default-synced route or prioritize ahead of same-provider default siblings).
            let planned_router = if params.sync_router {
                let mut cfg = self
                    .home
                    .load_router_config()?
                    .unwrap_or_else(RouterConfig::default);
                let retarget_old_model = prev_default_model
                    .as_deref()
                    .filter(|old| *old != entry.default_model.as_str())
                    .map(str::to_string);
                let default_profiles = default_route_for_provider(&norm)
                    .map(|r| r.profiles)
                    .unwrap_or_default();
                let is_default_synced_route = |r: &ProviderRouteEntry| -> bool {
                    r.provider == norm
                        && !is_non_default_api_key_env(&norm, r.api_key_env.as_deref())
                        && (r.profiles.is_empty()
                            || r.profiles == [RouterProfile::Default]
                            || (!default_profiles.is_empty() && r.profiles == default_profiles))
                };
                let apply_entry_to_route = |existing_route: &mut ProviderRouteEntry| {
                    existing_route.enabled = entry.enabled;
                    if has_explicit_base_url || existing_route.base_url.is_none() {
                        existing_route.base_url = entry.base_url.clone();
                    }
                    if has_explicit_api_key_env {
                        existing_route.api_key_env = entry.api_key_env.clone();
                    } else if matches!(norm.as_str(), "llama-cpp" | "vllm")
                        && matches!(
                            entry.auth_source,
                            ApiAuthSource::StoredKey | ApiAuthSource::Local
                        )
                    {
                        existing_route.api_key_env = None;
                    } else if !is_non_default_api_key_env(
                        &norm,
                        existing_route.api_key_env.as_deref(),
                    ) {
                        existing_route.api_key_env = if matches!(
                            entry.auth_source,
                            ApiAuthSource::StoredKey | ApiAuthSource::Local
                        ) {
                            None
                        } else {
                            entry.api_key_env.clone()
                        };
                    }
                };
                if let Some(existing_route) = cfg
                    .routes
                    .iter_mut()
                    .find(|r| r.provider == norm && r.model == entry.default_model)
                {
                    apply_entry_to_route(existing_route);
                } else if let Some(old_idx) = retarget_old_model.as_deref().and_then(|old_m| {
                    cfg.routes
                        .iter()
                        .position(|r| r.model == old_m && is_default_synced_route(r))
                }) {
                    let existing_route = &mut cfg.routes[old_idx];
                    existing_route.model = entry.default_model.clone();
                    apply_entry_to_route(existing_route);
                } else if let Some(mut route) = default_route_for_provider(&norm) {
                    route.model = entry.default_model.clone();
                    route.base_url = entry.base_url.clone();
                    route.enabled = entry.enabled;
                    route.api_key_env = if matches!(
                        entry.auth_source,
                        ApiAuthSource::StoredKey | ApiAuthSource::Local
                    ) {
                        None
                    } else {
                        entry.api_key_env.clone()
                    };
                    if let Some(min_p) = cfg
                        .routes
                        .iter()
                        .filter(|r| {
                            r.provider == norm
                                && (r.profiles.is_empty()
                                    || r.profiles.contains(&RouterProfile::Default))
                        })
                        .map(|r| r.priority)
                        .min()
                    {
                        // To save a new model is not to choose this AI as the default.
                        if min_p > DEFAULT_CHOICE_PRIORITY + 1
                            && !cfg.routes.iter().any(|r| r.priority == min_p - 1)
                        {
                            route.priority = min_p - 1;
                        } else {
                            for existing in &mut cfg.routes {
                                if existing.priority >= min_p {
                                    existing.priority = existing.priority.saturating_add(1);
                                }
                            }
                            route.priority = min_p;
                        }
                    }
                    cfg.routes.push(route);
                }
                validate_router_config(&cfg)?;
                Some(cfg)
            } else {
                None
            };

            file.providers.insert(norm.clone(), entry);
            self.home.save_provider_credentials(&file)?;

            if let Some(cfg) = planned_router {
                let saved = self.home.save_router_config(&cfg)?;
                Ok((true, saved.routes.len()))
            } else {
                let count = self
                    .home
                    .load_router_config()?
                    .map_or(0, |c| c.routes.len());
                Ok((false, count))
            }
        };

        // Strict deadlock-free lease order: router-config lease (outer) -> credentials.lock (inner) (M1).
        let (synced_router, total_routes) = if params.sync_router {
            self.with_router_config_lease(|| {
                self.home
                    .with_provider_credentials_lease(run_inner)
                    .map_err(BotsError::from)
            })?
        } else {
            self.home
                .with_provider_credentials_lease(run_inner)
                .map_err(BotsError::from)?
        };

        let status = self
            .try_list_api_providers(false)?
            .into_iter()
            .find(|p| p.provider == norm)
            .ok_or_else(|| {
                BotsError::InvalidArg("failed to read updated provider status".into())
            })?;

        Ok(ProviderSetResult {
            provider: status,
            synced_router,
            total_routes,
        })
    }

    pub fn provider_unset(
        &self,
        provider: &str,
        sync_router: bool,
    ) -> Result<ProviderUnsetResult, BotsError> {
        let norm = validate_api_vault_provider_name(provider)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let (removed_credentials, _) = self.home.remove_provider_credential(&norm)?;
        let mut removed_routes = 0usize;
        if sync_router {
            let norm_c = norm.clone();
            removed_routes = self.with_router_config_lease(|| {
                if let Some(mut cfg) = self.home.load_router_config()? {
                    let before = cfg.routes.len();
                    cfg.routes.retain(|r| r.provider != norm_c);
                    let removed = before.saturating_sub(cfg.routes.len());
                    if removed > 0 {
                        self.home.save_router_config(&cfg)?;
                    }
                    Ok(removed)
                } else {
                    Ok(0)
                }
            })?;
        }
        Ok(ProviderUnsetResult {
            provider: norm,
            removed_credentials,
            removed_routes,
        })
    }

    /// Takes the mark off the AI that was chosen as the default, so the strategy decides again.
    /// The order stays.
    pub fn router_forget_default(&self) -> Result<(), BotsError> {
        self.with_router_config_lease(|| {
            let Some(mut cfg) = self.home.load_router_config()? else {
                return Ok(());
            };
            let first = cfg.routes.iter().map(|r| r.priority).min();
            if first.is_some_and(|p| p <= DEFAULT_CHOICE_PRIORITY) {
                for r in &mut cfg.routes {
                    r.priority = r.priority.saturating_add(DEFAULT_CHOICE_PRIORITY + 1);
                }
                self.home.save_router_config(&cfg)?;
            }
            Ok(())
        })
    }

    pub fn provider_select(
        &self,
        params: ProviderSelectParams,
    ) -> Result<ProviderSelectResult, BotsError> {
        let norm = validate_router_provider_name(&params.provider)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if norm == "mock" {
            return Err(BotsError::InvalidArg(
                "mock cannot be selected as an active provider; pick a ready OAuth or API provider"
                    .to_string(),
            ));
        }

        let explicit_model = params
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|m| {
                validate_router_model_name(m).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                Ok::<String, BotsError>(m.to_string())
            })
            .transpose()?;

        // M4: Reject selecting a non-CLI API provider for a coding-role bot before touching router.json.
        if let Some(ref slug) = params.bot_slug {
            let bot = self.home.load_bot(slug)?;
            if bot.role == Some(AgentRole::Coding)
                && CliAgentKind::from_provider_name(&norm).is_none()
            {
                return Err(BotsError::InvalidArg(format!(
                    "bot '@{slug}' has role 'coding' and requires a logged-in coding CLI agent (agy, claude, codex, jeo, gemini, opencode, pi, kimi); API provider '{norm}' cannot run coding tasks — select a coding CLI agent or switch the bot role to 'chat' (`jbs edit {slug} --role chat`)"
                )));
            }
        }

        let existing_router = self.home.load_router_config()?;
        let existing_route_model = existing_router.as_ref().and_then(|c| {
            c.routes
                .iter()
                .filter(|r| r.provider == norm)
                .min_by_key(|r| r.priority)
                .map(|r| r.model.clone())
        });

        let mut answers_messages = true;
        let (kind, chosen_model, api_cred_entry) = if let Some(agent) =
            CliAgentKind::from_provider_name(&norm)
        {
            let snap = self.auth_status(false, params.claude_config_dir.as_deref());
            let st = snap.agents.iter().find(|a| a.agent == agent);
            if !st.is_some_and(|a| a.logged_in) {
                return Err(BotsError::InvalidArg(format!(
                        "OAuth provider '{norm}' is not logged in; run `jbs auth login {}` (or configure an API provider via `jbs provider set <provider> ...`)",
                        agent.as_str()
                    )));
            }
            answers_messages = st.is_none_or(|a| a.supports_chat);
            let model = explicit_model
                .or(existing_route_model)
                .or_else(|| st.and_then(|a| a.default_model.clone()))
                .or_else(|| default_route_for_provider(&norm).map(|r| r.model))
                .unwrap_or_else(|| "default".to_string());
            ("oauth".to_string(), model, None)
        } else {
            let creds = self.home.load_provider_credentials()?;
            let cred_entry = creds.providers.get(&norm).cloned();
            let statuses = self.api_providers_as_set_up(false)?;
            let st = statuses.iter().find(|p| p.provider == norm);
            if !st.is_some_and(|s| s.available) {
                let hint = if norm == "ollama" {
                    "start local Ollama or configure it via `jbs provider set ollama --base-url http://127.0.0.1:11434`"
                            .to_string()
                } else if norm == "llama-cpp" {
                    "start llama-server or configure it via `jbs provider set llama-cpp --base-url http://127.0.0.1:8080/v1 --model <id>`"
                        .to_string()
                } else if norm == "vllm" {
                    "start vLLM or configure it via `jbs provider set vllm --base-url http://127.0.0.1:8000/v1 --model <id>`"
                        .to_string()
                } else {
                    format!(
                            "API provider '{norm}' is not configured; run `jbs provider set {norm} --api-key-stdin` or `--api-key-env <VAR>` (or login to an OAuth agent via `jbs auth login <agent>`)"
                        )
                };
                return Err(BotsError::InvalidArg(hint));
            }
            let discovered_select = if explicit_model.is_none() && is_local_api_provider(&norm) {
                let probe_url = cred_entry
                    .as_ref()
                    .and_then(|e| e.base_url.as_deref())
                    .unwrap_or(match norm.as_str() {
                        "ollama" => "http://127.0.0.1:11434",
                        "vllm" => "http://127.0.0.1:8000/v1",
                        _ => "http://127.0.0.1:8080/v1",
                    });
                if norm == "ollama" {
                    let (ok, models) = jeo_bot_ai::probe_ollama_models(probe_url, 1500);
                    ok.then(|| models.into_iter().next()).flatten()
                } else {
                    let key_opt = cred_entry.as_ref().and_then(|e| e.api_key.as_deref());
                    let (ok, models) =
                        jeo_bot_ai::probe_openai_compat_models(&norm, probe_url, key_opt, 1500);
                    ok.then(|| models.into_iter().next()).flatten()
                }
            } else {
                None
            };
            let model = explicit_model
                .or(discovered_select)
                .or_else(|| {
                    cred_entry
                        .as_ref()
                        .map(|e| e.default_model.clone())
                        .filter(|m| !m.trim().is_empty())
                })
                .or(existing_route_model)
                .unwrap_or_else(|| api_provider_default_model(&norm).to_string());
            let kind_label = if is_local_api_provider(&norm) {
                "local"
            } else {
                "api"
            };
            (kind_label.to_string(), model, cred_entry)
        };

        if let Some(ref slug) = params.bot_slug {
            let cli_agent = CliAgentKind::from_provider_name(&norm);
            self.edit_bot(
                slug,
                EditBotParams {
                    provider: Some(norm.clone()),
                    model: Some(chosen_model.clone()),
                    agent: cli_agent,
                    ..Default::default()
                },
            )?;
        }

        let should_update_router = params.bot_slug.is_none() || params.sync_router;
        let mut updated_router = false;
        if should_update_router {
            let norm_c = norm.clone();
            let model_c = chosen_model.clone();
            let cred_c = api_cred_entry.clone();
            self.with_router_config_lease(|| {
                let mut cfg = self
                    .home
                    .load_router_config()?
                    .unwrap_or_else(|| RouterConfig {
                        strategy: RoutingStrategy::TaskAuto,
                        default_profile: RouterProfile::Default,
                        default_thinking: ThinkingLevel::Auto,
                        ..Default::default()
                    });
                // H1: Match strictly by (provider, model) so sibling routes of the same provider stay intact.
                let match_idx = cfg
                    .routes
                    .iter()
                    .position(|r| r.provider == norm_c && r.model == model_c);
                let selected = if let Some(idx) = match_idx {
                    let mut r = cfg.routes.remove(idx);
                    r.enabled = true;
                    if !r.profiles.contains(&RouterProfile::Default) {
                        r.profiles.push(RouterProfile::Default);
                    }
                    if let Some(ref entry) = cred_c {
                        if r.base_url.is_none() {
                            r.base_url = entry.base_url.clone();
                        }
                        if !is_non_default_api_key_env(&norm_c, r.api_key_env.as_deref()) {
                            r.api_key_env = if matches!(
                                entry.auth_source,
                                ApiAuthSource::StoredKey | ApiAuthSource::Local
                            ) {
                                None
                            } else {
                                entry.api_key_env.clone()
                            };
                        }
                    }
                    r
                } else {
                    let mut route = default_route_for_provider(&norm_c).ok_or_else(|| {
                        BotsError::InvalidArg(format!("unsupported router provider '{norm_c}'"))
                    })?;
                    route.model = model_c.clone();
                    route.enabled = true;
                    if !route.profiles.contains(&RouterProfile::Default) {
                        route.profiles.push(RouterProfile::Default);
                    }
                    if let Some(ref entry) = cred_c {
                        route.base_url = entry.base_url.clone();
                        route.api_key_env = if matches!(
                            entry.auth_source,
                            ApiAuthSource::StoredKey | ApiAuthSource::Local
                        ) {
                            None
                        } else {
                            entry.api_key_env.clone()
                        };
                    }
                    route
                };
                if answers_messages {
                    put_route_first(&mut cfg.routes, selected);
                } else {
                    put_coding_route_first(&mut cfg.routes, selected);
                }
                validate_router_config(&cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                self.home.save_router_config(&cfg)?;
                Ok(())
            })?;
            updated_router = true;
        }

        Ok(ProviderSelectResult {
            provider: norm,
            kind,
            model: chosen_model,
            bot_slug: params.bot_slug,
            updated_router,
            router_path: self.home.router_config_path().to_string_lossy().to_string(),
        })
    }

    pub fn provider_models(
        &self,
        provider_filter: Option<&str>,
        include_all: bool,
        refresh_oauth: bool,
        probe_ollama: bool,
        claude_config_dir: Option<&str>,
    ) -> Result<ProviderModelsResult, BotsError> {
        let norm_filter = provider_filter
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| {
                validate_router_provider_name(p).map_err(|e| BotsError::InvalidArg(e.to_string()))
            })
            .transpose()?;

        let oauth_snap = self
            .auth_status(refresh_oauth, claude_config_dir)
            .sanitized();
        let api_statuses = self.try_list_api_providers(probe_ollama)?;
        let mut models = Vec::new();
        let mut seen = BTreeSet::new();

        for st in &oauth_snap.agents {
            let p_name = st.agent.provider_name();
            if let Some(ref f) = norm_filter {
                if f != p_name {
                    continue;
                }
            }
            for m in &st.models {
                if !include_all && !m.available {
                    continue;
                }
                let key = format!("{p_name}/{}", m.id);
                if seen.insert(key) {
                    models.push(UnifiedModelEntry {
                        provider: p_name.to_string(),
                        kind: "oauth".to_string(),
                        id: m.id.clone(),
                        display_name: m.display_name.clone(),
                        source: m.source.as_str().to_string(),
                        available: m.available,
                        is_default: m.is_default,
                        execution_mode: format!("agent:{}/{}", st.agent.as_str(), m.id),
                        locked_reason: m.locked_reason.clone(),
                    });
                }
            }
        }

        for st in &api_statuses {
            if let Some(ref f) = norm_filter {
                if f != &st.provider {
                    continue;
                }
            }
            for m in &st.models {
                if !include_all && !st.available {
                    continue;
                }
                let key = format!("{}/{}", st.provider, m);
                if seen.insert(key) {
                    let is_default = m == &st.default_model;
                    let is_curated =
                        curated_models_for_api_provider(&st.provider).contains(&m.as_str());
                    models.push(UnifiedModelEntry {
                        provider: st.provider.clone(),
                        kind: st.kind.clone(),
                        id: m.clone(),
                        display_name: format!("{} / {}", st.display_name, m),
                        source: if is_curated { "catalog" } else { "custom" }.to_string(),
                        available: st.available,
                        is_default,
                        execution_mode: format!("pinned:{}/{}", st.provider, m),
                        locked_reason: if st.available {
                            None
                        } else {
                            st.availability_reason.clone()
                        },
                    });
                }
            }
        }

        Ok(ProviderModelsResult {
            provider_filter: norm_filter,
            include_all,
            count: models.len(),
            models,
        })
    }

    pub fn provider_test(
        &self,
        provider: &str,
        timeout_ms: Option<u64>,
    ) -> Result<ProviderTestResult, BotsError> {
        let norm = validate_router_provider_name(provider)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if norm == "mock" {
            return Ok(ProviderTestResult {
                provider: norm,
                kind: "local".to_string(),
                ok: true,
                auth_source: "none".to_string(),
                base_url: None,
                message: "mock provider is always available offline".to_string(),
                discovered_models: vec!["mock-offline-v1".to_string()],
                latency_ms: 0,
            });
        }
        let eff_timeout = timeout_ms.unwrap_or(3000).clamp(100, 10_000);
        let start = Instant::now();

        if let Some(agent) = CliAgentKind::from_provider_name(&norm) {
            let snap = self.auth_status(true, None).sanitized();
            let lat = start.elapsed().as_millis() as u64;
            let Some(st) = snap.agents.into_iter().find(|a| a.agent == agent) else {
                return Ok(ProviderTestResult {
                    provider: norm,
                    kind: "oauth".to_string(),
                    ok: false,
                    auth_source: "none".to_string(),
                    base_url: None,
                    message: "CLI agent status unavailable".to_string(),
                    discovered_models: Vec::new(),
                    latency_ms: lat,
                });
            };
            let models: Vec<String> = st
                .models
                .into_iter()
                .filter(|m| m.available)
                .map(|m| m.id)
                .take(64)
                .collect();
            let msg = if st.logged_in {
                format!(
                    "{} ready ({} model(s))",
                    st.agent.provider_name(),
                    models.len()
                )
            } else {
                st.remediation
                    .unwrap_or_else(|| format!("run `jbs auth login {}`", st.agent.as_str()))
            };
            return Ok(ProviderTestResult {
                provider: norm,
                kind: "oauth".to_string(),
                ok: st.logged_in,
                auth_source: st.auth_source.as_str().to_string(),
                base_url: None,
                message: redact_secrets(&msg).text,
                discovered_models: models,
                latency_ms: lat,
            });
        }

        let cred_file = self.home.load_provider_credentials()?;
        if let Some(entry) = cred_file.providers.get(&norm) {
            if !entry.enabled {
                return Ok(ProviderTestResult {
                    provider: norm.clone(),
                    kind: if is_local_api_provider(&norm) {
                        "local"
                    } else {
                        "api"
                    }
                    .to_string(),
                    ok: false,
                    auth_source: entry.auth_source.as_str().to_string(),
                    base_url: entry.base_url.clone(),
                    message: format!("provider '{norm}' is disabled"),
                    discovered_models: Vec::new(),
                    latency_ms: start.elapsed().as_millis() as u64,
                });
            }
        }
        let cred_entry = cred_file.providers.get(&norm).filter(|e| e.enabled);
        let ai = AiRouter::new().with_home(self.home.clone());
        let (key_opt, base_url, _) = ai
            .resolve_api_provider_runtime(&norm, None, None)
            .map_err(|e| BotsError::InvalidArg(redact_secrets(&e.to_string()).text))?;
        let auth_source = if cred_entry.is_some_and(|e| e.auth_source == ApiAuthSource::Local) {
            "local".to_string()
        } else if cred_entry.is_some_and(ProviderCredentialEntry::has_stored_key) {
            "stored_key".to_string()
        } else if key_opt.is_some() {
            "env_var".to_string()
        } else if is_local_api_provider(&norm) {
            "local".to_string()
        } else {
            "none".to_string()
        };

        if norm == "ollama" {
            if let Err(e) = validate_provider_base_url("ollama", &base_url) {
                return Ok(ProviderTestResult {
                    provider: norm,
                    kind: "local".to_string(),
                    ok: false,
                    auth_source,
                    base_url: Some(base_url),
                    message: redact_secrets(&e.to_string()).text,
                    discovered_models: Vec::new(),
                    latency_ms: start.elapsed().as_millis() as u64,
                });
            }
            let (ok, models) = probe_ollama_models(&base_url, eff_timeout);
            let msg = if ok {
                format!("ollama reachable ({} model(s))", models.len())
            } else {
                format!("ollama unreachable at {base_url}")
            };
            return Ok(ProviderTestResult {
                provider: norm,
                kind: "local".to_string(),
                ok,
                auth_source,
                base_url: Some(base_url),
                message: redact_secrets(&msg).text,
                discovered_models: models,
                latency_ms: start.elapsed().as_millis() as u64,
            });
        }

        if matches!(norm.as_str(), "llama-cpp" | "vllm") {
            let norm_base = normalize_openai_compat_base_url(&base_url);
            if let Err(e) = validate_provider_base_url(&norm, &norm_base) {
                return Ok(ProviderTestResult {
                    provider: norm,
                    kind: "local".to_string(),
                    ok: false,
                    auth_source,
                    base_url: Some(norm_base),
                    message: redact_secrets(&e.to_string()).text,
                    discovered_models: Vec::new(),
                    latency_ms: start.elapsed().as_millis() as u64,
                });
            }
            let is_remote = jeo_bot_policy::parse_http_url_host(&norm_base)
                .is_some_and(|(_, h, _)| !jeo_bot_policy::is_exact_loopback_host(&h));
            if is_remote
                && cred_entry.is_some_and(|e| {
                    e.auth_source == ApiAuthSource::EnvVar
                        && e.api_key_env
                            .as_deref()
                            .is_some_and(|en| !jeo_bot_policy::is_allowed_remote_env_var(&norm, en))
                })
            {
                let env_name = cred_entry
                    .and_then(|e| e.api_key_env.as_deref())
                    .unwrap_or("API_KEY");
                return Ok(ProviderTestResult {
                    provider: norm.clone(),
                    kind: "local".to_string(),
                    ok: false,
                    auth_source: "env_var".to_string(),
                    base_url: Some(norm_base),
                    message: format!(
                        "non-loopback {norm} endpoint cannot use env var '{env_name}'"
                    ),
                    discovered_models: Vec::new(),
                    latency_ms: start.elapsed().as_millis() as u64,
                });
            }
            if cred_entry.is_some_and(|e| e.auth_source == ApiAuthSource::EnvVar)
                && key_opt.is_none()
            {
                let env_name = cred_entry
                    .and_then(|e| e.api_key_env.as_deref())
                    .or_else(|| default_api_key_env_for_provider(&norm))
                    .unwrap_or("API_KEY");
                return Ok(ProviderTestResult {
                    provider: norm,
                    kind: "local".to_string(),
                    ok: false,
                    auth_source: "env_var".to_string(),
                    base_url: Some(norm_base),
                    message: format!("missing API key env {env_name}"),
                    discovered_models: Vec::new(),
                    latency_ms: start.elapsed().as_millis() as u64,
                });
            }
            let asked =
                ask_openai_compat_models(&norm, &norm_base, key_opt.as_deref(), eff_timeout);
            let msg = match &asked {
                Ok(models) => format!("{norm} reachable ({} model(s))", models.len()),
                Err(None) => format!("{norm} unreachable at {norm_base}"),
                Err(Some(status)) => {
                    format!("{norm} unreachable or rejected request at {norm_base} (HTTP {status})")
                }
            };
            let ok = asked.is_ok();
            let models = asked.unwrap_or_default();
            return Ok(ProviderTestResult {
                provider: norm,
                kind: "local".to_string(),
                ok,
                auth_source,
                base_url: Some(norm_base),
                message: redact_secrets(&msg).text,
                discovered_models: models,
                latency_ms: start.elapsed().as_millis() as u64,
            });
        }

        let Some(ref key) = key_opt else {
            let env_name = cred_entry
                .and_then(|e| e.api_key_env.as_deref())
                .or_else(|| default_api_key_env_for_provider(&norm))
                .unwrap_or("API_KEY");
            return Ok(ProviderTestResult {
                provider: norm,
                kind: "api".to_string(),
                ok: false,
                auth_source: "none".to_string(),
                base_url: Some(base_url),
                message: format!("missing stored key or env {env_name}"),
                discovered_models: Vec::new(),
                latency_ms: start.elapsed().as_millis() as u64,
            });
        };
        let answer = probe_cloud_provider_models(&norm, &base_url, key, eff_timeout);
        self.note_key_test(
            &norm,
            &base_url,
            key,
            answer.as_ref().err().map(String::as_str),
        );
        match answer {
            Ok(models) => Ok(ProviderTestResult {
                provider: norm.clone(),
                kind: "api".to_string(),
                ok: true,
                auth_source,
                base_url: Some(base_url),
                message: format!("{norm} OK ({} model(s))", models.len()),
                discovered_models: models,
                latency_ms: start.elapsed().as_millis() as u64,
            }),
            Err(err) => Ok(ProviderTestResult {
                provider: norm,
                kind: "api".to_string(),
                ok: false,
                auth_source,
                base_url: Some(base_url),
                message: redact_secrets(&err.replace(key, "[REDACTED]")).text,
                discovered_models: Vec::new(),
                latency_ms: start.elapsed().as_millis() as u64,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::{random_hex, BotHome};
    use jeo_bot_types::{AccessMode, CostTier};
    use std::fs;

    #[test]
    fn provider_lifecycle_preserves_custom_model_and_never_leaks_secret() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-prov-life-{}", random_hex(6).unwrap()));
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        let secret = "sk-proj-BOTSORCHSECRET0011223344";

        // Set OpenAI with stored key + custom model + sync_router
        let set_res = orch
            .provider_set(ProviderSetParams {
                provider: "openai".into(),
                model: Some("gpt-custom-2026".into()),
                auth_source: Some(ApiAuthSource::StoredKey),
                api_key: Some(secret.into()),
                api_key_env: None,
                base_url: None,
                enabled: Some(true),
                sync_router: true,
            })
            .unwrap();
        assert!(set_res.synced_router);
        assert!(set_res.provider.has_stored_key);
        assert!(set_res.provider.available);
        assert_eq!(set_res.provider.default_model, "gpt-custom-2026");
        let set_json = serde_json::to_string(&set_res).unwrap();
        assert!(!set_json.contains(secret));
        assert!(!set_json.contains("BOTSORCHSECRET"));

        // Verify router.json route leaves api_key_env unset so stored key takes precedence over default env.
        let rcfg = home.load_router_config().unwrap().unwrap();
        assert_eq!(rcfg.routes[0].provider, "openai");
        assert_eq!(rcfg.routes[0].model, "gpt-custom-2026");
        assert_eq!(rcfg.routes[0].api_key_env, None);

        // Select without explicit --model must NOT overwrite custom model!
        let bot = orch
            .create_bot(CreateBotParams {
                name: "Secretary".into(),
                slug: Some("secretary".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws,
                model: None,
                provider: None,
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
        let sel = orch
            .provider_select(ProviderSelectParams {
                provider: "openai".into(),
                model: None,
                bot_slug: Some(bot.slug.clone()),
                sync_router: true,
                claude_config_dir: None,
            })
            .unwrap();
        assert_eq!(sel.model, "gpt-custom-2026");
        assert_eq!(sel.kind, "api");
        let reloaded_bot = orch.show_bot("secretary").unwrap();
        assert_eq!(reloaded_bot.provider.as_deref(), Some("openai"));
        assert_eq!(reloaded_bot.model.as_deref(), Some("gpt-custom-2026"));

        // provider_models includes custom model as default
        let models = orch
            .provider_models(Some("openai"), false, false, false, None)
            .unwrap();
        assert!(models
            .models
            .iter()
            .any(|m| m.id == "gpt-custom-2026" && m.is_default && m.kind == "api"));
        assert!(!serde_json::to_string(&models).unwrap().contains(secret));

        // provider_list never leaks secret
        let listed = orch.provider_list(false, false, None).unwrap();
        assert!(listed.ready_api_count >= 1);
        assert!(!serde_json::to_string(&listed).unwrap().contains(secret));

        // detect_local_environment suggests openai from credentials.json (no claude-cli required)
        let det = orch.detect_local_environment(false, Some("/tmp/nonexistent-claude-cfg"));
        assert!(det.suggested_providers.iter().any(|p| p == "openai"));
        assert_eq!(det.stored_credentials_present.get("openai"), Some(&true));

        // Unset removes credentials and route
        let unset = orch.provider_unset("openai", true).unwrap();
        assert!(unset.removed_credentials);
        assert_eq!(unset.removed_routes, 1);
        assert!(home
            .load_router_config()
            .unwrap()
            .unwrap()
            .routes
            .is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn provider_set_debug_redacts_api_key() {
        let p = ProviderSetParams {
            provider: "anthropic".into(),
            api_key: Some("sk-ant-DEBUGSECRET123456".into()),
            ..Default::default()
        };
        let dbg = format!("{p:?}");
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains("DEBUGSECRET"));
    }

    #[test]
    fn a_new_model_does_not_make_an_ai_the_default_and_the_default_keeps_it() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-prov-def-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());
        let save = |provider: &str, model: &str| {
            orch.provider_set(ProviderSetParams {
                provider: provider.into(),
                model: Some(model.into()),
                auth_source: Some(ApiAuthSource::StoredKey),
                api_key: Some("sk-proj-MADEUPKEY1234567".into()),
                api_key_env: None,
                base_url: None,
                enabled: Some(true),
                sync_router: true,
            })
            .unwrap();
        };
        let default = || {
            let routes = home.load_router_config().unwrap().unwrap().routes;
            let mut chosen = routes.into_iter().filter(|r| r.priority <= 1);
            let first = chosen.next().map(|r| (r.provider, r.model));
            assert!(chosen.next().is_none());
            first
        };
        save("openai", "model-a");
        save("anthropic", "model-b");
        assert_eq!(default(), None);
        orch.provider_select(ProviderSelectParams {
            provider: "openai".into(),
            model: None,
            bot_slug: None,
            sync_router: true,
            claude_config_dir: None,
        })
        .unwrap();
        assert_eq!(default(), Some(("openai".into(), "model-a".into())));
        save("openai", "model-c");
        assert_eq!(default(), Some(("openai".into(), "model-c".into())));
        orch.router_forget_default().unwrap();
        for at in 0..4 {
            // Changed by hand, so a new model gets a route of its own before this one.
            let mut cfg = home.load_router_config().unwrap().unwrap();
            for r in cfg.routes.iter_mut().filter(|r| r.provider == "openai") {
                r.profiles = vec![RouterProfile::Default];
                r.api_key_env = Some("WORK_KEY".into());
            }
            home.save_router_config(&cfg).unwrap();
            save("openai", &format!("model-{at}"));
            assert_eq!(default(), None, "{at}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_agent_that_only_changes_files_leaves_the_default_for_messages() {
        let route = |provider: &str, priority| {
            let mut r = default_route_for_provider(provider).unwrap();
            r.priority = priority;
            r
        };
        let order = |routes: &[ProviderRouteEntry]| -> Vec<(String, u32)> {
            let name = |r: &ProviderRouteEntry| (r.provider.clone(), r.priority);
            routes.iter().map(name).collect()
        };
        let mut routes = vec![
            route("openai", 1),
            route("gemini", 30),
            route("codex-cli", 20),
        ];
        put_coding_route_first(&mut routes, route("opencode-cli", 18));
        let expected = [("opencode-cli", 0), ("openai", 1), ("codex-cli", 10)];
        for (at, (provider, priority)) in expected.into_iter().enumerate() {
            assert_eq!(order(&routes)[at], (provider.to_string(), priority));
        }
        let mut routes = vec![route("openai", 30)];
        put_coding_route_first(&mut routes, route("opencode-cli", 18));
        assert!(routes.iter().all(|r| r.priority != DEFAULT_CHOICE_PRIORITY));
    }

    #[test]
    fn h1_multi_route_set_and_select_preserve_sibling_routes_env_and_priority_order() {
        use jeo_bot_types::{CostTier, ProviderRouteEntry};
        let dir = std::env::temp_dir().join(format!("jeo-bot-prov-h1-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());

        let initial_routes = vec![
            ProviderRouteEntry {
                provider: "openai".into(),
                model: "gpt-fast".into(),
                api_key_env: Some("WORK_KEY".into()),
                base_url: None,
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                priority: 50,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Fast],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
            ProviderRouteEntry {
                provider: "openai".into(),
                model: "gpt-reason".into(),
                api_key_env: Some("OPENAI_API_KEY".into()),
                base_url: None,
                cost_tier: CostTier::High,
                max_context_tokens: 128_000,
                priority: 60,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Reasoning],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
            ProviderRouteEntry {
                provider: "gemini".into(),
                model: "gemini-2.5-pro".into(),
                api_key_env: Some("GEMINI_API_KEY".into()),
                base_url: None,
                cost_tier: CostTier::Medium,
                max_context_tokens: 1_000_000,
                priority: 40,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
            ProviderRouteEntry {
                provider: "anthropic".into(),
                model: "claude-sonnet-4-6".into(),
                api_key_env: Some("ANTHROPIC_API_KEY".into()),
                base_url: None,
                cost_tier: CostTier::Medium,
                max_context_tokens: 200_000,
                priority: 5,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default],
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            },
        ];
        home.save_router_config(&RouterConfig {
            routes: initial_routes,
            ..Default::default()
        })
        .unwrap();

        // 1. provider set openai --model my-model --sync-router inserts a new route without touching siblings.
        orch.provider_set(ProviderSetParams {
            provider: "openai".into(),
            model: Some("my-model".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some("sk-proj-H1STOREDKEY123456".into()),
            api_key_env: None,
            base_url: None,
            enabled: Some(true),
            sync_router: true,
        })
        .unwrap();
        let cfg1 = home.load_router_config().unwrap().unwrap();
        assert_eq!(cfg1.routes.len(), 5);
        let fast1 = cfg1
            .routes
            .iter()
            .find(|r| r.provider == "openai" && r.model == "gpt-fast")
            .unwrap();
        assert_eq!(fast1.api_key_env.as_deref(), Some("WORK_KEY"));
        assert_eq!(fast1.priority, 50);
        assert_eq!(fast1.profiles, vec![RouterProfile::Fast]);
        let reason1 = cfg1
            .routes
            .iter()
            .find(|r| r.provider == "openai" && r.model == "gpt-reason")
            .unwrap();
        assert_eq!(reason1.api_key_env.as_deref(), Some("OPENAI_API_KEY"));
        assert_eq!(reason1.priority, 60);
        assert_eq!(reason1.profiles, vec![RouterProfile::Reasoning]);
        let added1 = cfg1
            .routes
            .iter()
            .find(|r| r.provider == "openai" && r.model == "my-model")
            .unwrap();
        assert_eq!(added1.api_key_env, None);

        // 2. provider set openai --model gpt-fast --sync-router preserves WORK_KEY and [fast].
        orch.provider_set(ProviderSetParams {
            provider: "openai".into(),
            model: Some("gpt-fast".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: None,
            api_key_env: None,
            base_url: None,
            enabled: Some(true),
            sync_router: true,
        })
        .unwrap();
        let cfg2 = home.load_router_config().unwrap().unwrap();
        assert_eq!(cfg2.routes.len(), 5);
        let fast2 = cfg2
            .routes
            .iter()
            .find(|r| r.provider == "openai" && r.model == "gpt-fast")
            .unwrap();
        assert_eq!(fast2.api_key_env.as_deref(), Some("WORK_KEY"));
        assert_eq!(fast2.profiles, vec![RouterProfile::Fast]);

        // 3. provider select openai (new model 'brand-new') keeps siblings untouched and preserves relative order.
        orch.provider_select(ProviderSelectParams {
            provider: "openai".into(),
            model: Some("brand-new".into()),
            bot_slug: None,
            sync_router: true,
            claude_config_dir: None,
        })
        .unwrap();
        let cfg3 = home.load_router_config().unwrap().unwrap();
        assert_eq!(cfg3.routes.len(), 6);
        assert_eq!(cfg3.routes[0].provider, "openai");
        assert_eq!(cfg3.routes[0].model, "brand-new");
        assert_eq!(cfg3.routes[0].priority, 1);
        let order3: Vec<(&str, &str, u32)> = cfg3
            .routes
            .iter()
            .map(|r| (r.provider.as_str(), r.model.as_str(), r.priority))
            .collect();
        assert_eq!(
            order3[1],
            ("anthropic", "claude-sonnet-4-6", 10),
            "{order3:?}"
        );
        let gem_pos = order3
            .iter()
            .position(|x| x.0 == "gemini" && x.1 == "gemini-2.5-pro")
            .unwrap();
        let fast_pos = order3
            .iter()
            .position(|x| x.0 == "openai" && x.1 == "gpt-fast")
            .unwrap();
        let reason_pos = order3
            .iter()
            .position(|x| x.0 == "openai" && x.1 == "gpt-reason")
            .unwrap();
        assert!(
            1 < gem_pos && gem_pos < fast_pos && fast_pos < reason_pos,
            "{order3:?}"
        );
        assert_eq!(
            cfg3.routes[fast_pos].api_key_env.as_deref(),
            Some("WORK_KEY")
        );

        // 4. provider select openai --model gpt-fast promotes ONLY gpt-fast, preserves WORK_KEY + [fast, default].
        orch.provider_select(ProviderSelectParams {
            provider: "openai".into(),
            model: Some("gpt-fast".into()),
            bot_slug: None,
            sync_router: true,
            claude_config_dir: None,
        })
        .unwrap();
        let cfg4 = home.load_router_config().unwrap().unwrap();
        assert_eq!(cfg4.routes.len(), 6);
        assert_eq!(cfg4.routes[0].provider, "openai");
        assert_eq!(cfg4.routes[0].model, "gpt-fast");
        assert_eq!(cfg4.routes[0].priority, 1);
        assert_eq!(cfg4.routes[0].api_key_env.as_deref(), Some("WORK_KEY"));
        assert!(cfg4.routes[0].profiles.contains(&RouterProfile::Fast));
        assert!(cfg4.routes[0].profiles.contains(&RouterProfile::Default));
        let anth_pos = cfg4
            .routes
            .iter()
            .position(|r| r.provider == "anthropic")
            .unwrap();
        let gem_pos4 = cfg4
            .routes
            .iter()
            .position(|r| r.provider == "gemini")
            .unwrap();
        assert!(anth_pos < gem_pos4);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m2_m3_m4_l4_provider_regression_tests() {
        use crate::ChatRequest;
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-prov-m234-{}", random_hex(6).unwrap()));
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());

        // M2: secret pasted into model must fail atomically before writing credentials.json or router.json.
        let pasted = "sk-proj-PASTEDINMODEL1234567890";
        for sync_r in [false, true] {
            let err = orch
                .provider_set(ProviderSetParams {
                    provider: "openai".into(),
                    model: Some(pasted.into()),
                    auth_source: Some(ApiAuthSource::StoredKey),
                    api_key: Some("sk-proj-REALKEY999888777".into()),
                    api_key_env: None,
                    base_url: None,
                    enabled: Some(true),
                    sync_router: sync_r,
                })
                .unwrap_err()
                .to_string();
            assert!(!err.contains(pasted), "{err}");
            assert!(!home.credentials_path().exists());
            assert!(!home.router_config_path().exists());
        }

        // M3: sync openai -> unset openai (0-route router.json) -> another, unsynced vault key still works in Auto!
        orch.provider_set(ProviderSetParams {
            provider: "openai".into(),
            model: Some("gpt-4.1-mini".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some("sk-proj-OPENAIKEY123456".into()),
            api_key_env: None,
            base_url: None,
            enabled: Some(true),
            sync_router: true,
        })
        .unwrap();
        orch.provider_unset("openai", true).unwrap();
        assert!(home
            .load_router_config()
            .unwrap()
            .unwrap()
            .routes
            .is_empty());
        // With a dry-run Auto call (no explicit profile), 0-route router.json is treated as unconfigured.
        let resp = orch
            .complete_chat(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "ping".into(),
                dry_run: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(resp.provider, jeo_bot_ai::ProviderKind::Mock);
        // Live check with zero routes + a stored key must NOT fail with "no logged-in agents or available routes":
        // it resolves to that provider and calls it. A mock on this machine stands in for the real host.
        orch.provider_set(ProviderSetParams {
            provider: "anthropic".into(),
            model: Some("claude-haiku-4-5".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some("sk-ant-SYNTHETICKEY123456".into()),
            api_key_env: None,
            base_url: None,
            enabled: Some(true),
            sync_router: false,
        })
        .unwrap();
        let answer = r#"{"content":[{"type":"text","text":"from the mock"}]}"#;
        let (url, seen, server) =
            crate::channels::tests::spawn_mock_server(vec![(200, vec![], answer.into())]);
        let mut live = BotOrchestrator::new(home.clone());
        live.ai = jeo_bot_ai::AiRouter::new()
            .with_home(home.clone())
            .with_test_loopback(true)
            .with_test_env([("ANTHROPIC_BASE_URL".to_string(), url)].into());
        let resp = live
            .complete_chat(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "ping".into(),
                dry_run: false,
                timeout_secs: Some(10),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            (resp.provider, resp.text.as_str()),
            (jeo_bot_ai::ProviderKind::Anthropic, "from the mock")
        );
        server.join().unwrap();
        assert_eq!(seen.lock().unwrap()[0].target, "/v1/messages");
        orch.provider_unset("anthropic", false).unwrap();

        // M4: coding-role bot rejects provider_select with non-CLI API provider.
        orch.provider_set(ProviderSetParams {
            provider: "openai".into(),
            model: Some("gpt-4.1".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some("sk-proj-CODINGTESTKEY123456".into()),
            api_key_env: None,
            base_url: None,
            enabled: Some(true),
            sync_router: false,
        })
        .unwrap();
        orch.create_bot(CreateBotParams {
            name: "Coder".into(),
            slug: Some("coder".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
            model: None,
            provider: None,
            agent: None,
            role: Some(AgentRole::Coding),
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
        let sel_err = orch
            .provider_select(ProviderSelectParams {
                provider: "openai".into(),
                model: Some("gpt-4.1".into()),
                bot_slug: Some("coder".into()),
                sync_router: false,
                claude_config_dir: None,
            })
            .unwrap_err()
            .to_string();
        assert!(sel_err.contains("coding"), "{sel_err}");
        assert!(sel_err.contains("chat"), "{sel_err}");

        // Legacy coding bot with provider="openai", model="gpt-4.1" must NOT forward gpt-4.1 into CLI coding path.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let stub_claude = dir.join("claude");
            fs::write(
                &stub_claude,
                "#!/bin/sh\nif [ \"$1\" = \"auth\" ]; then echo '{\"loggedIn\":true,\"authMethod\":\"claude.ai\"}'; exit 0; fi\nif [ \"$1\" = \"--version\" ]; then echo '2.0.0'; exit 0; fi\necho 'ok'\n",
            )
            .unwrap();
            fs::set_permissions(&stub_claude, fs::Permissions::from_mode(0o755)).unwrap();
            let mut bins = jeo_bot_ai::AgentBinaryOverrides::default();
            for k in jeo_bot_types::CliAgentKind::ALL {
                bins.bins.insert(
                    k,
                    dir.join(format!("missing-{}", k.as_str()))
                        .to_string_lossy()
                        .to_string(),
                );
            }
            bins.bins.insert(
                jeo_bot_types::CliAgentKind::Claude,
                stub_claude.to_string_lossy().to_string(),
            );
            let mut legacy = home.load_bot("coder").unwrap();
            legacy.provider = Some("openai".into());
            legacy.model = Some("gpt-4.1".into());
            legacy.agent = None;
            home.save_bot(&legacy).unwrap();
            let coder_orch = BotOrchestrator::new(home.clone()).with_binary_overrides(bins.clone());
            let code_resp = coder_orch
                .ask(
                    "coder",
                    "plan fix",
                    &crate::AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                )
                .unwrap();
            assert_eq!(code_resp.provider, jeo_bot_ai::ProviderKind::ClaudeCli);
            assert_ne!(code_resp.model, "gpt-4.1");

            // L4: stopped Ollama pointing at closed localhost port must NOT block Auto fallback to logged-in OAuth agent!
            let closed_port = 1; // no program gets this port when it asks for any
            orch.provider_unset("openai", false).unwrap();
            orch.provider_set(ProviderSetParams {
                provider: "ollama".into(),
                model: Some("llama3.2".into()),
                auth_source: Some(ApiAuthSource::Local),
                api_key: None,
                api_key_env: None,
                base_url: Some(format!("http://127.0.0.1:{closed_port}")),
                enabled: Some(true),
                sync_router: false,
            })
            .unwrap();
            let auto_orch = BotOrchestrator::new(home.clone()).with_binary_overrides(bins);
            // Stub claude handles `auth` and `--version`, return simple JSON for `-p`
            fs::write(
                &stub_claude,
                "#!/bin/sh\nif [ \"$1\" = \"auth\" ]; then echo '{\"loggedIn\":true,\"authMethod\":\"claude.ai\"}'; exit 0; fi\nif [ \"$1\" = \"--version\" ]; then echo '2.0.0'; exit 0; fi\necho '{\"type\":\"result\",\"result\":\"oauth-fallback-ok\"}'\n",
            )
            .unwrap();
            fs::set_permissions(&stub_claude, fs::Permissions::from_mode(0o755)).unwrap();
            let auto_resp = auto_orch
                .complete_chat(&ChatRequest {
                    bot_slug: "sec".into(),
                    user_prompt: "hello".into(),
                    dry_run: false,
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(auto_resp.provider, jeo_bot_ai::ProviderKind::ClaudeCli);
            assert_eq!(auto_resp.text, "oauth-fallback-ok");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn n1_retarget_default_route_and_prioritize_over_custom_env_sibling() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-prov-n1-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());

        // (a) ollama model-a -> model-b -> model-c retargets in place with zero dead routes.
        for model in ["model-a", "model-b", "model-c"] {
            orch.provider_set(ProviderSetParams {
                provider: "ollama".into(),
                model: Some(model.into()),
                auth_source: Some(ApiAuthSource::Local),
                api_key: None,
                api_key_env: None,
                base_url: Some("http://127.0.0.1:11434".into()),
                enabled: Some(true),
                sync_router: true,
            })
            .unwrap();
        }
        let ollama_cfg = home.load_router_config().unwrap().unwrap();
        let ollama_routes: Vec<_> = ollama_cfg
            .routes
            .iter()
            .filter(|r| r.provider == "ollama")
            .collect();
        assert_eq!(
            ollama_routes.len(),
            1,
            "expected zero dead ollama routes: {ollama_routes:?}"
        );
        assert_eq!(ollama_routes[0].model, "model-c");
        let rt_ollama = orch
            .router_test(
                "hello",
                None,
                true,
                None,
                Some("/tmp/nonexistent-claude-cfg"),
            )
            .unwrap();
        assert_eq!(
            rt_ollama.decision.selected_provider.as_deref(),
            Some("ollama")
        );
        assert_eq!(
            rt_ollama.decision.selected_model.as_deref(),
            Some("model-c")
        );

        // (c) custom-env default sibling is preserved while new default wins ahead of it,
        // without changing other providers relative ordering (both wide gap and tight gap).
        for custom_prio in [30u32, 6u32] {
            let sub = dir.join(format!("gap-{custom_prio}"));
            let h = BotHome::new(sub);
            h.init().unwrap();
            let o = BotOrchestrator::new(h.clone());
            let seed = RouterConfig {
                routes: vec![
                    jeo_bot_types::ProviderRouteEntry {
                        provider: "anthropic".into(),
                        model: "claude-sonnet-4-6".into(),
                        api_key_env: Some("ANTHROPIC_API_KEY".into()),
                        base_url: None,
                        cost_tier: CostTier::High,
                        max_context_tokens: 200_000,
                        priority: 5,
                        enabled: true,
                        cooldown_secs: 60,
                        profiles: vec![RouterProfile::Default],
                        agent: None,
                        role: None,
                        orca_account: None,
                        managed_account: None,
                        coding_workspace: None,
                    },
                    jeo_bot_types::ProviderRouteEntry {
                        provider: "openai".into(),
                        model: "gpt-custom".into(),
                        api_key_env: Some("WORK_KEY".into()),
                        base_url: None,
                        cost_tier: CostTier::Low,
                        max_context_tokens: 128_000,
                        priority: custom_prio,
                        enabled: true,
                        cooldown_secs: 60,
                        profiles: vec![RouterProfile::Default],
                        agent: None,
                        role: None,
                        orca_account: None,
                        managed_account: None,
                        coding_workspace: None,
                    },
                    jeo_bot_types::ProviderRouteEntry {
                        provider: "gemini".into(),
                        model: "gemini-2.5-pro".into(),
                        api_key_env: Some("GEMINI_API_KEY".into()),
                        base_url: None,
                        cost_tier: CostTier::Low,
                        max_context_tokens: 1_000_000,
                        priority: 40,
                        enabled: true,
                        cooldown_secs: 60,
                        profiles: vec![RouterProfile::Default],
                        agent: None,
                        role: None,
                        orca_account: None,
                        managed_account: None,
                        coding_workspace: None,
                    },
                ],
                ..Default::default()
            };
            h.save_router_config(&seed).unwrap();
            o.provider_set(ProviderSetParams {
                provider: "openai".into(),
                model: Some("gpt-4.1".into()),
                auth_source: Some(ApiAuthSource::StoredKey),
                api_key: Some("sk-proj-N1GAPTEST123456789".into()),
                api_key_env: None,
                base_url: None,
                enabled: Some(true),
                sync_router: true,
            })
            .unwrap();
            let after = h.load_router_config().unwrap().unwrap();
            let p_anth = after
                .routes
                .iter()
                .find(|r| r.provider == "anthropic")
                .unwrap()
                .priority;
            let p_new = after
                .routes
                .iter()
                .find(|r| r.provider == "openai" && r.model == "gpt-4.1")
                .unwrap()
                .priority;
            let custom = after
                .routes
                .iter()
                .find(|r| r.provider == "openai" && r.model == "gpt-custom")
                .unwrap();
            let p_gem = after
                .routes
                .iter()
                .find(|r| r.provider == "gemini")
                .unwrap()
                .priority;
            assert_eq!(custom.api_key_env.as_deref(), Some("WORK_KEY"));
            assert!(
                p_anth < p_new && p_new < custom.priority && custom.priority < p_gem,
                "gap={custom_prio}: anth={p_anth} new={p_new} custom={} gem={p_gem}",
                custom.priority
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn n5_edit_bot_and_create_bot_reject_coding_role_with_non_cli_provider() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-prov-n5-{}", random_hex(6).unwrap()));
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());

        // create_bot rejects coding + openai
        let create_err = orch
            .create_bot(CreateBotParams {
                name: "BadCoder".into(),
                slug: Some("badcoder".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: Some("gpt-4.1".into()),
                provider: Some("openai".into()),
                agent: None,
                role: Some(AgentRole::Coding),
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
            .unwrap_err()
            .to_string();
        assert!(create_err.contains("coding"), "{create_err}");

        // edit_bot rejects switching a coding bot to openai
        orch.create_bot(CreateBotParams {
            name: "Coder".into(),
            slug: Some("coder".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
            model: None,
            provider: None,
            agent: None,
            role: Some(AgentRole::Coding),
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
        let edit_err = orch
            .edit_bot(
                "coder",
                EditBotParams {
                    provider: Some("openai".into()),
                    model: Some("gpt-4.1".into()),
                    ..Default::default()
                },
            )
            .unwrap_err()
            .to_string();
        assert!(edit_err.contains("coding"), "{edit_err}");
        assert!(edit_err.contains("chat"), "{edit_err}");

        // edit_bot rejects switching a chat bot pinned to openai -> role coding
        orch.create_bot(CreateBotParams {
            name: "ChatApi".into(),
            slug: Some("chatapi".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: Some("gpt-4.1".into()),
            provider: Some("openai".into()),
            agent: None,
            role: Some(AgentRole::Chat),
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
        let role_err = orch
            .edit_bot(
                "chatapi",
                EditBotParams {
                    role: Some(AgentRole::Coding),
                    ..Default::default()
                },
            )
            .unwrap_err()
            .to_string();
        assert!(role_err.contains("coding"), "{role_err}");
        assert!(role_err.contains("openai"), "{role_err}");

        // Switching to coding while clearing provider to auto succeeds!
        let fixed = orch
            .edit_bot(
                "chatapi",
                EditBotParams {
                    role: Some(AgentRole::Coding),
                    clear_provider: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(fixed.role, Some(AgentRole::Coding));
        assert_eq!(fixed.provider, None);

        let _ = fs::remove_dir_all(&dir);
    }

    /// The page asks for the list again when it is loaded, with an orchestrator of its own.
    #[test]
    fn a_key_that_was_refused_is_known_until_there_is_another_one() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-refused-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let set = |provider: &str, key: &str| {
            let params = ProviderSetParams {
                provider: provider.into(),
                auth_source: Some(ApiAuthSource::StoredKey),
                api_key: Some(key.into()),
                enabled: Some(true),
                ..Default::default()
            };
            let orch = BotOrchestrator::new(home.clone());
            orch.provider_set(params).unwrap().provider.available
        };
        let tested = |provider: &str, failure: Option<&str>| {
            let ai = AiRouter::new().with_home(home.clone());
            let runtime = ai.resolve_api_provider_runtime(provider, None, None);
            let (key, base_url, _) = runtime.unwrap();
            let orch = BotOrchestrator::new(home.clone());
            orch.note_key_test(provider, &base_url, &key.unwrap(), failure);
        };
        let listed = |provider: &str| {
            let orch = BotOrchestrator::new(home.clone());
            let list = orch.try_list_api_providers(false).unwrap();
            let status = list.into_iter().find(|s| s.provider == provider).unwrap();
            assert!(status.configured && status.has_stored_key);
            (status.available, status.availability_reason.unwrap())
        };
        let refused = "HTTP 401 from provider 'openai'";
        let wrong = "sk-proj-MADEUPWRONGKEY0011223344";
        assert!(set("openai", wrong));
        assert!(set("gemini", "AIzaMADEUPKEY00112233445566778899aabbc"));

        tested("openai", Some(refused));
        assert_eq!(listed("openai"), (false, refused.to_string()));
        assert!(listed("gemini").0, "only the key that was refused");
        // Without a network nobody knows more than before.
        tested("openai", Some("dns error: no such host"));
        tested("gemini", Some("HTTP 503 from provider 'gemini'"));
        assert!(!listed("openai").0 && listed("gemini").0);
        // The owner may still choose it: the settings are fine.
        let chosen = BotOrchestrator::new(home.clone()).provider_select(ProviderSelectParams {
            provider: "openai".into(),
            sync_router: true,
            ..Default::default()
        });
        assert!(chosen.is_ok(), "{chosen:?}");
        assert!(!set("openai", wrong), "the same wrong key again");

        assert!(set("openai", "sk-proj-MADEUPNEWKEY99887766554433"));
        assert!(listed("openai").0, "nobody has refused the new key");
        assert!(set("openai", wrong));
        assert!(listed("openai").0, "and the old result is gone");
        tested("openai", Some(refused));
        tested("openai", None);
        assert!(listed("openai").0, "the service takes it now");
        tested("gemini", Some("HTTP 400 from provider 'gemini'"));
        assert!(!listed("gemini").0, "so Google says that a key is wrong");

        let known = refused_keys().lock().unwrap();
        assert!(known.values().all(|k| !k.reason.contains("MADEUP")));
        drop(known);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn llama_cpp_and_vllm_set_select_test_unset_and_secret_scrubbing() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let dir =
            std::env::temp_dir().join(format!("jeo-bot-prov-local-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let orch = BotOrchestrator::new(home.clone());

        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let seen_auth = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen_clone = std::sync::Arc::clone(&seen_auth);
        let handle = thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = srv.accept() {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let raw = String::from_utf8_lossy(&buf[..n]).to_string();
                    seen_clone.lock().unwrap().push(raw);
                    let body = r#"{"object":"list","data":[{"id":"qwen2.5-coder-32b"}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
            }
        });

        // 1. Keyless llama-cpp normalizes missing /v1 and defaults to local auth_source
        let set_llama = orch
            .provider_set(ProviderSetParams {
                provider: "llama-cpp".into(),
                model: Some("qwen2.5-coder-32b".into()),
                auth_source: None,
                api_key: None,
                api_key_env: None,
                base_url: Some(format!("127.0.0.1:{port}")),
                enabled: Some(true),
                sync_router: true,
            })
            .unwrap();
        assert_eq!(set_llama.provider.kind, "local");
        assert_eq!(set_llama.provider.auth_source, "local");
        assert_eq!(
            set_llama.provider.base_url.as_deref(),
            Some(format!("http://127.0.0.1:{port}/v1").as_str())
        );
        assert!(set_llama.provider.supports_api_key);
        assert!(set_llama.provider.supports_keyless_local);
        assert!(set_llama.synced_router);

        let t_llama = orch.provider_test("llama-cpp", Some(1500)).unwrap();
        assert!(t_llama.ok, "{t_llama:?}");
        assert_eq!(t_llama.discovered_models, vec!["qwen2.5-coder-32b"]);

        // 2. vLLM with stored key, probe sends Bearer token without leaking secret
        let secret = "sk-vllm-LOCALSERVERSECRET887766";
        let set_vllm = orch
            .provider_set(ProviderSetParams {
                provider: "vllm".into(),
                model: Some("qwen2.5-coder-32b".into()),
                auth_source: Some(ApiAuthSource::StoredKey),
                api_key: Some(secret.into()),
                api_key_env: None,
                base_url: Some(format!("http://127.0.0.1:{port}/v1")),
                enabled: Some(true),
                sync_router: true,
            })
            .unwrap();
        assert!(set_vllm.provider.has_stored_key);
        assert_eq!(set_vllm.provider.auth_source, "stored_key");
        let set_vllm_json = serde_json::to_string(&set_vllm).unwrap();
        assert!(!set_vllm_json.contains(secret));

        let t_vllm = orch.provider_test("vllm", Some(1500)).unwrap();
        assert!(t_vllm.ok, "{t_vllm:?}");
        let t_vllm_json = serde_json::to_string(&t_vllm).unwrap();
        assert!(!t_vllm_json.contains(secret));

        // 3. Switch vLLM back to keyless local -> clears stored key
        let back_local = orch
            .provider_set(ProviderSetParams {
                provider: "vllm".into(),
                model: None,
                auth_source: Some(ApiAuthSource::Local),
                api_key: None,
                api_key_env: None,
                base_url: None,
                enabled: Some(true),
                sync_router: true,
            })
            .unwrap();
        assert_eq!(back_local.provider.auth_source, "local");
        assert!(!back_local.provider.has_stored_key);

        // 4. Unset removes credentials and synced routes
        let rm = orch.provider_unset("llama-cpp", true).unwrap();
        assert!(rm.removed_credentials);
        assert_eq!(rm.removed_routes, 1);

        handle.join().unwrap();
        let reqs = seen_auth.lock().unwrap();
        assert!(!reqs[0].to_ascii_lowercase().contains("authorization:"));
        assert!(reqs[1].contains(secret));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn provider_security_origin_change_remote_env_explicit_local_and_disabled() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-prov-sec-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();

        let secret = "sk-vllm-ORIGINCHECKSECRET123";
        orch.provider_set(ProviderSetParams {
            provider: "vllm".into(),
            model: Some("orig-model".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some(secret.into()),
            api_key_env: None,
            base_url: Some("http://127.0.0.1:18000/v1".into()),
            enabled: Some(true),
            sync_router: false,
        })
        .unwrap();

        // 1. Changing base_url origin without re-entering api_key MUST be rejected.
        let origin_err = orch
            .provider_set(ProviderSetParams {
                provider: "vllm".into(),
                model: None,
                auth_source: None,
                api_key: None,
                api_key_env: None,
                base_url: Some("https://llm.example.com/v1".into()),
                enabled: Some(true),
                sync_router: false,
            })
            .unwrap_err()
            .to_string();
        assert!(
            origin_err.contains("re-entering the API key"),
            "{origin_err}"
        );

        // 2. Non-loopback vllm endpoint rejects unrelated env var (e.g. OPENAI_API_KEY).
        let env_err = orch
            .provider_set(ProviderSetParams {
                provider: "vllm".into(),
                model: None,
                auth_source: Some(ApiAuthSource::EnvVar),
                api_key: None,
                api_key_env: Some("OPENAI_API_KEY".into()),
                base_url: Some("https://llm.example.com/v1".into()),
                enabled: Some(true),
                sync_router: false,
            })
            .unwrap_err()
            .to_string();
        assert!(env_err.contains("cannot use env var"), "{env_err}");

        // 3. Explicit Local skips key and keeps auth_source = "local" in list.
        orch.provider_set(ProviderSetParams {
            provider: "vllm".into(),
            model: None,
            auth_source: Some(ApiAuthSource::Local),
            api_key: None,
            api_key_env: None,
            base_url: Some("http://127.0.0.1:18000/v1".into()),
            enabled: Some(true),
            sync_router: false,
        })
        .unwrap();
        let listed = orch.provider_list(false, false, None).unwrap();
        let vllm_row = listed
            .api_providers
            .iter()
            .find(|p| p.provider == "vllm")
            .unwrap();
        assert_eq!(vllm_row.auth_source, "local");
        assert!(!vllm_row.has_stored_key);

        // 4. Disabled provider fails provider_test immediately without probing.
        orch.provider_set(ProviderSetParams {
            provider: "vllm".into(),
            model: None,
            auth_source: Some(ApiAuthSource::Local),
            api_key: None,
            api_key_env: None,
            base_url: Some("http://127.0.0.1:18000/v1".into()),
            enabled: Some(false),
            sync_router: false,
        })
        .unwrap();
        let disabled_res = orch.provider_test("vllm", Some(200)).unwrap();
        assert!(!disabled_res.ok);
        assert!(
            disabled_res.message.contains("disabled"),
            "{disabled_res:?}"
        );

        // 5. Two-step bypass regression: env_var OPENAI_API_KEY on loopback -> local on remote URL
        //    must clear route.api_key_env AND validate_router_config must reject bad pairs.
        orch.provider_set(ProviderSetParams {
            provider: "vllm".into(),
            model: Some("swap-model".into()),
            auth_source: Some(ApiAuthSource::EnvVar),
            api_key: None,
            api_key_env: Some("OPENAI_API_KEY".into()),
            base_url: Some("http://127.0.0.1:18000/v1".into()),
            enabled: Some(true),
            sync_router: true,
        })
        .unwrap();
        orch.provider_set(ProviderSetParams {
            provider: "vllm".into(),
            model: Some("swap-model".into()),
            auth_source: Some(ApiAuthSource::Local),
            api_key: None,
            api_key_env: None,
            base_url: Some("https://llm.example.com/v1".into()),
            enabled: Some(true),
            sync_router: true,
        })
        .unwrap();
        let cfg_after = home.load_router_config().unwrap().unwrap();
        let vllm_route = cfg_after
            .routes
            .iter()
            .find(|r| r.provider == "vllm" && r.model == "swap-model")
            .unwrap();
        assert_eq!(vllm_route.api_key_env, None);

        let mut bad_cfg = cfg_after.clone();
        bad_cfg
            .routes
            .iter_mut()
            .find(|r| r.provider == "vllm" && r.model == "swap-model")
            .unwrap()
            .api_key_env = Some("OPENAI_API_KEY".into());
        assert!(jeo_bot_policy::validate_router_config(&bad_cfg).is_err());

        let mut test_env = std::collections::BTreeMap::new();
        test_env.insert("OPENAI_API_KEY".into(), "sk-should-not-leak".into());
        let sr = jeo_bot_ai::SmartRouterProvider::new(home.clone()).with_test_env(test_env);
        assert!(sr
            .resolve_route_api_key_for_url(
                "vllm",
                Some("OPENAI_API_KEY"),
                Some("https://llm.example.com/v1")
            )
            .is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
