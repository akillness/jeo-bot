//! Orca-style Agent Login & Model Router orchestration and dual-role Coding Agent execution.

use crate::{BotOrchestrator, BotsError, SubmitTaskOptions};
use jeo_bot_ai::{
    default_route_for_provider, AgentBinaryOverrides, AgentLoginManager, AiError, CliCodingRequest,
    SmartRouterProvider,
};
use jeo_bot_policy::{
    clamp_fallback_hops, compute_jev_receipt_v2, evaluate_coding_agent_policy, redact_secrets,
    sha256_hex, strip_ansi_bidi_and_controls, validate_agent_model_id,
    validate_coding_workspace_path, validate_orca_account_selector, validate_router_config,
};
use jeo_bot_types::{
    mask_email_in_text, redact_workspace_display, sanitize_agent_text, AgentAuthStatus,
    AgentModelInfo, AgentRole, CliAgentKind, CodingExecutionPlan, CodingRunResult, ExecutionMode,
    JevAttestationTier, JevBackendKind, LoginRouterSnapshot, RouterConfig, RouterProfile,
    RoutingStrategy, ThinkingLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Instant;

const DEFAULT_CODING_TIMEOUT_SECS: u64 = 180;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthSelectRole {
    Chat,
    Coding,
    #[default]
    Both,
}

impl AuthSelectRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Coding => "coding",
            Self::Both => "both",
        }
    }
}

impl FromStr for AuthSelectRole {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "chat" => Ok(Self::Chat),
            "coding" | "code" => Ok(Self::Coding),
            "both" | "all" => Ok(Self::Both),
            _ => Err("invalid role (expected: chat, coding, both)".to_string()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthLoginResult {
    pub agent: CliAgentKind,
    pub via_orca: bool,
    pub exit_code: i32,
    pub status: AgentAuthStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_router: Option<SyncRouterResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthLogoutResult {
    pub agent: CliAgentKind,
    pub exit_code: i32,
    pub status: AgentAuthStatus,
}

#[derive(Debug, Clone)]
pub struct AuthSelectParams {
    pub agent: CliAgentKind,
    pub account: Option<String>,
    pub model: Option<String>,
    pub role: AuthSelectRole,
    pub claude_config_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthSelectResult {
    pub agent: CliAgentKind,
    pub role: AuthSelectRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orca_account_selected: Option<String>,
    pub orca_applies_to_direct_cli: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orca_note: Option<String>,
    pub updated_routes: usize,
    pub router_path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncRouterResult {
    pub added_routes: Vec<String>,
    pub kept_existing_routes: usize,
    pub skipped_logged_out: Vec<CliAgentKind>,
    pub total_routes: usize,
    pub router_path: String,
}

#[derive(Debug, Clone)]
pub struct CodingTaskOptions {
    pub agent: Option<CliAgentKind>,
    pub model: Option<String>,
    pub workspace: PathBuf,
    pub bot_slug: Option<String>,
    pub thinking: Option<ThinkingLevel>,
    pub profile: Option<RouterProfile>,
    pub timeout_secs: Option<u64>,
    pub parent_task_id: Option<u64>,
    pub dry_run: bool,
    pub confirm_owner: bool,
    pub http_origin: bool,
    pub claude_config_dir: Option<String>,
}

fn sanitize_line(s: &str) -> String {
    let stripped = strip_ansi_bidi_and_controls(s);
    redact_secrets(&stripped).text.trim().to_string()
}

fn is_retryable_coding_error(err: &AiError) -> bool {
    match err {
        AiError::Cli {
            retryable: true,
            message,
            ..
        } => jeo_bot_ai::is_pre_exec_coding_retryable_raw(message),
        _ => false,
    }
}

/// Convert an Orca account selector (`system`, non-email ID, `orca-idx:N`, or email)
/// into a non-PII opaque reference suitable for persisting in `bot.json` (L-d).
pub(crate) fn resolve_opaque_orca_account(
    bins: &AgentBinaryOverrides,
    agent: Option<CliAgentKind>,
    raw: &str,
) -> Result<String, BotsError> {
    let clean =
        validate_orca_account_selector(raw).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
    if clean.eq_ignore_ascii_case("system") {
        return Ok("system".to_string());
    }
    let real_id = if let Some(idx_str) = clean.strip_prefix("orca-idx:") {
        let idx: usize = idx_str.parse().map_err(|_| {
            BotsError::InvalidArg("invalid orca account selector index".to_string())
        })?;
        let Some(kind) = agent else {
            return Err(BotsError::InvalidArg(
                "orca-idx selector requires --agent".to_string(),
            ));
        };
        let listed = bins.orca_bridge().list_accounts();
        listed
            .by_agent
            .get(&kind)
            .and_then(|p| p.accounts.get(idx))
            .map(|a| a.id.clone())
            .ok_or_else(|| {
                BotsError::InvalidArg(
                    "selected Orca account index no longer exists; refresh and retry".to_string(),
                )
            })?
    } else if let Some(kind) = agent {
        let listed = bins.orca_bridge().list_accounts();
        listed
            .by_agent
            .get(&kind)
            .and_then(|p| {
                p.accounts
                    .iter()
                    .find(|a| {
                        a.id == clean
                            || a.email.as_deref() == Some(clean.as_str())
                            || a.label.as_deref() == Some(clean.as_str())
                    })
                    .map(|a| a.id.clone())
            })
            .unwrap_or_else(|| clean.clone())
    } else {
        clean.clone()
    };
    if real_id.contains('@') {
        Ok(format!(
            "orca-ref:{}",
            &sha256_hex(real_id.as_bytes())[..12]
        ))
    } else {
        Ok(real_id)
    }
}

impl BotOrchestrator {
    pub fn auth_status(
        &self,
        refresh: bool,
        claude_config_dir: Option<&str>,
    ) -> LoginRouterSnapshot {
        self.auth_status_with_bins(&self.binary_overrides, refresh, claude_config_dir)
    }

    pub fn auth_status_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        refresh: bool,
        claude_config_dir: Option<&str>,
    ) -> LoginRouterSnapshot {
        AgentLoginManager::new(bins.clone()).discover(refresh, claude_config_dir)
    }

    pub fn auth_models(
        &self,
        agent: Option<CliAgentKind>,
        include_all: bool,
        refresh: bool,
        claude_config_dir: Option<&str>,
    ) -> Vec<AgentModelInfo> {
        self.auth_models_with_bins(
            &self.binary_overrides,
            agent,
            include_all,
            refresh,
            claude_config_dir,
        )
    }

    pub fn auth_models_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        agent: Option<CliAgentKind>,
        include_all: bool,
        refresh: bool,
        claude_config_dir: Option<&str>,
    ) -> Vec<AgentModelInfo> {
        let snap = self.auth_status_with_bins(bins, refresh, claude_config_dir);
        let mut out = Vec::new();
        for st in snap.agents {
            if let Some(filter) = agent {
                if st.agent != filter {
                    continue;
                }
            }
            for model in st.models {
                if include_all || model.available {
                    out.push(model);
                }
            }
        }
        out
    }

    pub fn auth_login(
        &self,
        agent: CliAgentKind,
        via_orca: bool,
        device_auth: bool,
        sync_router: bool,
    ) -> Result<AuthLoginResult, BotsError> {
        self.auth_login_with_stdio(agent, via_orca, device_auth, sync_router, false)
    }

    pub fn auth_login_with_stdio(
        &self,
        agent: CliAgentKind,
        via_orca: bool,
        device_auth: bool,
        sync_router: bool,
        stdout_to_stderr: bool,
    ) -> Result<AuthLoginResult, BotsError> {
        self.auth_login_with_bins_and_stdio(
            &self.binary_overrides,
            agent,
            via_orca,
            device_auth,
            sync_router,
            stdout_to_stderr,
        )
    }

    pub fn auth_login_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        agent: CliAgentKind,
        via_orca: bool,
        device_auth: bool,
        sync_router: bool,
    ) -> Result<AuthLoginResult, BotsError> {
        self.auth_login_with_bins_and_stdio(bins, agent, via_orca, device_auth, sync_router, false)
    }

    pub fn auth_login_with_bins_and_stdio(
        &self,
        bins: &AgentBinaryOverrides,
        agent: CliAgentKind,
        via_orca: bool,
        device_auth: bool,
        sync_router: bool,
        stdout_to_stderr: bool,
    ) -> Result<AuthLoginResult, BotsError> {
        let mgr = AgentLoginManager::new(bins.clone());
        let exit_code = mgr.run_login_with_stdio(agent, via_orca, device_auth, stdout_to_stderr)?;
        let status = mgr.probe_single(agent, None);
        let synced_router = if sync_router && exit_code == 0 && status.logged_in {
            Some(self.auth_sync_router_with_bins(bins, None)?)
        } else {
            None
        };
        Ok(AuthLoginResult {
            agent,
            via_orca,
            exit_code,
            status,
            synced_router,
        })
    }

    pub fn auth_logout(&self, agent: CliAgentKind) -> Result<AuthLogoutResult, BotsError> {
        self.auth_logout_with_stdio(agent, false)
    }

    pub fn auth_logout_with_stdio(
        &self,
        agent: CliAgentKind,
        stdout_to_stderr: bool,
    ) -> Result<AuthLogoutResult, BotsError> {
        self.auth_logout_with_bins_and_stdio(&self.binary_overrides, agent, stdout_to_stderr)
    }

    pub fn auth_logout_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        agent: CliAgentKind,
    ) -> Result<AuthLogoutResult, BotsError> {
        self.auth_logout_with_bins_and_stdio(bins, agent, false)
    }

    pub fn auth_logout_with_bins_and_stdio(
        &self,
        bins: &AgentBinaryOverrides,
        agent: CliAgentKind,
        stdout_to_stderr: bool,
    ) -> Result<AuthLogoutResult, BotsError> {
        let mgr = AgentLoginManager::new(bins.clone());
        let exit_code = mgr.run_logout_with_stdio(agent, stdout_to_stderr)?;
        let status = mgr.probe_single(agent, None);
        Ok(AuthLogoutResult {
            agent,
            exit_code,
            status,
        })
    }

    pub fn auth_select(&self, params: AuthSelectParams) -> Result<AuthSelectResult, BotsError> {
        self.auth_select_with_bins(&self.binary_overrides, params)
    }

    pub fn auth_select_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        params: AuthSelectParams,
    ) -> Result<AuthSelectResult, BotsError> {
        let clean_model = params
            .model
            .as_deref()
            .map(validate_agent_model_id)
            .transpose()
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let mgr = AgentLoginManager::new(bins.clone());
        let status = mgr.probe_single(params.agent, params.claude_config_dir.as_deref());
        let mut warnings = Vec::new();
        let mut effective_role = params.role;

        if effective_role == AuthSelectRole::Chat && !status.supports_chat {
            return Err(BotsError::InvalidArg(format!(
                "agent '{}' does not support read-only chat role; select `--role coding`",
                params.agent.as_str()
            )));
        }
        if effective_role == AuthSelectRole::Both && !status.supports_chat {
            warnings.push(format!(
                "agent '{}' is coding-only (no verified read-only chat flag); scoping route to coding profile",
                params.agent.as_str()
            ));
            effective_role = AuthSelectRole::Coding;
        }
        if !status.logged_in {
            warnings.push(format!(
                "agent '{}' is not currently logged in; run `{}` before live execution",
                params.agent.as_str(),
                params.agent.login_hint()
            ));
        }
        if let Some(ref m) = clean_model {
            if !status.models.is_empty() && !status.models.iter().any(|info| info.id == *m) {
                warnings.push(format!(
                    "model '{m}' is not in {}'s discovered/catalog model list",
                    params.agent.as_str()
                ));
            }
        }

        let mut orca_account_selected: Option<String> = None;
        let mut orca_account_persisted: Option<String> = None;
        let mut orca_applies_to_direct_cli = false;
        let mut orca_note = None;

        if let Some(ref acct) = params.account {
            let clean_acct = validate_orca_account_selector(acct)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            let bridge = bins.orca_bridge();
            let (select_target, resolved_opaque_id) = if clean_acct.eq_ignore_ascii_case("system") {
                ("system".to_string(), "system".to_string())
            } else if let Some(idx_str) = clean_acct.strip_prefix("orca-idx:") {
                let idx: usize = idx_str.parse().map_err(|_| {
                    BotsError::InvalidArg("invalid orca account selector index".to_string())
                })?;
                let listed = bridge.list_accounts();
                let acct_entry = listed
                    .by_agent
                    .get(&params.agent)
                    .and_then(|p| p.accounts.get(idx))
                    .ok_or_else(|| {
                        BotsError::InvalidArg(
                            "selected Orca account index no longer exists; refresh and retry"
                                .to_string(),
                        )
                    })?;
                let real_id = acct_entry.id.clone();
                let opaque = if real_id.contains('@') {
                    format!("orca-ref:{}", &sha256_hex(real_id.as_bytes())[..12])
                } else {
                    real_id.clone()
                };
                (real_id, opaque)
            } else {
                let listed = bridge.list_accounts();
                let matched_id = listed.by_agent.get(&params.agent).and_then(|p| {
                    p.accounts
                        .iter()
                        .find(|a| {
                            a.id == clean_acct
                                || a.email.as_deref() == Some(clean_acct.as_str())
                                || a.label.as_deref() == Some(clean_acct.as_str())
                        })
                        .map(|a| a.id.clone())
                });
                let target = matched_id.clone().unwrap_or_else(|| clean_acct.clone());
                let opaque = if target.contains('@') {
                    format!("orca-ref:{}", &sha256_hex(target.as_bytes())[..12])
                } else {
                    target.clone()
                };
                (target, opaque)
            };
            let sel = bridge.select_account(params.agent, &select_target)?;
            orca_account_persisted = Some(resolved_opaque_id.clone());
            orca_account_selected = Some(sanitize_agent_text(&mask_email_in_text(
                &resolved_opaque_id,
            )));
            orca_applies_to_direct_cli = sel.applies_to_direct_cli;
            orca_note = Some(sanitize_agent_text(&sel.note));
        }

        let model_to_save = clean_model
            .clone()
            .or_else(|| status.default_model.clone())
            .or_else(|| default_route_for_provider(params.agent.provider_name()).map(|r| r.model))
            .unwrap_or_else(|| "default".to_string());

        let mut cfg = self
            .home
            .load_router_config()?
            .unwrap_or_else(|| RouterConfig {
                version: 1,
                strategy: RoutingStrategy::TaskAuto,
                default_profile: RouterProfile::Default,
                default_thinking: ThinkingLevel::Auto,
                max_fallback_hops: 5,
                default_timeout_secs: None,
                routes: Vec::new(),
                updated_at: String::new(),
            });
        cfg.max_fallback_hops = clamp_fallback_hops(cfg.max_fallback_hops);

        let prov_name = params.agent.provider_name();
        let route_role = match effective_role {
            AuthSelectRole::Chat => Some(AgentRole::Chat),
            AuthSelectRole::Coding => Some(AgentRole::Coding),
            AuthSelectRole::Both => None,
        };
        let apply_role_profiles = |profiles: &mut Vec<RouterProfile>| match effective_role {
            AuthSelectRole::Chat => {
                profiles.retain(|p| *p != RouterProfile::Coding);
                if !profiles.contains(&RouterProfile::Default) {
                    profiles.push(RouterProfile::Default);
                }
            }
            AuthSelectRole::Coding => {
                profiles.clear();
                profiles.push(RouterProfile::Coding);
            }
            AuthSelectRole::Both => {
                if status.supports_chat && !profiles.contains(&RouterProfile::Default) {
                    profiles.push(RouterProfile::Default);
                }
                if !profiles.contains(&RouterProfile::Coding) {
                    profiles.push(RouterProfile::Coding);
                }
            }
        };

        let mut updated_routes = 0usize;
        if let Some(existing) = cfg.routes.iter_mut().find(|r| r.provider == prov_name) {
            existing.model = model_to_save.clone();
            existing.enabled = true;
            existing.agent = Some(params.agent);
            existing.role = route_role;
            apply_role_profiles(&mut existing.profiles);
            if orca_account_persisted.is_some() {
                existing.orca_account = orca_account_persisted.clone();
            }
            updated_routes = 1;
        } else if let Some(mut entry) = default_route_for_provider(prov_name) {
            entry.model = model_to_save.clone();
            entry.enabled = true;
            entry.agent = Some(params.agent);
            entry.role = route_role;
            apply_role_profiles(&mut entry.profiles);
            if orca_account_persisted.is_some() {
                entry.orca_account = orca_account_persisted.clone();
            }
            cfg.routes.push(entry);
            updated_routes = 1;
        }

        validate_router_config(&cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        self.home.save_router_config(&cfg)?;

        Ok(AuthSelectResult {
            agent: params.agent,
            role: effective_role,
            selected_model: Some(model_to_save),
            orca_account_selected,
            orca_applies_to_direct_cli,
            orca_note,
            updated_routes,
            router_path: self.home.router_config_path().to_string_lossy().to_string(),
            warnings,
        })
    }

    pub fn auth_sync_router(
        &self,
        claude_config_dir: Option<&str>,
    ) -> Result<SyncRouterResult, BotsError> {
        self.auth_sync_router_with_bins(&self.binary_overrides, claude_config_dir)
    }

    pub fn auth_sync_router_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        claude_config_dir: Option<&str>,
    ) -> Result<SyncRouterResult, BotsError> {
        let snap = self.auth_status_with_bins(bins, true, claude_config_dir);
        let mut cfg = self
            .home
            .load_router_config()?
            .unwrap_or_else(|| RouterConfig {
                version: 1,
                strategy: RoutingStrategy::TaskAuto,
                default_profile: RouterProfile::Default,
                default_thinking: ThinkingLevel::Auto,
                max_fallback_hops: 5,
                default_timeout_secs: None,
                routes: Vec::new(),
                updated_at: String::new(),
            });
        cfg.max_fallback_hops = clamp_fallback_hops(cfg.max_fallback_hops);

        let mut added_routes = Vec::new();
        let mut skipped_logged_out = Vec::new();
        let mut kept_existing_routes = 0usize;
        let mut seen_providers = BTreeSet::new();

        for r in &cfg.routes {
            if CliAgentKind::from_provider_name(&r.provider).is_none() {
                kept_existing_routes += 1;
            }
            seen_providers.insert(r.provider.clone());
        }

        for st in &snap.agents {
            let prov_name = st.agent.provider_name();
            if !st.logged_in {
                skipped_logged_out.push(st.agent);
                continue;
            }
            let model = st
                .default_model
                .clone()
                .or_else(|| st.models.iter().find(|m| m.available).map(|m| m.id.clone()))
                .or_else(|| default_route_for_provider(prov_name).map(|r| r.model))
                .unwrap_or_else(|| "default".to_string());

            if let Some(existing) = cfg.routes.iter_mut().find(|r| r.provider == prov_name) {
                // L1: Preserve existing `enabled` flag and custom `profiles` on already-present routes.
                if existing.agent.is_none() {
                    existing.agent = Some(st.agent);
                }
                if existing.model.trim().is_empty() || existing.model == "default" {
                    existing.model = model.clone();
                }
                kept_existing_routes += 1;
            } else if let Some(mut entry) = default_route_for_provider(prov_name) {
                entry.model = model.clone();
                entry.agent = Some(st.agent);
                entry.enabled = true;
                if st.supports_chat && !entry.profiles.contains(&RouterProfile::Default) {
                    entry.profiles.push(RouterProfile::Default);
                }
                if !entry.profiles.contains(&RouterProfile::Coding) {
                    entry.profiles.push(RouterProfile::Coding);
                }
                added_routes.push(format!("{prov_name}/{model}"));
                cfg.routes.push(entry);
            }
        }

        validate_router_config(&cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        self.home.save_router_config(&cfg)?;

        Ok(SyncRouterResult {
            added_routes,
            kept_existing_routes,
            skipped_logged_out,
            total_routes: cfg.routes.len(),
            router_path: self.home.router_config_path().to_string_lossy().to_string(),
        })
    }

    pub fn run_coding_agent_task(
        &self,
        prompt: &str,
        opts: &CodingTaskOptions,
    ) -> Result<CodingRunResult, BotsError> {
        self.run_coding_agent_task_with_bins(&self.binary_overrides, prompt, opts)
    }

    pub fn run_coding_agent_task_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        prompt: &str,
        opts: &CodingTaskOptions,
    ) -> Result<CodingRunResult, BotsError> {
        let trimmed_prompt = prompt.trim();
        if trimmed_prompt.is_empty() {
            return Err(BotsError::InvalidArg(
                "coding prompt cannot be empty".to_string(),
            ));
        }
        let forbidden = self.home.forbidden_roots();
        let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
        let canonical_ws = validate_coding_workspace_path(&opts.workspace, &forbidden_refs)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        let bot = match opts.bot_slug.as_deref() {
            Some(slug) => Some(self.home.load_bot(slug)?),
            None => None,
        };
        if let Some(ref b) = bot {
            if b.paused {
                return Err(BotsError::BotPaused(b.slug.clone()));
            }
            if let Some(parent_id) = opts.parent_task_id {
                let db = self.home.open_db()?;
                let parent = db
                    .get_task(parent_id)?
                    .ok_or(BotsError::InvalidArg(format!(
                        "parent task #{parent_id} not found"
                    )))?;
                if parent.bot_slug != b.slug {
                    return Err(BotsError::InvalidArg(format!(
                        "parent task #{parent_id} belongs to another bot"
                    )));
                }
            }
        }

        let clean_model = opts
            .model
            .as_deref()
            .map(validate_agent_model_id)
            .transpose()
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        let gate = evaluate_coding_agent_policy(
            bot.as_ref(),
            AgentRole::Coding,
            opts.dry_run,
            opts.confirm_owner,
            opts.http_origin,
            Some(canonical_ws.as_path()),
        )
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        if let Some(ref b) = bot {
            if !opts.dry_run {
                let verdict = self.authorize_tool_guarded(
                    &b.slug,
                    "coding-agent",
                    &format!("workspace={}", canonical_ws.display()),
                )?;
                if verdict == jeo_bot_types::JevGateVerdict::Reject {
                    return Err(BotsError::InvalidArg(
                        "coding-agent denied by JEV gate-tool".to_string(),
                    ));
                }
            }
        }

        let explicit_agent = opts.agent.or_else(|| bot.as_ref().and_then(|b| b.agent));
        let mgr = AgentLoginManager::new(bins.clone());
        let candidates = self.resolve_coding_agent_candidates(
            &mgr,
            explicit_agent,
            clean_model.as_deref(),
            opts.profile.unwrap_or(RouterProfile::Coding),
            trimmed_prompt,
            opts.claude_config_dir.as_deref(),
        )?;

        let (primary_agent, primary_model) = candidates[0].clone();
        let thinking = opts
            .thinking
            .or_else(|| bot.as_ref().and_then(|b| b.thinking))
            .unwrap_or(ThinkingLevel::High);

        let plan = mgr.build_coding_plan(
            primary_agent,
            primary_model.as_deref(),
            &canonical_ws,
            trimmed_prompt,
            thinking,
            gate.needs_confirm,
        )?;

        let proposal_digest = sha256_hex(
            format!(
                "coding:{}:{}:{}:{}",
                plan.provider, plan.model, plan.workspace, trimmed_prompt
            )
            .as_bytes(),
        );
        let verdict_label = if opts.dry_run {
            "dry_run"
        } else if gate.needs_confirm {
            "needs_confirm"
        } else {
            "permit"
        };
        let receipt_sha256 = compute_jev_receipt_v2(
            "coding-agent",
            &proposal_digest,
            verdict_label,
            JevBackendKind::OfflineFallback,
            &format!("{}/{}", plan.provider, plan.model),
            JevAttestationTier::OfflineFallback,
        );

        if opts.dry_run {
            self.record_coding_audit(
                bot.as_ref().map(|b| b.slug.as_str()),
                &plan,
                verdict_label,
                &receipt_sha256,
                true,
                None,
            );
            return Ok(CodingRunResult {
                ok: true,
                dry_run: true,
                needs_confirm: false,
                task_id: None,
                output: format!(
                    "[dry-run] Planned coding run: {} ({}) in {}",
                    plan.provider,
                    plan.model,
                    redact_workspace_display(&plan.workspace)
                ),
                plan,
                exit_code: None,
                fallback_used: false,
                receipt_sha256: Some(receipt_sha256),
                latency_ms: 0,
                error: None,
            });
        }

        if gate.needs_confirm {
            let reason = gate
                .reason
                .clone()
                .unwrap_or_else(|| "write-capable coding run requires --confirm-owner".to_string());
            let task_id = if let Some(ref b) = bot {
                let mut ask = crate::AskOptions {
                    agent: Some(primary_agent),
                    role: Some(AgentRole::Coding),
                    model: primary_model.clone(),
                    thinking: Some(thinking),
                    workspace_override: Some(canonical_ws.clone()),
                    timeout_secs: opts.timeout_secs,
                    claude_config_dir: opts.claude_config_dir.clone(),
                    ..Default::default()
                };
                ask.dry_run = false;
                let task = self.submit_task_headless(
                    &b.slug,
                    trimmed_prompt,
                    SubmitTaskOptions {
                        ask,
                        mode: Some(ExecutionMode::agent(primary_agent, primary_model.clone())),
                        title: Some(format!("code: {}", trimmed_prompt)),
                        parent_task_id: opts.parent_task_id,
                        require_confirm: true,
                        http_origin: opts.http_origin,
                    },
                )?;
                Some(task.id)
            } else {
                None
            };
            self.record_coding_audit(
                bot.as_ref().map(|b| b.slug.as_str()),
                &plan,
                "needs_confirm",
                &receipt_sha256,
                false,
                Some(&reason),
            );
            return Ok(CodingRunResult {
                ok: false,
                dry_run: false,
                needs_confirm: true,
                task_id,
                plan,
                output: String::new(),
                exit_code: None,
                fallback_used: false,
                receipt_sha256: Some(receipt_sha256),
                latency_ms: 0,
                error: Some(reason),
            });
        }

        let system_prompt = match bot.as_ref() {
            Some(b) => self.home.read_soul(&b.slug).unwrap_or_default(),
            None => String::new(),
        };
        let timeout_secs = opts.timeout_secs.unwrap_or(DEFAULT_CODING_TIMEOUT_SECS);
        let overall_start = Instant::now();
        let mut last_err: Option<AiError> = None;

        for (idx, (cand_agent, cand_model)) in candidates.iter().enumerate() {
            let req = CliCodingRequest {
                model: cand_model.clone(),
                workspace: canonical_ws.clone(),
                system_prompt: system_prompt.clone(),
                user_prompt: trimmed_prompt.to_string(),
                thinking,
                timeout_secs,
                claude_config_dir: opts.claude_config_dir.clone(),
            };
            let cand_plan = mgr.build_coding_plan(
                *cand_agent,
                cand_model.as_deref(),
                &canonical_ws,
                trimmed_prompt,
                thinking,
                false,
            )?;
            match mgr.execute_coding(*cand_agent, &req) {
                Ok(out) => {
                    let latency_ms = overall_start.elapsed().as_millis() as u64;
                    let safe_output = sanitize_line(&out.output);
                    if let Ok(db) = self.home.open_db() {
                        let _ = db.record_router_success(
                            cand_agent.provider_name(),
                            &out.model,
                            out.latency_ms,
                            idx > 0,
                        );
                    }
                    if let Some(ref b) = bot {
                        if let Ok(kg) = self.open_kg() {
                            let _ = kg.ingest_episode(
                                &b.slug,
                                "coding",
                                jeo_bot_policy::ProvenanceTier::ModelInferred,
                                "code",
                                "",
                                &safe_output,
                            );
                        }
                    }
                    let final_receipt = compute_jev_receipt_v2(
                        "coding-agent",
                        &proposal_digest,
                        "ok",
                        JevBackendKind::OfflineFallback,
                        &format!("{}/{}", cand_agent.provider_name(), out.model),
                        JevAttestationTier::OfflineFallback,
                    );
                    self.record_coding_audit(
                        bot.as_ref().map(|b| b.slug.as_str()),
                        &cand_plan,
                        "ok",
                        &final_receipt,
                        false,
                        None,
                    );
                    return Ok(CodingRunResult {
                        ok: true,
                        dry_run: false,
                        needs_confirm: false,
                        task_id: None,
                        plan: cand_plan,
                        output: safe_output,
                        exit_code: Some(out.exit_code),
                        fallback_used: idx > 0,
                        receipt_sha256: Some(final_receipt),
                        latency_ms,
                        error: None,
                    });
                }
                Err(err) => {
                    let retryable = is_retryable_coding_error(&err);
                    if let Ok(db) = self.home.open_db() {
                        let _ = db.record_router_failure(
                            cand_agent.provider_name(),
                            cand_model.as_deref().unwrap_or("default"),
                            "cli_error",
                            overall_start.elapsed().as_millis() as u64,
                            60,
                            retryable && idx + 1 < candidates.len(),
                        );
                    }
                    last_err = Some(err);
                    if !retryable || explicit_agent.is_some() {
                        break;
                    }
                }
            }
        }

        let err_msg = last_err
            .map(|e| sanitize_line(&e.to_string()))
            .unwrap_or_else(|| "coding agent execution failed".to_string());
        self.record_coding_audit(
            bot.as_ref().map(|b| b.slug.as_str()),
            &plan,
            "error",
            &receipt_sha256,
            false,
            Some(&err_msg),
        );
        Err(BotsError::Ai(AiError::Cli {
            provider: primary_agent.provider_name(),
            message: err_msg,
            retryable: false,
        }))
    }

    fn resolve_coding_agent_candidates(
        &self,
        mgr: &AgentLoginManager,
        explicit_agent: Option<CliAgentKind>,
        explicit_model: Option<&str>,
        profile: RouterProfile,
        prompt: &str,
        claude_config_dir: Option<&str>,
    ) -> Result<Vec<(CliAgentKind, Option<String>)>, BotsError> {
        if let Some(agent) = explicit_agent {
            let st = mgr.probe_single(agent, claude_config_dir);
            if !st.logged_in {
                return Err(BotsError::InvalidArg(st.remediation.unwrap_or_else(|| {
                    format!(
                        "agent '{}' is not logged in; run `jeo-bot auth login {}`",
                        agent.as_str(),
                        agent.as_str()
                    )
                })));
            }
            let model = explicit_model
                .map(str::to_string)
                .or(st.default_model)
                .or_else(|| default_route_for_provider(agent.provider_name()).map(|r| r.model));
            return Ok(vec![(agent, model)]);
        }

        let mut ordered = Vec::new();
        let mut seen = BTreeSet::new();
        let mut excluded_from_coding = BTreeSet::new();
        let loaded_cfg = self.home.load_router_config().ok().flatten();
        if let Some(ref cfg) = loaded_cfg {
            for r in &cfg.routes {
                if let Some(kind) = CliAgentKind::from_provider_name(&r.provider) {
                    let disabled = !r.enabled;
                    let chat_only = r.role == Some(AgentRole::Chat);
                    let no_coding_profile =
                        !r.profiles.is_empty() && !r.profiles.contains(&RouterProfile::Coding);
                    if disabled || chat_only || no_coding_profile {
                        excluded_from_coding.insert(kind);
                    }
                }
            }
        }

        // L3: When --model is supplied without --agent, match it to the owning agent(s) first
        // instead of blindly forwarding e.g. `claude-opus-4-6` to `agy-cli`.
        if let Some(model) = explicit_model {
            let snap = mgr.discover(false, claude_config_dir);
            let matched = mgr.find_agents_for_model(model, &snap);
            if !matched.is_empty() {
                for kind in &matched {
                    if excluded_from_coding.contains(kind) {
                        continue;
                    }
                    if let Some(st) = snap.agents.iter().find(|a| a.agent == *kind) {
                        if st.logged_in && st.supports_coding && seen.insert(*kind) {
                            ordered.push((*kind, Some(model.to_string())));
                        }
                    }
                }
                if !ordered.is_empty() {
                    return Ok(ordered);
                }
                let hints = matched
                    .iter()
                    .map(|k| format!("{} (`{}`)", k.as_str(), k.login_hint()))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(BotsError::InvalidArg(format!(
                    "model '{model}' belongs to {hints}, which is not logged in or is excluded from coding role"
                )));
            }
        }

        // First consult router.json via SmartRouterProvider if configured.
        if let Some(ref cfg) = loaded_cfg {
            let sr = SmartRouterProvider::new(self.home.clone())
                .with_agent_bins(self.binary_overrides.clone());
            if let Ok((_dec, exec)) =
                sr.plan_routes(cfg, prompt, Some(profile), false, claude_config_dir)
            {
                for route in exec {
                    if route.role == Some(AgentRole::Chat) {
                        continue;
                    }
                    if let Some(kind) = CliAgentKind::from_provider_name(&route.provider) {
                        if excluded_from_coding.contains(&kind) {
                            continue;
                        }
                        let st = mgr.probe_single(kind, claude_config_dir);
                        if st.logged_in && st.supports_coding && seen.insert(kind) {
                            let m = explicit_model
                                .map(str::to_string)
                                .or_else(|| Some(route.model.clone()).filter(|s| !s.is_empty()));
                            ordered.push((kind, m));
                        }
                    }
                }
            }
        }

        // Next discover any other logged-in coding-capable CLI agents not excluded by router.json.
        if ordered.is_empty() {
            let snap = mgr.discover(false, claude_config_dir);
            for st in snap.agents {
                if st.logged_in
                    && st.supports_coding
                    && !excluded_from_coding.contains(&st.agent)
                    && seen.insert(st.agent)
                {
                    let m = explicit_model.map(str::to_string).or(st.default_model);
                    ordered.push((st.agent, m));
                }
            }
        }

        if ordered.is_empty() {
            return Err(BotsError::InvalidArg(
                "no logged-in coding agent available; run `jeo-bot auth login <agy|claude|codex|jeo>` to sign in"
                    .to_string(),
            ));
        }
        Ok(ordered)
    }

    fn record_coding_audit(
        &self,
        bot_slug: Option<&str>,
        plan: &CodingExecutionPlan,
        verdict: &str,
        receipt_sha256: &str,
        dry_run: bool,
        error: Option<&str>,
    ) {
        if let Ok(db) = self.home.open_db() {
            let detail = json!({
                "op": "coding-agent",
                "agent": plan.agent.as_str(),
                "provider": plan.provider,
                "model": plan.model,
                "role": plan.role.as_str(),
                "dry_run": dry_run,
                "verdict": verdict,
                "receipt_sha256": receipt_sha256,
                "workspace": redact_workspace_display(&plan.workspace),
                "workspace_sha256": sha256_hex(plan.workspace.as_bytes()),
                "error": error.map(sanitize_line),
            });
            let _ = db.append_audit_event("coding", verdict, bot_slug, None, detail);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::{random_hex, BotHome};
    use jeo_bot_types::AccessMode;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn write_exec(dir: &Path, name: &str, body: &str) -> String {
        let p = dir.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p.to_string_lossy().to_string()
    }

    fn temp_setup(tag: &str) -> (PathBuf, PathBuf, BotOrchestrator) {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-auth-bots-{tag}-{}",
            random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        (base, ws, BotOrchestrator::new(home))
    }

    #[cfg(unix)]
    #[test]
    fn sync_router_select_and_coding_gates_work_end_to_end() {
        let (base, ws, orch) = temp_setup("e2e");
        // Seed existing HTTP route to confirm sync-router is non-destructive.
        orch.router_init(RoutingStrategy::TaskAuto, &["openai".to_string()], true)
            .unwrap();

        let bins_dir = base.join("bins");
        fs::create_dir_all(&bins_dir).unwrap();
        let agy_bin = write_exec(
            &bins_dir,
            "agy",
            r#"if [ "${1:-}" = "-p" ] && [ "${2:-}" = "--output-format" ]; then
  echo 'error: -p took "--output-format" as its prompt' >&2
  exit 2
fi
case "${1:-}" in
  --version) echo "1.6.4";;
  login) echo "Signed in as alice@example.test (Google OAuth).";;
  models) printf 'gemini-4-neon-high  Gemini Neon (High)\n';;
  --output-format) printf '{"status":"SUCCESS","response":"CODED_BY_AGY","model":"gemini-4-neon-high"}\n';;
esac"#,
        );
        let codex_bin = write_exec(
            &bins_dir,
            "codex",
            r#"case "${1:-}" in
  --version) echo "codex-cli 0.172.0";;
  login) echo "Not logged in"; exit 1;;
esac"#,
        );
        let claude_bin = write_exec(
            &bins_dir,
            "claude",
            r#"case "${1:-}" in
  --version) echo "2.1.354";;
  auth) echo '{"loggedIn":false}'; exit 1;;
esac"#,
        );
        let jeo_bin = write_exec(
            &bins_dir,
            "jeo",
            r#"case "${1:-}" in
  --version) echo "jeo v1.0.30";;
  status) echo '{"version":"1.0.30","providers":[]}';;
  auth) echo "Provider API key OAuth";;
esac"#,
        );
        let orca_bin = write_exec(
            &bins_dir,
            "orca",
            r#"if [ "${2:-}" = "select" ]; then
  echo '{"ok":true}'
else
  echo '{"ok":true,"result":{"claude":{"accounts":[{"id":"c1","email":"bob@example.test"}],"activeAccountId":"c1"},"codex":{"accounts":[],"activeAccountId":null},"antigravity":{"accounts":[],"activeAccountId":null}}}'
fi"#,
        );

        let bins = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Agy, &agy_bin)
            .with_bin(CliAgentKind::Claude, &claude_bin)
            .with_bin(CliAgentKind::Codex, &codex_bin)
            .with_bin(CliAgentKind::Jeo, &jeo_bin)
            .with_bin(
                CliAgentKind::Gemini,
                bins_dir.join("none").to_string_lossy(),
            )
            .with_bin(
                CliAgentKind::OpenCode,
                bins_dir.join("none").to_string_lossy(),
            )
            .with_bin(CliAgentKind::Pi, bins_dir.join("none").to_string_lossy())
            .with_orca_bin(&orca_bin);

        // 1. sync-router adds logged-in agy-cli while preserving openai and skipping logged-out agents.
        let synced = orch.auth_sync_router_with_bins(&bins, None).unwrap();
        assert_eq!(synced.added_routes, vec!["agy-cli/gemini-4-neon-high"]);
        assert_eq!(synced.kept_existing_routes, 1);
        assert!(synced.skipped_logged_out.contains(&CliAgentKind::Codex));
        assert!(synced.skipped_logged_out.contains(&CliAgentKind::Claude));

        // 2. auth select via Orca returns honest applies_to_direct_cli=false.
        let sel = orch
            .auth_select_with_bins(
                &bins,
                AuthSelectParams {
                    agent: CliAgentKind::Claude,
                    account: Some("bob@example.test".into()),
                    model: Some("sonnet".into()),
                    role: AuthSelectRole::Coding,
                    claude_config_dir: None,
                },
            )
            .unwrap();
        assert!(!sel.orca_applies_to_direct_cli);
        assert_eq!(sel.orca_account_selected.as_deref(), Some("c1"));
        assert!(
            !sel.warnings.is_empty(),
            "expected warning for signed-out claude"
        );
        let saved_rc = orch.home.load_router_config().unwrap().unwrap();
        let claude_route = saved_rc
            .routes
            .iter()
            .find(|r| r.provider == "claude-cli")
            .unwrap();
        assert_eq!(claude_route.orca_account.as_deref(), Some("c1"));
        assert!(!serde_json::to_string(&saved_rc)
            .unwrap()
            .contains("bob@example.test"));

        // 3. Explicit logged-out agent MUST fail closed EVEN in --dry-run.
        let err_dry = orch
            .run_coding_agent_task_with_bins(
                &bins,
                "refactor",
                &CodingTaskOptions {
                    agent: Some(CliAgentKind::Codex),
                    model: None,
                    workspace: ws.clone(),
                    bot_slug: None,
                    thinking: None,
                    profile: None,
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: true,
                    confirm_owner: false,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap_err();
        assert!(
            err_dry.to_string().contains("auth login codex"),
            "{err_dry}"
        );

        // 4. Dry-run with logged-in agent returns exact plan and Receipt v2.
        let dry_ok = orch
            .run_coding_agent_task_with_bins(
                &bins,
                "add tests",
                &CodingTaskOptions {
                    agent: Some(CliAgentKind::Agy),
                    model: Some("gemini-4-neon-high".into()),
                    workspace: ws.clone(),
                    bot_slug: None,
                    thinking: Some(ThinkingLevel::High),
                    profile: None,
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: true,
                    confirm_owner: false,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap();
        assert!(dry_ok.ok && dry_ok.dry_run);
        assert!(dry_ok.receipt_sha256.is_some());
        assert!(dry_ok
            .plan
            .command_preview
            .iter()
            .any(|a| a == "accept-edits"));

        // 5. Protected workspace root rejected.
        assert!(orch
            .run_coding_agent_task_with_bins(
                &bins,
                "oops",
                &CodingTaskOptions {
                    agent: Some(CliAgentKind::Agy),
                    model: None,
                    workspace: orch.home.root.clone(),
                    bot_slug: None,
                    thinking: None,
                    profile: None,
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: true,
                    confirm_owner: false,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .is_err());

        // 6. Bot-backed worktree-write coding run without --confirm-owner creates NeedsConfirm task.
        orch.create_bot(CreateBotParams {
            name: "Coder".into(),
            slug: Some("coder".into()),
            description: None,
            access_mode: AccessMode::WorktreeWrite,
            workspace: ws.clone(),
            model: None,
            provider: None,
            agent: Some(CliAgentKind::Agy),
            role: Some(AgentRole::Coding),
            orca_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::High),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let pending = orch
            .run_coding_agent_task_with_bins(
                &bins,
                "edit main.rs",
                &CodingTaskOptions {
                    agent: None,
                    model: None,
                    workspace: ws.clone(),
                    bot_slug: Some("coder".into()),
                    thinking: None,
                    profile: None,
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: false,
                    confirm_owner: false,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap();
        assert!(!pending.ok && pending.needs_confirm);
        assert!(pending.task_id.is_some());

        // 7. Confirmed live coding run succeeds and records Receipt v2 (without raw workspace path).
        let done = orch
            .run_coding_agent_task_with_bins(
                &bins,
                "edit main.rs",
                &CodingTaskOptions {
                    agent: None,
                    model: None,
                    workspace: ws.clone(),
                    bot_slug: Some("coder".into()),
                    thinking: None,
                    profile: None,
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: false,
                    confirm_owner: true,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap();
        assert!(done.ok && !done.dry_run && !done.needs_confirm);
        assert_eq!(done.output, "CODED_BY_AGY");
        assert!(done.receipt_sha256.is_some());

        // M2: audit row must store scrubbed workspace + workspace_sha256, never raw path.
        let db = orch.home.open_db().unwrap();
        let audits = db.list_audit_events(20).unwrap();
        let coding_audit = audits
            .iter()
            .find(|a| a.category == "coding" && a.action == "ok")
            .unwrap();
        let audit_str = coding_audit.detail.to_string();
        assert!(
            !audit_str.contains(&ws.to_string_lossy().to_string()),
            "raw workspace leaked in audit row: {audit_str}"
        );
        assert!(coding_audit.detail.get("workspace_sha256").is_some());

        // 8. Zero logged-in agents returns actionable error.
        let all_missing = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Agy, bins_dir.join("m1").to_string_lossy())
            .with_bin(CliAgentKind::Claude, bins_dir.join("m2").to_string_lossy())
            .with_bin(CliAgentKind::Codex, bins_dir.join("m3").to_string_lossy())
            .with_bin(CliAgentKind::Jeo, bins_dir.join("m4").to_string_lossy())
            .with_bin(CliAgentKind::Gemini, bins_dir.join("m5").to_string_lossy())
            .with_bin(
                CliAgentKind::OpenCode,
                bins_dir.join("m6").to_string_lossy(),
            )
            .with_bin(CliAgentKind::Pi, bins_dir.join("m7").to_string_lossy())
            .with_orca_bin(bins_dir.join("m8").to_string_lossy());
        let zero_err = orch
            .run_coding_agent_task_with_bins(
                &all_missing,
                "hi",
                &CodingTaskOptions {
                    agent: None,
                    model: None,
                    workspace: base.join("ws"),
                    bot_slug: None,
                    thinking: None,
                    profile: None,
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: true,
                    confirm_owner: false,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap_err();
        assert!(zero_err.to_string().contains("auth login"), "{zero_err}");

        // 9. L1: auth sync-router preserves enabled=false and custom profiles on existing routes.
        let mut rc = orch.home.load_router_config().unwrap().unwrap();
        let agy_r = rc
            .routes
            .iter_mut()
            .find(|r| r.provider == "agy-cli")
            .unwrap();
        agy_r.enabled = false;
        agy_r.profiles = vec![RouterProfile::Fast];
        orch.home.save_router_config(&rc).unwrap();
        orch.auth_sync_router_with_bins(&bins, None).unwrap();
        let rc_after = orch.home.load_router_config().unwrap().unwrap();
        let agy_after = rc_after
            .routes
            .iter()
            .find(|r| r.provider == "agy-cli")
            .unwrap();
        assert!(
            !agy_after.enabled,
            "sync-router must preserve enabled: false"
        );
        assert_eq!(agy_after.profiles, vec![RouterProfile::Fast]);

        // 10. L2: auth select warns for unknown model.
        let sel_warn = orch
            .auth_select_with_bins(
                &bins,
                AuthSelectParams {
                    agent: CliAgentKind::Agy,
                    account: None,
                    model: Some("nonexistent-model-99".into()),
                    role: AuthSelectRole::Both,
                    claude_config_dir: None,
                },
            )
            .unwrap();
        assert!(sel_warn
            .warnings
            .iter()
            .any(|w| w.contains("nonexistent-model-99")));

        // 11. M8: auth select --agent agy --role chat excludes agy-cli from coding.
        orch.auth_select_with_bins(
            &bins,
            AuthSelectParams {
                agent: CliAgentKind::Agy,
                account: None,
                model: Some("gemini-4-neon-high".into()),
                role: AuthSelectRole::Chat,
                claude_config_dir: None,
            },
        )
        .unwrap();
        let chat_only_err = orch
            .run_coding_agent_task_with_bins(
                &bins,
                "edit",
                &CodingTaskOptions {
                    agent: None,
                    model: None,
                    workspace: ws.clone(),
                    bot_slug: None,
                    thinking: None,
                    profile: Some(RouterProfile::Coding),
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: true,
                    confirm_owner: false,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap_err();
        assert!(
            chat_only_err
                .to_string()
                .contains("no logged-in coding agent"),
            "expected agy chat-only exclusion, got: {chat_only_err}"
        );

        // 12. L3: --model claude-opus-4-6 without --agent fails closed when claude is signed out.
        orch.auth_select_with_bins(
            &bins,
            AuthSelectParams {
                agent: CliAgentKind::Agy,
                account: None,
                model: Some("gemini-4-neon-high".into()),
                role: AuthSelectRole::Both,
                claude_config_dir: None,
            },
        )
        .unwrap();
        let model_err = orch
            .run_coding_agent_task_with_bins(
                &bins,
                "edit",
                &CodingTaskOptions {
                    agent: None,
                    model: Some("claude-opus-4-6".into()),
                    workspace: ws.clone(),
                    bot_slug: None,
                    thinking: None,
                    profile: Some(RouterProfile::Coding),
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: true,
                    confirm_owner: false,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap_err();
        assert!(model_err.to_string().contains("claude"), "{model_err}");

        // 13. M5 + L-a: is_retryable_coding_error rejects Timeout, generic exit-2, and "Token usage:".
        assert!(!is_retryable_coding_error(&AiError::Timeout {
            provider: "agy-cli",
            timeout_secs: 5,
        }));
        assert!(!is_retryable_coding_error(&AiError::Cli {
            provider: "agy-cli",
            message: "usage error".into(),
            retryable: true,
        }));
        assert!(!is_retryable_coding_error(&AiError::Cli {
            provider: "agy-cli",
            message: "Token usage: 420 tokens".into(),
            retryable: true,
        }));
        assert!(is_retryable_coding_error(&AiError::Cli {
            provider: "agy-cli",
            message: "error: -p took \"--output-format\" as its prompt".into(),
            retryable: true,
        }));
        assert!(is_retryable_coding_error(&AiError::Cli {
            provider: "agy-cli",
            message: "not logged in".into(),
            retryable: true,
        }));

        // 14. M3: ask --provider router/codex-cli --dry-run fails closed with zero logged-in agents.
        orch.create_bot(CreateBotParams {
            name: "Chatter".into(),
            slug: Some("chatter".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::Auto),
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let ask_orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(all_missing);
        let err_router_dry = ask_orch
            .ask(
                "chatter",
                "hi",
                &crate::AskOptions {
                    provider: Some(jeo_bot_ai::ProviderKind::Router),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            err_router_dry.to_string().contains("auth login"),
            "{err_router_dry}"
        );
        let err_codex_dry = ask_orch
            .ask(
                "chatter",
                "hi",
                &crate::AskOptions {
                    provider: Some(jeo_bot_ai::ProviderKind::CodexCli),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            err_codex_dry.to_string().contains("auth login")
                || err_codex_dry.to_string().contains("Install `codex`"),
            "{err_codex_dry}"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn la_coding_exit2_partial_edit_does_not_failover_and_ld_masks_bot_orca_account() {
        let (base, bins_dir, orch) = temp_setup("la-ld");
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let codex_wrote = ws.join("PARTIAL_CODEX");
        let agy_wrote = ws.join("PARTIAL_AGY");
        let agy_bin = write_exec(
            &bins_dir,
            "agy",
            &format!(
                "if [ \"$1\" = \"--version\" ]; then echo 'agy 1.6.4'; exit 0; fi\nif [ \"$1\" = \"login\" ]; then echo 'Signed in (OAuth)'; exit 0; fi\nif [ \"$1\" = \"models\" ]; then echo 'gemini-4-neon-high'; exit 0; fi\necho partial > '{}'\necho 'Token usage: 300 tokens' >&2\nexit 2\n",
                agy_wrote.display()
            ),
        );
        let codex_bin = write_exec(
            &bins_dir,
            "codex",
            &format!(
                "if [ \"$1\" = \"--version\" ]; then echo 'codex 1.0'; exit 0; fi\nif [ \"$1\" = \"login\" ]; then echo 'Logged in using ChatGPT'; exit 0; fi\nif [ \"$1\" != \"exec\" ]; then exit 0; fi\necho partial > '{}'\necho 'Token usage: 300 tokens' >&2\nexit 2\n",
                codex_wrote.display()
            ),
        );
        let orca_bin = write_exec(&bins_dir, "orca", "exit 1\n");
        let bins = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Agy, agy_bin)
            .with_bin(CliAgentKind::Codex, codex_bin)
            .with_bin(
                CliAgentKind::Claude,
                bins_dir.join("missing").to_string_lossy(),
            )
            .with_bin(
                CliAgentKind::Jeo,
                bins_dir.join("missing").to_string_lossy(),
            )
            .with_bin(
                CliAgentKind::Gemini,
                bins_dir.join("missing").to_string_lossy(),
            )
            .with_bin(
                CliAgentKind::OpenCode,
                bins_dir.join("missing").to_string_lossy(),
            )
            .with_bin(CliAgentKind::Pi, bins_dir.join("missing").to_string_lossy())
            .with_orca_bin(orca_bin);
        orch.auth_sync_router_with_bins(&bins, None).unwrap();
        let err = orch
            .run_coding_agent_task_with_bins(
                &bins,
                "edit file",
                &CodingTaskOptions {
                    agent: None,
                    model: None,
                    workspace: ws.clone(),
                    bot_slug: None,
                    thinking: Some(ThinkingLevel::High),
                    profile: Some(RouterProfile::Coding),
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: false,
                    confirm_owner: true,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("Token usage") || err.to_string().contains("cli error"),
            "{err}"
        );
        let ran_count = usize::from(codex_wrote.exists()) + usize::from(agy_wrote.exists());
        assert_eq!(
            ran_count, 1,
            "L-a: exactly one coding agent must run; failover after partial-edit exit 2 / Token usage is forbidden (codex={}, agy={})",
            codex_wrote.exists(),
            agy_wrote.exists()
        );

        // L-d: create_bot & edit_bot persist opaque orca-ref, never raw email.
        let created = orch
            .create_bot(crate::CreateBotParams {
                name: "MailBot".into(),
                slug: Some("mailbot".into()),
                description: None,
                access_mode: jeo_bot_types::AccessMode::Readonly,
                workspace: ws.clone(),
                model: None,
                provider: None,
                agent: Some(CliAgentKind::Claude),
                role: None,
                orca_account: Some("alice@example.test".into()),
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
        assert!(created
            .orca_account
            .as_deref()
            .is_some_and(|a| a.starts_with("orca-ref:")));
        let edited = orch
            .edit_bot(
                "mailbot",
                crate::EditBotParams {
                    orca_account: Some("bob@example.test".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(edited
            .orca_account
            .as_deref()
            .is_some_and(|a| a.starts_with("orca-ref:")));
        let raw_json = fs::read_to_string(orch.home.bot_dir("mailbot").join("bot.json")).unwrap();
        assert!(!raw_json.contains("alice@example.test") && !raw_json.contains("bob@example.test"));

        let _ = fs::remove_dir_all(&base);
    }
}
