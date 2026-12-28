//! Unified OAuth + API/local provider & model management on `BotOrchestrator`.

use crate::{BotOrchestrator, BotsError, EditBotParams};
use jeo_bot_ai::{
    default_route_for_provider, probe_ollama_reachable, DEFAULT_OLLAMA_HOST,
    DEFAULT_OLLAMA_PROBE_TIMEOUT_MS,
};
use jeo_bot_policy::{
    default_api_key_env_for_provider, validate_api_key_secret_format,
    validate_api_vault_provider_name, validate_env_var_name, validate_provider_base_url,
    validate_router_config, validate_router_model_name, validate_router_provider_name,
};
use jeo_bot_store::now_iso;
use jeo_bot_types::{
    api_provider_default_base_url, api_provider_default_model, api_provider_display_name,
    curated_models_for_api_provider, ApiAuthSource, ApiProviderStatus, CliAgentKind,
    LoginRouterSnapshot, ProviderCredentialEntry, RouterConfig, RouterProfile, RoutingStrategy,
    ThinkingLevel, API_PROVIDER_NAMES,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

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
    pub fn list_api_providers(&self, probe_ollama: bool) -> Vec<ApiProviderStatus> {
        let creds = self.home.load_provider_credentials().unwrap_or_default();
        let router_cfg = self.home.load_router_config().ok().flatten();
        let mut out = Vec::with_capacity(API_PROVIDER_NAMES.len());

        for prov in API_PROVIDER_NAMES {
            let entry = creds.providers.get(prov);
            let default_base = api_provider_default_base_url(prov).to_string();
            let base_url = entry.and_then(|e| e.base_url.clone()).or_else(|| {
                if prov == "ollama" {
                    std::env::var("OLLAMA_HOST")
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .filter(|u| validate_provider_base_url("ollama", u).is_ok())
                } else {
                    None
                }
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

            let (kind, configured, auth_source, available, availability_reason) =
                if prov == "ollama" {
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

            let models = collect_api_models(prov, &default_model, router_cfg.as_ref());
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
                updated_at: entry
                    .map(|e| e.updated_at.clone())
                    .filter(|s| !s.is_empty()),
            });
        }
        out
    }

    pub fn provider_list(
        &self,
        refresh_oauth: bool,
        probe_ollama: bool,
        claude_config_dir: Option<&str>,
    ) -> ProviderListResult {
        let oauth_providers = self
            .auth_status(refresh_oauth, claude_config_dir)
            .sanitized();
        let api_providers = self.list_api_providers(probe_ollama);
        let router_cfg = self.home.load_router_config().ok().flatten();
        let primary_route = router_cfg.as_ref().and_then(|c| {
            c.routes
                .iter()
                .filter(|r| r.enabled)
                .min_by_key(|r| r.priority)
        });
        let ready_oauth_count = oauth_providers.logged_in_agents.len();
        let ready_api_count = api_providers.iter().filter(|p| p.available).count();

        ProviderListResult {
            oauth_providers,
            api_providers,
            router_configured: router_cfg.is_some(),
            primary_provider: primary_route.map(|r| r.provider.clone()),
            primary_model: primary_route.map(|r| r.model.clone()),
            ready_oauth_count,
            ready_api_count,
        }
    }

    pub fn provider_set(&self, params: ProviderSetParams) -> Result<ProviderSetResult, BotsError> {
        let norm = validate_api_vault_provider_name(&params.provider)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let existing_file = self.home.load_provider_credentials()?;
        let prev = existing_file.providers.get(&norm);

        let default_model = match params
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(m) => {
                validate_router_model_name(m).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                m.to_string()
            }
            None => prev
                .map(|e| e.default_model.clone())
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| api_provider_default_model(&norm).to_string()),
        };

        let base_url = match params.base_url {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    validate_provider_base_url(&norm, trimmed)
                        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                    Some(trimmed.to_string())
                }
            }
            None => prev.and_then(|e| e.base_url.clone()),
        };

        let enabled = params
            .enabled
            .unwrap_or_else(|| prev.is_none_or(|e| e.enabled));

        let entry = if norm == "ollama" {
            if params.api_key.is_some() || params.api_key_env.is_some() {
                return Err(BotsError::InvalidArg(
                    "ollama is a local provider and does not accept api_key or api_key_env"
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
        } else {
            let explicit_key = params
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(validate_api_key_secret_format)
                .transpose()
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            let explicit_env = params
                .api_key_env
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|v| {
                    validate_env_var_name("api_key_env", v)?;
                    Ok::<String, BotsError>(v.to_string())
                })
                .transpose()?;

            let desired_source = match params.auth_source {
                Some(src) => src,
                None if explicit_key.is_some() => ApiAuthSource::StoredKey,
                None if explicit_env.is_some() => ApiAuthSource::EnvVar,
                None => prev.map(|e| e.auth_source).unwrap_or(ApiAuthSource::EnvVar),
            };

            match desired_source {
                ApiAuthSource::Local => {
                    return Err(BotsError::InvalidArg(
                        "cloud API providers cannot use auth_source 'local'".to_string(),
                    ));
                }
                ApiAuthSource::StoredKey => {
                    let key_to_store = explicit_key
                        .or_else(|| prev.and_then(|e| e.api_key.clone()))
                        .ok_or_else(|| {
                            BotsError::InvalidArg(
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
                        .or_else(|| prev.and_then(|e| e.api_key_env.clone()))
                        .or_else(|| default_api_key_env_for_provider(&norm).map(str::to_string));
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

        self.home.upsert_provider_credential(entry.clone())?;

        let mut total_routes = self
            .home
            .load_router_config()?
            .map_or(0, |c| c.routes.len());
        let mut synced_router = false;
        if params.sync_router {
            let norm_c = norm.clone();
            let entry_c = entry.clone();
            total_routes = self.with_router_config_lease(|| {
                let mut cfg = self
                    .home
                    .load_router_config()?
                    .unwrap_or_else(RouterConfig::default);
                if let Some(existing_route) = cfg.routes.iter_mut().find(|r| r.provider == norm_c) {
                    existing_route.model = entry_c.default_model.clone();
                    existing_route.base_url = entry_c.base_url.clone();
                    existing_route.enabled = entry_c.enabled;
                    // Stored key must leave route.api_key_env unset so credentials.json
                    // takes precedence over ambient default env vars while keeping explicit overrides possible.
                    existing_route.api_key_env = if entry_c.auth_source == ApiAuthSource::StoredKey
                    {
                        None
                    } else {
                        entry_c.api_key_env.clone()
                    };
                } else if let Some(mut route) = default_route_for_provider(&norm_c) {
                    route.model = entry_c.default_model.clone();
                    route.base_url = entry_c.base_url.clone();
                    route.enabled = entry_c.enabled;
                    route.api_key_env = if entry_c.auth_source == ApiAuthSource::StoredKey {
                        None
                    } else {
                        entry_c.api_key_env.clone()
                    };
                    cfg.routes.push(route);
                }
                validate_router_config(&cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                let saved = self.home.save_router_config(&cfg)?;
                Ok(saved.routes.len())
            })?;
            synced_router = true;
        }

        let status = self
            .list_api_providers(false)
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

        let existing_router = self.home.load_router_config()?;
        let existing_route_model = existing_router
            .as_ref()
            .and_then(|c| c.routes.iter().find(|r| r.provider == norm))
            .map(|r| r.model.clone());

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
            let statuses = self.list_api_providers(false);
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
                let mut found = false;
                for r in &mut cfg.routes {
                    if r.provider == norm_c {
                        r.model = model_c.clone();
                        r.enabled = true;
                        r.priority = 1;
                        if !r.profiles.contains(&RouterProfile::Default) {
                            r.profiles.push(RouterProfile::Default);
                        }
                        if let Some(ref entry) = cred_c {
                            r.base_url = entry.base_url.clone();
                            r.api_key_env = if entry.auth_source == ApiAuthSource::StoredKey {
                                None
                            } else {
                                entry.api_key_env.clone()
                            };
                        }
                        found = true;
                    }
                }
                if !found {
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
                        route.base_url = entry.base_url.clone();
                        route.api_key_env = if entry.auth_source == ApiAuthSource::StoredKey {
                            None
                        } else {
                            entry.api_key_env.clone()
                        };
                    }
                    cfg.routes.insert(0, route);
                }
                // Shift all other routes deterministically after priority 1.
                let mut next_prio = 10u32;
                for r in &mut cfg.routes {
                    if r.provider != norm_c {
                        r.priority = next_prio;
                        next_prio = next_prio.saturating_add(10);
                    }
                }
                cfg.routes.sort_by_key(|r| (r.priority, r.provider.clone()));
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
        let api_statuses = self.list_api_providers(probe_ollama);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::{random_hex, BotHome};
    use jeo_bot_types::AccessMode;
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
        let listed = orch.provider_list(false, false, None);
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
}
