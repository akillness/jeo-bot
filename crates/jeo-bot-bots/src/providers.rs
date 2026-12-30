//! Unified OAuth + API/local provider & model management on `BotOrchestrator`.

use crate::{BotOrchestrator, BotsError, EditBotParams};
use jeo_bot_ai::{
    default_route_for_provider, origin_bound_stored_key, probe_ollama_reachable,
    probe_openai_compat_models, DEFAULT_OLLAMA_HOST, DEFAULT_OLLAMA_PROBE_TIMEOUT_MS,
};
use jeo_bot_policy::{
    canonical_url_origin, default_api_key_env_for_provider, validate_api_key_secret_format,
    validate_api_vault_provider_name, validate_env_var_name, validate_provider_base_url,
    validate_provider_base_url_with_local_opt_in, validate_router_config,
    validate_router_model_name, validate_router_provider_name,
};
use jeo_bot_store::now_iso;
use jeo_bot_types::{
    api_provider_default_base_url, api_provider_default_model, api_provider_display_name,
    curated_models_for_api_provider, AgentRole, ApiAuthSource, ApiProviderStatus, CliAgentKind,
    LoginRouterSnapshot, ProviderCredentialEntry, ProviderRouteEntry, RouterConfig, RouterProfile,
    RoutingStrategy, ThinkingLevel, API_PROVIDER_NAMES,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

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
    pub allow_local: bool,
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
            .field("allow_local", &self.allow_local)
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
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |m: &str| {
        let trimmed = m.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    };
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

impl BotOrchestrator {
    pub fn try_list_api_providers(
        &self,
        probe_ollama: bool,
    ) -> Result<Vec<ApiProviderStatus>, BotsError> {
        let creds = self.home.load_provider_credentials()?;
        let router_cfg = self.home.load_router_config().ok().flatten();
        let mut out = Vec::with_capacity(API_PROVIDER_NAMES.len());

        for prov in API_PROVIDER_NAMES {
            let entry = creds.providers.get(prov);
            let default_base = api_provider_default_base_url(prov).to_string();
            let env_base = match prov {
                "ollama" => std::env::var("OLLAMA_HOST")
                    .ok()
                    .map(|s| jeo_bot_ai::normalize_ollama_host(&s))
                    .filter(|s| !s.is_empty())
                    .filter(|u| validate_provider_base_url("ollama", u).is_ok()),
                "deepseek" => std::env::var("DEEPSEEK_BASE_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .filter(|u| validate_provider_base_url("deepseek", u).is_ok()),
                "lmstudio" => std::env::var("LM_STUDIO_BASE_URL")
                    .ok()
                    .map(|s| jeo_bot_ai::normalize_ollama_host(&s))
                    .filter(|s| !s.is_empty())
                    .filter(|u| validate_provider_base_url("lmstudio", u).is_ok()),
                "llama-cpp" => std::env::var("LLAMA_CPP_BASE_URL")
                    .ok()
                    .map(|s| jeo_bot_ai::normalize_ollama_host(&s))
                    .filter(|s| !s.is_empty())
                    .filter(|u| validate_provider_base_url("llama-cpp", u).is_ok()),
                "vllm" => std::env::var("VLLM_BASE_URL")
                    .ok()
                    .map(|s| jeo_bot_ai::normalize_ollama_host(&s))
                    .filter(|s| !s.is_empty())
                    .filter(|u| validate_provider_base_url("vllm", u).is_ok()),
                "openai-compat" => std::env::var("OPENAI_COMPAT_BASE_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty()),
                _ => None,
            };
            let base_url = entry.and_then(|e| e.base_url.clone()).or(env_base);
            let allow_local = entry.is_some_and(|e| e.allow_local)
                || matches!(prov, "ollama" | "lmstudio" | "llama-cpp" | "vllm");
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
            let effective_base = base_url
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(default_base.as_str());
            let has_stored_key = entry.is_some_and(ProviderCredentialEntry::has_stored_key);
            // S-L4: Only mark Origin-bound when a stored API key actually exists and binds to effective_base.
            let key_origin_bound = has_stored_key
                && entry
                    .is_some_and(|e| origin_bound_stored_key(prov, e, effective_base).is_some());
            let enabled = entry.is_none_or(|e| e.enabled);
            let custom_env = entry.and_then(|e| e.api_key_env.as_deref());
            let (api_key_env, env_key_present) = api_provider_env_ready(prov, custom_env);
            let is_local_provider = matches!(prov, "ollama" | "lmstudio" | "llama-cpp" | "vllm")
                || (prov == "openai-compat" && allow_local);
            let mut discovered_models: Vec<String> = Vec::new();

            let (kind, configured, auth_source, available, availability_reason) = if prov
                == "ollama"
            {
                let host = base_url.as_deref().unwrap_or(DEFAULT_OLLAMA_HOST);
                let host_ok = validate_provider_base_url("ollama", host).is_ok();
                let reachable = if !host_ok {
                    false
                } else if probe_ollama {
                    probe_ollama_reachable(host, DEFAULT_OLLAMA_PROBE_TIMEOUT_MS)
                } else {
                    false
                };
                let is_cfg = entry.is_some() || env_key_present || reachable;
                let (avail, reason) = if !enabled {
                    (false, "disabled".to_string())
                } else if !host_ok {
                    (false, "ollama base_url rejected by SSRF policy".to_string())
                } else if probe_ollama {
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
            } else if matches!(prov, "lmstudio" | "llama-cpp" | "vllm") {
                let host_ok =
                    validate_provider_base_url_with_local_opt_in(prov, effective_base, allow_local)
                        .is_ok();
                // STRICT origin binding: only release stored key to probe when origin matches.
                let probe_key = entry
                    .and_then(|e| origin_bound_stored_key(prov, e, effective_base))
                    .or_else(|| {
                        api_key_env
                            .as_deref()
                            .and_then(|k| std::env::var(k).ok())
                            .filter(|s| !s.trim().is_empty())
                    });
                let reachable = if probe_ollama && host_ok && enabled {
                    match probe_openai_compat_models(
                        prov,
                        effective_base,
                        probe_key.as_deref(),
                        allow_local,
                        DEFAULT_OLLAMA_PROBE_TIMEOUT_MS,
                    ) {
                        Ok(ms) => {
                            discovered_models = ms;
                            true
                        }
                        Err(_) => false,
                    }
                } else {
                    false
                };
                let is_cfg = entry.is_some()
                    || base_url.is_some()
                    || has_stored_key
                    || env_key_present
                    || reachable;
                let auth_src = if has_stored_key {
                    "stored_key"
                } else if env_key_present {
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
                } else if has_stored_key && !key_origin_bound {
                    (
                        false,
                        "stored key origin mismatch (key withheld)".to_string(),
                    )
                } else if probe_ollama {
                    if reachable {
                        (true, format!("{prov} reachable"))
                    } else if is_cfg {
                        (false, format!("{prov} configured but unreachable"))
                    } else {
                        (false, format!("{prov} unreachable"))
                    }
                } else if is_cfg {
                    (true, format!("{prov} local endpoint configured"))
                } else {
                    (false, format!("{prov} not configured"))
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
                let url_ok = if prov == "openai-compat" {
                    !effective_base.is_empty()
                        && validate_provider_base_url_with_local_opt_in(
                            prov,
                            effective_base,
                            allow_local,
                        )
                        .is_ok()
                } else {
                    true
                };
                if probe_ollama && prov == "openai-compat" && url_ok && enabled {
                    let probe_key = entry
                        .and_then(|e| origin_bound_stored_key(prov, e, effective_base))
                        .or_else(|| {
                            api_key_env
                                .as_deref()
                                .and_then(|k| std::env::var(k).ok())
                                .filter(|s| !s.trim().is_empty())
                        });
                    if let Ok(ms) = probe_openai_compat_models(
                        prov,
                        effective_base,
                        probe_key.as_deref(),
                        allow_local,
                        DEFAULT_OLLAMA_PROBE_TIMEOUT_MS,
                    ) {
                        discovered_models = ms;
                    }
                }
                let auth_src = if has_stored_key {
                    "stored_key"
                } else if env_key_present {
                    "env_var"
                } else if let Some(e) = entry {
                    e.auth_source.as_str()
                } else {
                    "none"
                };
                let keyless_ok = prov == "openai-compat" && allow_local && url_ok;
                let (avail, reason) = if !enabled {
                    (false, "disabled".to_string())
                } else if !url_ok {
                    (
                        false,
                        format!("{prov} base_url missing or rejected by SSRF policy"),
                    )
                } else if has_stored_key && !key_origin_bound {
                    (
                        false,
                        "stored key origin mismatch (key withheld)".to_string(),
                    )
                } else if has_stored_key {
                    (
                        true,
                        "stored key in credentials.json (origin-bound)".to_string(),
                    )
                } else if env_key_present {
                    (
                        true,
                        format!(
                            "api key env {} set",
                            api_key_env.as_deref().unwrap_or("API_KEY")
                        ),
                    )
                } else if keyless_ok && entry.is_some() {
                    (true, "openai-compat local endpoint configured".to_string())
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
                    if is_local_provider { "local" } else { "api" }.to_string(),
                    is_cfg,
                    auth_src.to_string(),
                    avail,
                    Some(reason),
                )
            };

            let mut models = collect_api_models(prov, &default_model, router_cfg.as_ref());
            for dm in discovered_models {
                if !models.contains(&dm) {
                    models.push(dm);
                }
            }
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
                availability_reason,
                models,
                allow_local,
                key_origin_bound,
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
                    validate_provider_base_url_with_local_opt_in(
                        &norm,
                        trimmed,
                        params.allow_local,
                    )
                    .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                    Some(Some(trimmed.to_string()))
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
            let default_model = explicit_model.clone().unwrap_or_else(|| {
                prev_default_model
                    .clone()
                    .unwrap_or_else(|| api_provider_default_model(&norm).to_string())
            });
            let base_url = match explicit_base_url_opt.clone() {
                Some(b) => b,
                None => prev.and_then(|e| e.base_url.clone()),
            };
            let allow_local = params.allow_local
                || prev.is_some_and(|e| e.allow_local && params.base_url.is_none());
            let enabled = params
                .enabled
                .unwrap_or_else(|| prev.is_none_or(|e| e.enabled));
            let effective_base = base_url
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| api_provider_default_base_url(&norm));
            let effective_origin = if effective_base.is_empty() {
                None
            } else {
                canonical_url_origin(effective_base)
            };

            let entry = if norm == "ollama" {
                ProviderCredentialEntry {
                    provider: norm.clone(),
                    auth_source: ApiAuthSource::Local,
                    api_key: None,
                    api_key_env: None,
                    base_url,
                    default_model,
                    enabled,
                    allow_local: true,
                    key_origin: None,
                    updated_at: now_iso(),
                }
            } else {
                let keyless_local_capable =
                    matches!(norm.as_str(), "lmstudio" | "llama-cpp" | "vllm")
                        || (norm == "openai-compat" && allow_local);
                let desired_source = match params.auth_source {
                    Some(src) => src,
                    None if explicit_key.is_some() => ApiAuthSource::StoredKey,
                    None if explicit_env.is_some() => ApiAuthSource::EnvVar,
                    None if prev.is_none() && keyless_local_capable => ApiAuthSource::Local,
                    None => prev.map(|e| e.auth_source).unwrap_or(ApiAuthSource::EnvVar),
                };
                match desired_source {
                    ApiAuthSource::Local => {
                        if !keyless_local_capable {
                            return Err(jeo_bot_store::StoreError::InvalidArg(
                                "cloud API providers cannot use auth_source 'local' (set --allow-local for local openai-compat)"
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
                            allow_local: true,
                            key_origin: None,
                            updated_at: now_iso(),
                        }
                    }
                    ApiAuthSource::StoredKey => {
                        // CRITICAL origin-binding guard: changing base_url origin with an existing stored key
                        // MUST be rejected unless the caller supplies a fresh api_key.
                        if explicit_key.is_none() {
                            if let Some(prev_entry) = prev {
                                if prev_entry.has_stored_key() {
                                    let prev_origin = prev_entry.key_origin.clone().or_else(|| {
                                        let pb = prev_entry
                                            .base_url
                                            .as_deref()
                                            .filter(|s| !s.trim().is_empty())
                                            .unwrap_or_else(|| {
                                                api_provider_default_base_url(&norm)
                                            });
                                        (!pb.is_empty()).then(|| canonical_url_origin(pb)).flatten()
                                    });
                                    if prev_origin != effective_origin {
                                        return Err(jeo_bot_store::StoreError::InvalidArg(
                                            "changing base_url origin with an existing stored key requires supplying a new api_key or switching auth_source"
                                                .to_string(),
                                        ));
                                    }
                                }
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
                            allow_local,
                            key_origin: effective_origin,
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
                        ProviderCredentialEntry {
                            provider: norm.clone(),
                            auth_source: ApiAuthSource::EnvVar,
                            api_key: None,
                            api_key_env: env_name,
                            base_url,
                            default_model,
                            enabled,
                            allow_local,
                            key_origin: None,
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
                let route_base_for_sync = if norm == "openai-compat" && entry.allow_local {
                    None
                } else {
                    entry.base_url.clone()
                };
                let apply_entry_to_route = |existing_route: &mut ProviderRouteEntry| {
                    existing_route.enabled = entry.enabled;
                    if norm == "openai-compat" && entry.allow_local {
                        existing_route.base_url = None;
                    } else if has_explicit_base_url || existing_route.base_url.is_none() {
                        existing_route.base_url = route_base_for_sync.clone();
                    }
                    if has_explicit_api_key_env {
                        existing_route.api_key_env = entry.api_key_env.clone();
                    } else if !is_non_default_api_key_env(
                        &norm,
                        existing_route.api_key_env.as_deref(),
                    ) {
                        existing_route.api_key_env =
                            if entry.auth_source == ApiAuthSource::StoredKey {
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
                    route.base_url = route_base_for_sync.clone();
                    route.enabled = entry.enabled;
                    route.api_key_env = if entry.auth_source == ApiAuthSource::StoredKey {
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
                        if min_p > 1 && !cfg.routes.iter().any(|r| r.priority == min_p - 1) {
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
                    "bot '@{slug}' has role 'coding' and requires a logged-in coding CLI agent (agy, claude, codex, jeo, gemini, opencode, pi); API provider '{norm}' cannot run coding tasks — select a coding CLI agent or switch the bot role to 'chat' (`jeo-bot edit {slug} --role chat`)"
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

        let (kind, chosen_model, api_cred_entry) = if let Some(agent) =
            CliAgentKind::from_provider_name(&norm)
        {
            let snap = self.auth_status(false, params.claude_config_dir.as_deref());
            let st = snap.agents.iter().find(|a| a.agent == agent);
            if !st.is_some_and(|a| a.logged_in) {
                return Err(BotsError::InvalidArg(format!(
                        "OAuth provider '{norm}' is not logged in; run `jeo-bot auth login {}` (or configure an API provider via `jeo-bot provider set <provider> ...`)",
                        agent.as_str()
                    )));
            }
            let model = explicit_model
                .or(existing_route_model)
                .or_else(|| st.and_then(|a| a.default_model.clone()))
                .or_else(|| default_route_for_provider(&norm).map(|r| r.model))
                .unwrap_or_else(|| "default".to_string());
            ("oauth".to_string(), model, None)
        } else {
            let creds = self.home.load_provider_credentials()?;
            let cred_entry = creds.providers.get(&norm).cloned();
            let statuses = self.try_list_api_providers(false)?;
            let st = statuses.iter().find(|p| p.provider == norm);
            if !st.is_some_and(|s| s.available) {
                let hint = if norm == "ollama" {
                    "start local Ollama or configure it via `jeo-bot provider set ollama --base-url http://127.0.0.1:11434`"
                            .to_string()
                } else {
                    format!(
                            "API provider '{norm}' is not configured; run `jeo-bot provider set {norm} --api-key-stdin` or `--api-key-env <VAR>` (or login to an OAuth agent via `jeo-bot auth login <agent>`)"
                        )
                };
                return Err(BotsError::InvalidArg(hint));
            }
            let model = explicit_model
                .or_else(|| {
                    cred_entry
                        .as_ref()
                        .map(|e| e.default_model.clone())
                        .filter(|m| !m.trim().is_empty())
                })
                .or(existing_route_model)
                .unwrap_or_else(|| api_provider_default_model(&norm).to_string());
            let kind_label = if norm == "ollama" { "local" } else { "api" };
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
                let mut indexed: Vec<(usize, jeo_bot_types::ProviderRouteEntry)> =
                    cfg.routes.into_iter().enumerate().collect();
                let mut selected = if let Some(idx) = match_idx {
                    let pos = indexed
                        .iter()
                        .position(|(orig_idx, _)| *orig_idx == idx)
                        .expect("match index exists");
                    let (_, mut r) = indexed.remove(pos);
                    r.enabled = true;
                    r.priority = 1;
                    if !r.profiles.contains(&RouterProfile::Default) {
                        r.profiles.push(RouterProfile::Default);
                    }
                    if let Some(ref entry) = cred_c {
                        if norm_c == "openai-compat" && entry.allow_local {
                            r.base_url = None;
                        } else if r.base_url.is_none() {
                            r.base_url = entry.base_url.clone();
                        }
                        if !is_non_default_api_key_env(&norm_c, r.api_key_env.as_deref()) {
                            r.api_key_env = if entry.auth_source == ApiAuthSource::StoredKey {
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
                    route.priority = 1;
                    if !route.profiles.contains(&RouterProfile::Default) {
                        route.profiles.push(RouterProfile::Default);
                    }
                    if let Some(ref entry) = cred_c {
                        route.base_url = if norm_c == "openai-compat" && entry.allow_local {
                            None
                        } else {
                            entry.base_url.clone()
                        };
                        route.api_key_env = if entry.auth_source == ApiAuthSource::StoredKey {
                            None
                        } else {
                            entry.api_key_env.clone()
                        };
                    }
                    route
                };
                selected.priority = 1;
                // Sort ALL remaining routes (siblings + other providers) by (current_priority, original_index)
                // before renumbering so higher-priority routes always stay ahead of lower-priority ones.
                indexed.sort_by_key(|(orig_idx, r)| (r.priority, *orig_idx));
                let mut reordered = Vec::with_capacity(indexed.len() + 1);
                reordered.push(selected);
                for (pos, (_, mut r)) in indexed.into_iter().enumerate() {
                    r.priority = ((pos + 1) as u32).saturating_mul(10);
                    reordered.push(r);
                }
                cfg.routes = reordered;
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

    /// Per-bot independent multi-provider targeting (`agy`, `codex`, `claude`, `jeo`, `gemini`,
    /// `opencode`, `pi`, all 11 ACP agents, all 10 API/local providers, or `router`).
    /// Atomically persists to `bots/<slug>/bot.json` (`0600`) and appends an audit event.
    pub fn bot_set_provider(
        &self,
        slug: &str,
        provider: &str,
        model: Option<&str>,
        account_id: Option<&str>,
    ) -> Result<jeo_bot_types::BotConfig, BotsError> {
        if provider.trim().to_ascii_lowercase().starts_with("router:") {
            return Err(BotsError::InvalidArg(
                "per-bot router:<profile> is not supported on bot config; use 'router' and select router:<profile> per task/run or set default_profile in router.json"
                    .to_string(),
            ));
        }
        let canonical = crate::sessions::canonicalize_session_provider(provider)?;
        let clean_model = model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let clean_acct = account_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if canonical == "router" && clean_model.is_some() {
            return Err(BotsError::InvalidArg(
                "model requires an explicit named provider".to_string(),
            ));
        }
        if let Some(ref m) = clean_model {
            validate_router_model_name(m).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        }
        let (agent_opt, provider_opt) = if canonical == "router" {
            (None, Some("router".to_string()))
        } else if let Ok(agent) = CliAgentKind::from_str(&canonical) {
            (Some(agent), Some(agent.provider_name().to_string()))
        } else {
            (None, Some(canonical.clone()))
        };

        let existing_bot = self.home.load_bot(slug)?;
        let prev_canonical = existing_bot
            .agent
            .map(|a| a.as_str().to_string())
            .or_else(|| existing_bot.provider.clone());
        let switching_provider = prev_canonical.as_deref() != Some(canonical.as_str());

        let params = EditBotParams {
            model: clean_model.clone(),
            provider: provider_opt,
            agent: agent_opt,
            managed_account: clean_acct.clone(),
            clear_agent: agent_opt.is_none(),
            clear_model: (switching_provider && clean_model.is_none()) || canonical == "router",
            clear_managed_account: switching_provider && clean_acct.is_none(),
            ..Default::default()
        };
        let updated = self.edit_bot(slug, params)?;
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                "provider",
                "bot_set_provider",
                Some(slug),
                None,
                serde_json::json!({
                    "provider": canonical,
                    "agent": updated.agent.map(|a| a.as_str()),
                    "model": updated.model,
                    "account": updated.managed_account,
                }),
            );
        }
        Ok(updated)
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
                allow_local: false,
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
            allow_local: false,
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
            allow_local: false,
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
                    allow_local: false,
                    enabled: Some(true),
                    sync_router: sync_r,
                })
                .unwrap_err()
                .to_string();
            assert!(!err.contains(pasted), "{err}");
            assert!(!home.credentials_path().exists());
            assert!(!home.router_config_path().exists());
        }

        // M3: sync openai -> unset openai (0-route router.json) -> unsynced gemini vault key still works in Auto!
        orch.provider_set(ProviderSetParams {
            provider: "openai".into(),
            model: Some("gpt-4.1-mini".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some("sk-proj-OPENAIKEY123456".into()),
            api_key_env: None,
            base_url: None,
            allow_local: false,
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
        // Live check with zero routes + gemini stored key must NOT fail with "no logged-in agents or available routes"
        // (it should resolve to gemini and attempt HTTP rather than returning router empty-route error).
        orch.provider_set(ProviderSetParams {
            provider: "gemini".into(),
            model: Some("gemini-2.5-flash".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some("AIzaSySYNTHETICGEMINIKEY123456".into()),
            api_key_env: None,
            base_url: None,
            allow_local: false,
            enabled: Some(true),
            sync_router: false,
        })
        .unwrap();
        let live_err = orch
            .complete_chat(&ChatRequest {
                bot_slug: "sec".into(),
                user_prompt: "ping".into(),
                dry_run: false,
                timeout_secs: Some(1),
                ..Default::default()
            })
            .unwrap_err()
            .to_string();
        assert!(
            !live_err.contains("no logged-in agents or available routes"),
            "0-route router.json blocked Auto fallback: {live_err}"
        );
        orch.provider_unset("gemini", false).unwrap();

        // M4: coding-role bot rejects provider_select with non-CLI API provider.
        orch.provider_set(ProviderSetParams {
            provider: "openai".into(),
            model: Some("gpt-4.1".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some("sk-proj-CODINGTESTKEY123456".into()),
            api_key_env: None,
            base_url: None,
            allow_local: false,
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
            let closed_port = {
                let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                l.local_addr().unwrap().port()
            };
            orch.provider_unset("openai", false).unwrap();
            orch.provider_set(ProviderSetParams {
                provider: "ollama".into(),
                model: Some("llama3.2".into()),
                auth_source: Some(ApiAuthSource::Local),
                api_key: None,
                api_key_env: None,
                base_url: Some(format!("http://127.0.0.1:{closed_port}")),
                allow_local: true,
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
                allow_local: true,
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
                allow_local: false,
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

    #[test]
    fn s_l4_key_origin_bound_only_when_stored_key_present() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-sl4-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();

        orch.provider_set(ProviderSetParams {
            provider: "lmstudio".into(),
            model: Some("local-m".into()),
            auth_source: Some(ApiAuthSource::Local),
            api_key: None,
            api_key_env: None,
            base_url: Some("http://127.0.0.1:1234/v1".into()),
            allow_local: true,
            enabled: Some(true),
            sync_router: false,
        })
        .unwrap();
        orch.provider_set(ProviderSetParams {
            provider: "openai-compat".into(),
            model: Some("custom-m".into()),
            auth_source: Some(ApiAuthSource::StoredKey),
            api_key: Some("sk-sl4-test-123456".into()),
            api_key_env: None,
            base_url: Some("http://127.0.0.1:1235/v1".into()),
            allow_local: true,
            enabled: Some(true),
            sync_router: false,
        })
        .unwrap();

        let statuses = orch.list_api_providers(false);
        let lms = statuses.iter().find(|p| p.provider == "lmstudio").unwrap();
        let oc = statuses
            .iter()
            .find(|p| p.provider == "openai-compat")
            .unwrap();
        assert!(!lms.key_origin_bound, "keyless lmstudio must be false");
        assert!(oc.key_origin_bound, "keyed openai-compat must be true");

        let _ = fs::remove_dir_all(&dir);
    }
}
