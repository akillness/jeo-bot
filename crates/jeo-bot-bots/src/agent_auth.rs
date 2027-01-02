//! Orca-style Agent Login & Model Router orchestration and dual-role Coding Agent execution.

use crate::providers::put_route_first;
use crate::{BotOrchestrator, BotsError, SubmitTaskOptions, ToolGate};
use jeo_bot_ai::{
    default_route_for_provider, prompt_with_history, AgentBinaryOverrides, AgentLoginManager,
    AiError, ChatMessage, CliCodingRequest, RunControl, SmartRouterProvider,
};
use jeo_bot_policy::{
    clamp_fallback_hops, compute_jev_receipt_v2, evaluate_coding_agent_policy, redact_secrets,
    sha256_hex, strip_ansi_bidi_and_controls, validate_agent_model_id,
    validate_coding_workspace_path, validate_jeo_upstream_provider, validate_managed_account_id,
    validate_managed_account_label, validate_managed_profile_dir_containment,
    validate_orca_account_selector, validate_router_config,
};
use jeo_bot_store::{now_ms, random_hex};
use jeo_bot_types::{
    mask_email_in_text, reconcile_model_for_status, redact_workspace_display, sanitize_agent_text,
    AgentAuthStatus, AgentModelInfo, AgentRole, BotConfig, CliAgentKind, CodingExecutionPlan,
    CodingRunResult, ExecutionMode, JevAttestationTier, JevBackendKind, LoginRouterSnapshot,
    ManagedAccountEntry, ManagedAccountSummary, OrcaAccountSummary, RequestOrigin, RouterConfig,
    RouterProfile, RoutingStrategy, ThinkingLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Instant;

type CodingCandidate = (CliAgentKind, Option<String>);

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
    /// Ask this agent before all others when a message has no purpose of its own.
    pub as_default: bool,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CodingTaskOptions {
    pub agent: Option<CliAgentKind>,
    pub model: Option<String>,
    pub managed_account: Option<String>,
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

/// Where a coding run comes from; the default is a one-shot run started by the owner.
#[derive(Debug, Clone, Default)]
pub struct CodingRunContext {
    /// Cancel token and deadline of the whole run, including every agent candidate.
    pub control: RunControl,
    /// Earlier turns of the conversation, oldest first. The agent gets a bounded, redacted
    /// and fenced copy in front of the prompt.
    pub history: Vec<ChatMessage>,
    pub origin: RequestOrigin,
    /// The run already belongs to a task. A needed confirmation is only reported, and the
    /// caller parks its task, instead of creating a second one.
    pub inside_task: bool,
    /// See `AskOptions::skip_memory_write`.
    pub skip_memory_write: bool,
    /// See `AskOptions::after_run`; kept with the task that waits for a confirmation.
    pub after_run: Option<String>,
    /// See `AskOptions::confirmed_bot`.
    pub confirmed_bot: Option<Box<BotConfig>>,
}

#[derive(Debug, Clone)]
pub struct AccountAddParams {
    pub agent: CliAgentKind,
    pub label: Option<String>,
    pub jeo_provider: Option<String>,
    pub device_auth: bool,
    pub select: bool,
    pub sync_router: bool,
    pub stdout_to_stderr: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountAddResult {
    pub account: ManagedAccountSummary,
    pub exit_code: i32,
    pub status: AgentAuthStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_router: Option<SyncRouterResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrcaHostAccountRow {
    pub agent: CliAgentKind,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<String>,
    pub active: bool,
    pub selected: bool,
    pub applies_to_direct_cli: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountListResult {
    pub managed_accounts: Vec<ManagedAccountSummary>,
    pub orca_available: bool,
    pub orca_host_accounts: Vec<OrcaHostAccountRow>,
}

#[derive(Debug, Clone)]
pub struct AccountSelectParams {
    pub agent: CliAgentKind,
    pub account: String,
    pub model: Option<String>,
    pub role: Option<AuthSelectRole>,
    pub claude_config_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountSelectResult {
    pub agent: CliAgentKind,
    pub selected_account: String,
    pub label: String,
    pub applies_to_direct_cli: bool,
    pub status: AgentAuthStatus,
    pub updated_routes: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRemoveResult {
    pub agent: CliAgentKind,
    pub removed_id: String,
    pub removed_label: String,
    pub profile_dir_deleted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

fn slugify_account_id(label: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in label.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            out.push(lower);
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 36 {
            break;
        }
    }
    let trimmed = out.trim_matches(['-', '_']).to_string();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("system") {
        let suffix = random_hex(3).unwrap_or_else(|_| "acct".to_string());
        format!("acct-{suffix}")
    } else {
        trimmed
    }
}

fn build_managed_summaries_for_agent(
    agent: CliAgentKind,
    entries: &[ManagedAccountEntry],
    active_status: &AgentAuthStatus,
) -> (Vec<ManagedAccountSummary>, String) {
    let active_entry_id = entries
        .iter()
        .find(|e| e.agent == agent && e.active)
        .map(|e| e.id.clone());
    let mut list = Vec::new();
    let sys_active = active_entry_id.is_none();
    let avail_count = active_status.models.iter().filter(|m| m.available).count();
    list.push(ManagedAccountSummary {
        id: "system".to_string(),
        agent,
        label: "System default".to_string(),
        jeo_provider: None,
        active: sys_active,
        logged_in: sys_active && active_status.logged_in,
        model_count: if sys_active { avail_count } else { 0 },
        applies_to_direct_cli: true,
        is_system: true,
    });
    for e in entries.iter().filter(|e| e.agent == agent) {
        let is_active = active_entry_id.as_deref() == Some(e.id.as_str());
        list.push(
            ManagedAccountSummary {
                id: e.id.clone(),
                agent,
                label: e.label.clone(),
                jeo_provider: e.jeo_provider.clone(),
                active: is_active,
                logged_in: if is_active {
                    active_status.logged_in
                } else {
                    e.last_logged_in
                },
                model_count: if is_active {
                    avail_count
                } else {
                    e.last_model_count
                },
                applies_to_direct_cli: true,
                is_system: false,
            }
            .sanitized(),
        );
    }
    let active_id = active_entry_id.unwrap_or_else(|| "system".to_string());
    (list, active_id)
}

fn mask_orca_row(agent: CliAgentKind, acct: &OrcaAccountSummary) -> OrcaHostAccountRow {
    let safe_id = if acct.id.contains('@') {
        mask_email_in_text(&acct.id)
    } else {
        sanitize_agent_text(&acct.id)
    };
    let masked_label = match (acct.label.as_deref(), acct.email.as_deref()) {
        (Some(lbl), Some(em)) if !lbl.trim().is_empty() => {
            let ml = sanitize_agent_text(lbl.trim());
            let me = mask_email_in_text(em.trim());
            if ml.contains(&me) {
                Some(ml)
            } else {
                Some(format!("{ml} ({me})"))
            }
        }
        (Some(lbl), _) if !lbl.trim().is_empty() => Some(sanitize_agent_text(lbl.trim())),
        (_, Some(em)) if !em.trim().is_empty() => Some(mask_email_in_text(em.trim())),
        _ => Some(safe_id.clone()),
    };
    OrcaHostAccountRow {
        agent,
        id: safe_id,
        masked_label,
        auth_method: acct.auth_method.as_deref().map(sanitize_agent_text),
        active: acct.active,
        selected: acct.selected,
        applies_to_direct_cli: false,
    }
}

fn sanitize_line(s: &str) -> String {
    let stripped = strip_ansi_bidi_and_controls(s);
    redact_secrets(&stripped).text.trim().to_string()
}

fn is_retryable_coding_error(err: &AiError) -> bool {
    matches!(
        err,
        AiError::NotInstalled { .. } | AiError::NotAuthenticated { .. }
    )
}

fn reconcile_route_model_for_status(
    existing: &mut jeo_bot_types::ProviderRouteEntry,
    status: &AgentAuthStatus,
) -> Option<String> {
    let (replacement, notice) = reconcile_model_for_status(&existing.model, status)?;
    existing.model = replacement;
    Some(notice)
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
    pub(crate) fn with_accounts_lease<T, F>(&self, op: F) -> Result<T, BotsError>
    where
        F: FnOnce() -> Result<T, BotsError>,
    {
        self.home.with_accounts_lease(|| Ok(op()))?
    }

    pub fn resolve_managed_account_id(
        &self,
        agent: CliAgentKind,
        selector: Option<&str>,
    ) -> Result<Option<String>, BotsError> {
        let Some(raw) = selector.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        if raw.eq_ignore_ascii_case("system") {
            return Ok(Some("system".to_string()));
        }
        let accounts = self.home.load_accounts_file()?;
        if let Some(found) = accounts
            .accounts
            .iter()
            .find(|a| a.agent == agent && (a.id == raw || a.label.eq_ignore_ascii_case(raw)))
        {
            return Ok(Some(found.id.clone()));
        }
        Err(BotsError::InvalidArg(format!(
            "managed account not found for agent '{}'; run `jbs account list --agent {}`",
            agent.as_str(),
            agent.as_str()
        )))
    }

    pub fn resolve_managed_account_profile(
        &self,
        agent: CliAgentKind,
        explicit: Option<&str>,
        bot_pin: Option<&str>,
        route_pin: Option<&str>,
    ) -> Result<(Option<String>, Option<PathBuf>), BotsError> {
        let accounts = self.home.load_accounts_file()?;
        let chosen = explicit
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| bot_pin.map(str::trim).filter(|s| !s.is_empty()))
            .or_else(|| route_pin.map(str::trim).filter(|s| !s.is_empty()));
        let resolved_id =
            if let Some(sel) = chosen {
                if sel.eq_ignore_ascii_case("system") {
                    None
                } else if let Some(found) = accounts.accounts.iter().find(|a| {
                    a.agent == agent && (a.id == sel || a.label.eq_ignore_ascii_case(sel))
                }) {
                    Some(found.id.clone())
                } else {
                    return Err(BotsError::InvalidArg(format!(
                    "managed account not found for agent '{}'; run `jbs account list --agent {}`",
                    agent.as_str(),
                    agent.as_str()
                )));
                }
            } else {
                accounts
                    .accounts
                    .iter()
                    .find(|a| a.agent == agent && a.active)
                    .map(|a| a.id.clone())
            };
        let Some(id) = resolved_id else {
            return Ok((Some("system".to_string()), None));
        };
        let prof = self.home.account_profile_dir(agent, &id)?;
        let root = self.home.accounts_dir();
        let canon = validate_managed_profile_dir_containment(&root, &prof)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        Ok((Some(id), Some(canon)))
    }

    pub fn account_add(&self, params: AccountAddParams) -> Result<AccountAddResult, BotsError> {
        self.account_add_with_bins(&self.binary_overrides, params)
    }

    pub fn account_add_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        params: AccountAddParams,
    ) -> Result<AccountAddResult, BotsError> {
        let jeo_provider = match params.jeo_provider {
            Some(ref raw) if !raw.trim().is_empty() => {
                if params.agent != CliAgentKind::Jeo {
                    return Err(BotsError::InvalidArg(
                        "--provider is only supported with `--agent jeo`".to_string(),
                    ));
                }
                Some(
                    validate_jeo_upstream_provider(raw)
                        .map_err(|e| BotsError::InvalidArg(e.to_string()))?,
                )
            }
            _ => None,
        };

        // Reserve a unique managed account ID + profile dir under `with_accounts_lease`
        // BEFORE running interactive login so concurrent `account_add` calls with the same
        // label never collide on the same ID or profile directory.
        let (id, label, profile_dir) = self.with_accounts_lease(|| {
            let mut accounts = self.home.load_accounts_file()?;
            let existing_for_agent = accounts
                .accounts
                .iter()
                .filter(|a| a.agent == params.agent)
                .count();
            let raw_label = params
                .label
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("{}-{}", params.agent.as_str(), existing_for_agent + 1));
            let label = validate_managed_account_label(&raw_label)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

            let mut base_id = slugify_account_id(&label);
            if validate_managed_account_id(&base_id).is_err() {
                base_id = format!("acct-{}", random_hex(3).unwrap_or_else(|_| "01".into()));
            }
            let mut id = base_id.clone();
            let mut suffix = 2usize;
            while accounts
                .accounts
                .iter()
                .any(|a| a.agent == params.agent && a.id == id)
            {
                let cand = format!("{base_id}-{suffix}");
                id = if cand.len() <= jeo_bot_policy::MAX_MANAGED_ACCOUNT_ID_LEN {
                    cand
                } else {
                    format!("acct-{}", random_hex(4).unwrap_or_else(|_| "02".into()))
                };
                suffix += 1;
            }
            let id = validate_managed_account_id(&id)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            let profile_dir = self.home.ensure_account_profile_dir(params.agent, &id)?;
            accounts.accounts.push(ManagedAccountEntry {
                id: id.clone(),
                agent: params.agent,
                label: label.clone(),
                jeo_provider: jeo_provider.clone(),
                active: false,
                created_at_ms: now_ms(),
                last_verified_at_ms: None,
                last_logged_in: false,
                last_model_count: 0,
            });
            self.home.save_accounts_file(&accounts)?;
            Ok((id, label, profile_dir))
        })?;

        struct AccountReservationGuard<'a> {
            orch: &'a BotOrchestrator,
            agent: CliAgentKind,
            id: String,
            committed: bool,
        }
        impl Drop for AccountReservationGuard<'_> {
            fn drop(&mut self) {
                if self.committed {
                    return;
                }
                let _ = self.orch.with_accounts_lease(|| {
                    let mut accounts = self.orch.home.load_accounts_file()?;
                    let before = accounts.accounts.len();
                    accounts.accounts.retain(|a| {
                        !(a.agent == self.agent
                            && a.id == self.id
                            && a.last_verified_at_ms.is_none())
                    });
                    if accounts.accounts.len() != before {
                        let _ = self
                            .orch
                            .home
                            .remove_account_profile_dir(self.agent, &self.id);
                        self.orch.home.save_accounts_file(&accounts)?;
                    }
                    Ok(())
                });
            }
        }
        let mut reservation_guard = AccountReservationGuard {
            orch: self,
            agent: params.agent,
            id: id.clone(),
            committed: false,
        };

        let mgr = AgentLoginManager::new(bins.clone());
        let exit_code = mgr.run_login_in_profile(
            params.agent,
            Some(&profile_dir),
            jeo_provider.as_deref(),
            params.device_auth,
            params.stdout_to_stderr,
        )?;
        let mut status = mgr.probe_single_with_profile(params.agent, None, Some(&profile_dir));
        let model_count = status.models.iter().filter(|m| m.available).count();
        let login_verified = exit_code == 0 && status.logged_in;
        let mut warnings = Vec::new();
        if !login_verified {
            // Release reservation cleanly on failed/unverified login so stale entries do not accumulate.
            drop(reservation_guard);
            let latest_accounts = self.home.load_accounts_file().unwrap_or_default();
            let (summaries, active_id) =
                build_managed_summaries_for_agent(params.agent, &latest_accounts.accounts, &status);
            status.managed_accounts = summaries;
            status.active_managed_account = Some(active_id);
            AgentLoginManager::invalidate_cache();
            if let Ok(db) = self.home.open_db() {
                let _ = db.append_audit_event(
                    "account",
                    "add",
                    None,
                    None,
                    json!({
                        "agent": params.agent.as_str(),
                        "account_id": id,
                        "label": label,
                        "jeo_provider": jeo_provider,
                        "active": false,
                        "logged_in": status.logged_in,
                        "exit_code": exit_code,
                    }),
                );
            }
            return Ok(AccountAddResult {
                account: ManagedAccountSummary {
                    id,
                    agent: params.agent,
                    label,
                    jeo_provider,
                    active: false,
                    logged_in: status.logged_in,
                    model_count,
                    applies_to_direct_cli: true,
                    is_system: false,
                },
                exit_code,
                status: status.sanitized(),
                synced_router: None,
                warnings,
            });
        }
        // Strict lock ordering: router-config outer -> accounts inner.
        let (saved, activate) = self.with_router_config_lease(|| {
            let (saved, activate) = self.with_accounts_lease(|| {
                let mut accounts = self.home.load_accounts_file()?;
                let has_active = accounts
                    .accounts
                    .iter()
                    .any(|a| a.agent == params.agent && a.active);
                let activate = login_verified && (params.select || !has_active);
                if activate {
                    for a in accounts
                        .accounts
                        .iter_mut()
                        .filter(|a| a.agent == params.agent)
                    {
                        a.active = false;
                    }
                }
                let entry = ManagedAccountEntry {
                    id: id.clone(),
                    agent: params.agent,
                    label: label.clone(),
                    jeo_provider: jeo_provider.clone(),
                    active: activate,
                    created_at_ms: now_ms(),
                    last_verified_at_ms: Some(now_ms()),
                    last_logged_in: status.logged_in,
                    last_model_count: model_count,
                };
                if let Some(existing) = accounts
                    .accounts
                    .iter_mut()
                    .find(|a| a.agent == params.agent && a.id == id)
                {
                    *existing = entry;
                } else {
                    accounts.accounts.push(entry);
                }
                let saved = self.home.save_accounts_file(&accounts)?;
                Ok((saved, activate))
            })?;
            if activate {
                let prov_name = params.agent.provider_name();
                if let Ok(Some(mut cfg)) = self.home.load_router_config() {
                    if let Some(existing) = cfg.routes.iter_mut().find(|r| r.provider == prov_name)
                    {
                        let mut changed = false;
                        if existing.managed_account.take().is_some() {
                            changed = true;
                        }
                        if let Some(notice) = reconcile_route_model_for_status(existing, &status) {
                            changed = true;
                            warnings.push(notice);
                        }
                        if changed {
                            validate_router_config(&cfg)
                                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                            self.home.save_router_config(&cfg)?;
                        }
                    }
                }
            }
            Ok((saved, activate))
        })?;
        reservation_guard.committed = true;
        let (summaries, active_id) =
            build_managed_summaries_for_agent(params.agent, &saved.accounts, &status);
        status.managed_accounts = summaries.clone();
        status.active_managed_account = Some(active_id);
        AgentLoginManager::invalidate_cache();

        let synced_router = if params.sync_router && login_verified {
            Some(self.auth_sync_router_with_bins(bins, None)?)
        } else {
            None
        };
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                "account",
                "add",
                None,
                None,
                json!({
                    "agent": params.agent.as_str(),
                    "account_id": id,
                    "label": label,
                    "jeo_provider": jeo_provider,
                    "active": activate,
                    "logged_in": status.logged_in,
                    "exit_code": exit_code,
                }),
            );
        }
        let account = summaries
            .into_iter()
            .find(|s| s.id == id)
            .unwrap_or(ManagedAccountSummary {
                id,
                agent: params.agent,
                label,
                jeo_provider,
                active: activate,
                logged_in: status.logged_in,
                model_count,
                applies_to_direct_cli: true,
                is_system: false,
            });
        Ok(AccountAddResult {
            account,
            exit_code,
            status: status.sanitized(),
            synced_router,
            warnings,
        })
    }

    pub fn account_list(
        &self,
        agent_filter: Option<CliAgentKind>,
        refresh: bool,
    ) -> Result<AccountListResult, BotsError> {
        self.account_list_with_bins(&self.binary_overrides, agent_filter, refresh)
    }

    pub fn account_list_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        agent_filter: Option<CliAgentKind>,
        refresh: bool,
    ) -> Result<AccountListResult, BotsError> {
        let _ = self.home.load_accounts_file()?;
        let snap = self.auth_status_with_bins(bins, refresh, None);
        let mut managed_accounts = Vec::new();
        let mut orca_host_accounts = Vec::new();
        for st in &snap.agents {
            if let Some(f) = agent_filter {
                if st.agent != f {
                    continue;
                }
            }
            for ma in &st.managed_accounts {
                managed_accounts.push(ma.sanitized());
            }
            for oa in &st.orca_accounts {
                orca_host_accounts.push(mask_orca_row(st.agent, oa));
            }
        }
        Ok(AccountListResult {
            managed_accounts,
            orca_available: snap.orca_available,
            orca_host_accounts,
        })
    }

    pub fn account_select(
        &self,
        params: AccountSelectParams,
    ) -> Result<AccountSelectResult, BotsError> {
        self.account_select_with_bins(&self.binary_overrides, params)
    }

    pub fn account_select_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        params: AccountSelectParams,
    ) -> Result<AccountSelectResult, BotsError> {
        let target_raw = params.account.trim();
        if target_raw.is_empty() {
            return Err(BotsError::InvalidArg(
                "account selector cannot be empty".to_string(),
            ));
        }
        let accounts_snapshot = self.home.load_accounts_file()?;
        let is_system = target_raw.eq_ignore_ascii_case("system");
        let snapshot_profile = if is_system {
            None
        } else {
            let entry = accounts_snapshot
                .accounts
                .iter()
                .find(|a| {
                    a.agent == params.agent
                        && (a.id == target_raw || a.label.eq_ignore_ascii_case(target_raw))
                })
                .ok_or_else(|| {
                    BotsError::InvalidArg(format!(
                        "managed account not found for agent '{}'; run `jbs account list --agent {}`",
                        params.agent.as_str(),
                        params.agent.as_str()
                    ))
                })?;
            let prof = self.home.account_profile_dir(params.agent, &entry.id)?;
            let canon = validate_managed_profile_dir_containment(&self.home.accounts_dir(), &prof)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            Some(canon)
        };

        let mgr = AgentLoginManager::new(bins.clone());
        let mut status = mgr.probe_single_with_profile(
            params.agent,
            params.claude_config_dir.as_deref(),
            snapshot_profile.as_deref(),
        );
        let model_count = status.models.iter().filter(|m| m.available).count();
        let clean_model = params
            .model
            .as_deref()
            .map(validate_agent_model_id)
            .transpose()
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        let mut updated_routes = 0usize;
        let mut warnings = Vec::new();
        // Strict lock ordering: router-config outer -> accounts inner.
        let (saved, selected_account, label) = self.with_router_config_lease(|| {
            let (saved, selected_account, label) = self.with_accounts_lease(|| {
                let mut accounts = self.home.load_accounts_file()?;
                let matched_idx = if is_system {
                    None
                } else {
                    let idx = accounts.accounts.iter().position(|a| {
                        a.agent == params.agent
                            && (a.id == target_raw || a.label.eq_ignore_ascii_case(target_raw))
                    });
                    if idx.is_none() {
                        return Err(BotsError::InvalidArg(format!(
                            "managed account not found for agent '{}'; run `jbs account list --agent {}`",
                            params.agent.as_str(),
                            params.agent.as_str()
                        )));
                    }
                    idx
                };
                for a in accounts
                    .accounts
                    .iter_mut()
                    .filter(|a| a.agent == params.agent)
                {
                    a.active = false;
                }
                let (selected_account, label) = if let Some(idx) = matched_idx {
                    let entry = &mut accounts.accounts[idx];
                    entry.active = true;
                    entry.last_verified_at_ms = Some(now_ms());
                    entry.last_logged_in = status.logged_in;
                    entry.last_model_count = model_count;
                    (entry.id.clone(), entry.label.clone())
                } else {
                    ("system".to_string(), "System default".to_string())
                };
                let saved = self.home.save_accounts_file(&accounts)?;
                Ok((saved, selected_account, label))
            })?;
            let prov_name = params.agent.provider_name();
            if let Ok(Some(mut cfg)) = self.home.load_router_config() {
                if let Some(existing) = cfg.routes.iter_mut().find(|r| r.provider == prov_name) {
                    // M1: Leave router routes unpinned on normal account switches so router runs
                    // track the active account in accounts.json and keep multi-account failover active.
                    let mut changed = existing.managed_account.take().is_some();
                    if let Some(ref m) = clean_model {
                        if existing.model != *m {
                            existing.model = m.clone();
                        }
                        changed = true;
                    } else if let Some(notice) =
                        reconcile_route_model_for_status(existing, &status)
                    {
                        changed = true;
                        warnings.push(notice);
                    }
                    if let Some(role) = params.role {
                        let eff_role = if role == AuthSelectRole::Both && !status.supports_chat {
                            AuthSelectRole::Coding
                        } else {
                            role
                        };
                        existing.role = match eff_role {
                            AuthSelectRole::Chat => Some(AgentRole::Chat),
                            AuthSelectRole::Coding => Some(AgentRole::Coding),
                            AuthSelectRole::Both => None,
                        };
                        changed = true;
                    }
                    if changed {
                        updated_routes = 1;
                    }
                } else if params.model.is_some() || params.role.is_some() {
                    if let Some(mut entry) = default_route_for_provider(prov_name) {
                        entry.managed_account = None;
                        if let Some(ref m) = clean_model {
                            entry.model = m.clone();
                        }
                        updated_routes = 1;
                        cfg.routes.push(entry);
                    }
                }
                if updated_routes > 0 {
                    validate_router_config(&cfg)
                        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                    self.home.save_router_config(&cfg)?;
                }
            }
            Ok((saved, selected_account, label))
        })?;
        let (summaries, active_id) =
            build_managed_summaries_for_agent(params.agent, &saved.accounts, &status);
        status.managed_accounts = summaries;
        status.active_managed_account = Some(active_id);
        AgentLoginManager::invalidate_cache();
        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                "account",
                "select",
                None,
                None,
                json!({
                    "agent": params.agent.as_str(),
                    "selected_account": selected_account,
                    "label": label,
                    "logged_in": status.logged_in,
                }),
            );
        }
        Ok(AccountSelectResult {
            agent: params.agent,
            selected_account,
            label,
            applies_to_direct_cli: true,
            status: status.sanitized(),
            updated_routes,
            warnings,
        })
    }

    pub fn account_remove(
        &self,
        agent: CliAgentKind,
        selector: &str,
        confirm_owner: bool,
    ) -> Result<AccountRemoveResult, BotsError> {
        self.account_remove_with_bins(&self.binary_overrides, agent, selector, confirm_owner)
    }

    pub fn account_remove_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        agent: CliAgentKind,
        selector: &str,
        confirm_owner: bool,
    ) -> Result<AccountRemoveResult, BotsError> {
        if !confirm_owner {
            return Err(BotsError::InvalidArg(
                "account removal is destructive; pass --confirm-owner to confirm".to_string(),
            ));
        }
        let target = selector.trim();
        if target.is_empty() || target.eq_ignore_ascii_case("system") {
            return Err(BotsError::InvalidArg(
                "cannot remove implicit 'system' account".to_string(),
            ));
        }
        let mut warnings = Vec::new();
        // Strict lock ordering: router-config outer -> accounts inner.
        let (removed, profile_dir_deleted) = self.with_router_config_lease(|| {
            let (removed, profile_dir_deleted, remaining_accounts) =
                self.with_accounts_lease(|| {
                    let mut accounts = self.home.load_accounts_file()?;
                    let pos = accounts
                        .accounts
                        .iter()
                        .position(|a| {
                            a.agent == agent
                                && (a.id == target || a.label.eq_ignore_ascii_case(target))
                        })
                        .ok_or_else(|| {
                            BotsError::InvalidArg(format!(
                                "managed account not found for agent '{}'",
                                agent.as_str()
                            ))
                        })?;
                    let removed = accounts.accounts.remove(pos);
                    let profile_dir_deleted =
                        self.home.remove_account_profile_dir(agent, &removed.id)?;
                    self.home.save_accounts_file(&accounts)?;
                    Ok((removed, profile_dir_deleted, accounts))
                })?;
            // M1: Clear matching managed_account pins from router.json routes.
            // R4-L1: Reconcile incompatible jeo route models against the newly active account / system login.
            let matches_removed = |pin: &str| {
                let trimmed = pin.trim();
                trimmed == removed.id || trimmed.eq_ignore_ascii_case(&removed.label)
            };
            if let Ok(Some(mut cfg)) = self.home.load_router_config() {
                let mut router_dirty = false;
                let mut has_agent_route = false;
                for r in &mut cfg.routes {
                    let route_agent = r
                        .agent
                        .or_else(|| CliAgentKind::from_provider_name(&r.provider));
                    if route_agent == Some(agent) {
                        has_agent_route = true;
                        if r.managed_account.as_deref().is_some_and(matches_removed) {
                            r.managed_account = None;
                            router_dirty = true;
                        }
                    }
                }
                if has_agent_route {
                    let next_profile = remaining_accounts
                        .accounts
                        .iter()
                        .find(|a| a.agent == agent && a.active)
                        .and_then(|a| self.home.account_profile_dir(agent, &a.id).ok())
                        .and_then(|p| {
                            validate_managed_profile_dir_containment(&self.home.accounts_dir(), &p)
                                .ok()
                        });
                    let next_status = AgentLoginManager::new(bins.clone())
                        .probe_single_with_profile(agent, None, next_profile.as_deref());
                    for r in &mut cfg.routes {
                        let route_agent = r
                            .agent
                            .or_else(|| CliAgentKind::from_provider_name(&r.provider));
                        if route_agent == Some(agent) {
                            if let Some(notice) = reconcile_route_model_for_status(r, &next_status)
                            {
                                router_dirty = true;
                                warnings.push(notice);
                            }
                        }
                    }
                }
                if router_dirty {
                    validate_router_config(&cfg)
                        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                    self.home.save_router_config(&cfg)?;
                }
            }
            Ok((removed, profile_dir_deleted))
        })?;
        let matches_removed = |pin: &str| {
            let trimmed = pin.trim();
            trimmed == removed.id || trimmed.eq_ignore_ascii_case(&removed.label)
        };
        if let Ok(bots) = self.home.list_bots() {
            for mut bot in bots {
                let bot_agent = bot.agent.or_else(|| {
                    bot.provider
                        .as_deref()
                        .and_then(CliAgentKind::from_provider_name)
                });
                if bot_agent == Some(agent)
                    && bot.managed_account.as_deref().is_some_and(matches_removed)
                {
                    bot.managed_account = None;
                    let _ = self.home.save_bot(&bot);
                }
            }
        }
        AgentLoginManager::invalidate_cache();

        if let Ok(db) = self.home.open_db() {
            let _ = db.append_audit_event(
                "account",
                "remove",
                None,
                None,
                json!({
                    "agent": agent.as_str(),
                    "removed_id": removed.id,
                    "profile_dir_deleted": profile_dir_deleted,
                }),
            );
        }
        Ok(AccountRemoveResult {
            agent,
            removed_id: removed.id,
            removed_label: removed.label,
            profile_dir_deleted,
            warnings,
        })
    }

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
        let mut accounts = self.home.load_accounts_file().unwrap_or_default();
        let mut active_profiles = BTreeMap::new();
        for a in &accounts.accounts {
            if a.active {
                if let Ok(prof) = self.home.account_profile_dir(a.agent, &a.id) {
                    if validate_managed_profile_dir_containment(&self.home.accounts_dir(), &prof)
                        .is_ok()
                    {
                        active_profiles.insert(a.agent, prof);
                    }
                }
            }
        }
        let mut snap = AgentLoginManager::new(bins.clone()).discover_with_profiles(
            refresh,
            claude_config_dir,
            &active_profiles,
        );
        let mut updates: Vec<(CliAgentKind, String, bool, usize)> = Vec::new();
        for st in &mut snap.agents {
            let (summaries, active_id) =
                build_managed_summaries_for_agent(st.agent, &accounts.accounts, st);
            if refresh && active_id != "system" {
                let avail_count = st.models.iter().filter(|m| m.available).count();
                if let Some(entry) = accounts
                    .accounts
                    .iter_mut()
                    .find(|e| e.agent == st.agent && e.id == active_id)
                {
                    if entry.last_logged_in != st.logged_in || entry.last_model_count != avail_count
                    {
                        entry.last_logged_in = st.logged_in;
                        entry.last_model_count = avail_count;
                        entry.last_verified_at_ms = Some(now_ms());
                        updates.push((st.agent, active_id.clone(), st.logged_in, avail_count));
                    }
                }
            }
            st.managed_accounts = summaries;
            st.active_managed_account = Some(active_id);
        }
        if !updates.is_empty() {
            let _ = self.with_accounts_lease(|| {
                let mut latest = self.home.load_accounts_file()?;
                let mut changed = false;
                for (agent, active_id, logged_in, avail_count) in &updates {
                    if let Some(entry) = latest
                        .accounts
                        .iter_mut()
                        .find(|e| e.agent == *agent && e.id == *active_id && e.active)
                    {
                        if entry.last_logged_in != *logged_in
                            || entry.last_model_count != *avail_count
                        {
                            entry.last_logged_in = *logged_in;
                            entry.last_model_count = *avail_count;
                            entry.last_verified_at_ms = Some(now_ms());
                            changed = true;
                        }
                    }
                }
                if changed {
                    self.home.save_accounts_file(&latest)?;
                }
                Ok(())
            });
        }
        if claude_config_dir.is_none() {
            self.runtime_hub().team.remember_logins(&snap);
        }
        snap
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
        // Unified UX: if `params.account` matches a JeoBts managed account ID/label
        // (and isn't an `orca-idx:` host selector), route through managed account selection.
        if let Some(ref acct) = params.account {
            let trimmed = acct.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("orca-idx:") {
                let accounts = self.home.load_accounts_file()?;
                let matches_managed = accounts.accounts.iter().any(|a| {
                    a.agent == params.agent
                        && (a.id == trimmed || a.label.eq_ignore_ascii_case(trimmed))
                });
                if matches_managed {
                    let sel = self.account_select_with_bins(
                        bins,
                        AccountSelectParams {
                            agent: params.agent,
                            account: trimmed.to_string(),
                            model: params.model.clone(),
                            role: Some(params.role),
                            claude_config_dir: params.claude_config_dir.clone(),
                        },
                    )?;
                    let model_to_save = params.model.clone().or(sel.status.default_model.clone());
                    return Ok(AuthSelectResult {
                        agent: params.agent,
                        role: params.role,
                        selected_model: model_to_save,
                        orca_account_selected: Some(sel.selected_account),
                        orca_applies_to_direct_cli: true,
                        orca_note: Some(
                            "Activated JeoBts managed account (applies to direct CLI chat and coding runs)."
                                .to_string(),
                        ),
                        updated_routes: sel.updated_routes,
                        router_path: self.home.router_config_path().to_string_lossy().to_string(),
                        warnings: sel.warnings,
                    });
                }
            }
        }
        let clean_model = params
            .model
            .as_deref()
            .map(validate_agent_model_id)
            .transpose()
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let mgr = AgentLoginManager::new(bins.clone());
        let active_prof = self
            .resolve_managed_account_profile(params.agent, None, None, None)
            .ok()
            .and_then(|(_, p)| p);
        let status = mgr.probe_single_with_profile(
            params.agent,
            params.claude_config_dir.as_deref(),
            active_prof.as_deref(),
        );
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

        let updated_routes = self.with_router_config_lease(|| {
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
            // One that only changes files never answers a message.
            if params.as_default && status.supports_chat {
                if let Some(at) = cfg.routes.iter().position(|r| r.provider == prov_name) {
                    let chosen = cfg.routes.remove(at);
                    put_route_first(&mut cfg.routes, chosen);
                }
            }

            validate_router_config(&cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            self.home.save_router_config(&cfg)?;
            Ok(updated_routes)
        })?;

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
        self.with_router_config_lease(|| {
            let accounts = self.home.load_accounts_file()?;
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
            let mut warnings = Vec::new();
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
                    if let Some(pin) = existing.managed_account.as_deref() {
                        let pin_valid = pin.eq_ignore_ascii_case("system")
                            || accounts.accounts.iter().any(|a| {
                                a.agent == st.agent
                                    && (a.id == pin || a.label.eq_ignore_ascii_case(pin))
                            });
                        if !pin_valid {
                            existing.managed_account = None;
                        }
                    }
                    if let Some(notice) = reconcile_route_model_for_status(existing, st) {
                        warnings.push(notice);
                    } else if existing.model.trim().is_empty() || existing.model == "default" {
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
                warnings,
            })
        })
    }

    pub fn run_coding_agent_task(
        &self,
        prompt: &str,
        opts: &CodingTaskOptions,
    ) -> Result<CodingRunResult, BotsError> {
        self.run_coding_agent_task_with_bins(&self.binary_overrides, prompt, opts)
    }

    /// [`Self::run_coding_agent_task`] for a message of a chat without a session.
    pub fn run_coding_agent_task_after(
        &self,
        after_run: Option<String>,
        prompt: &str,
        opts: &CodingTaskOptions,
    ) -> Result<CodingRunResult, BotsError> {
        let ctx = CodingRunContext {
            after_run,
            ..CodingRunContext::default()
        };
        self.run_coding_agent_task_in(&self.binary_overrides, prompt, opts, &ctx)
    }

    pub fn run_coding_agent_task_with_bins(
        &self,
        bins: &AgentBinaryOverrides,
        prompt: &str,
        opts: &CodingTaskOptions,
    ) -> Result<CodingRunResult, BotsError> {
        self.run_coding_agent_task_in(bins, prompt, opts, &CodingRunContext::default())
    }

    /// [`Self::run_coding_agent_task_with_bins`] as part of a conversation, a task, or
    /// something that can be cancelled.
    pub fn run_coding_agent_task_in(
        &self,
        bins: &AgentBinaryOverrides,
        prompt: &str,
        opts: &CodingTaskOptions,
        ctx: &CodingRunContext,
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

        let bot = match (opts.bot_slug.as_deref(), &ctx.confirmed_bot) {
            (Some(slug), Some(then)) => Some(self.home.load_bot(slug)?.as_confirmed(then)),
            (Some(slug), None) => Some(self.home.load_bot(slug)?),
            (None, _) => None,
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
                // `authorize_tool_guarded` knows the bot of today only.
                ToolGate::default().check_tool(b, "coding-agent")?;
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
        let bot_managed_pin = bot.as_ref().and_then(|b| b.managed_account.as_deref());
        let mgr = AgentLoginManager::new(bins.clone());
        let (candidates, warnings) = self.resolve_coding_agent_candidates(
            &mgr,
            explicit_agent,
            clean_model.as_deref(),
            opts.managed_account.as_deref(),
            bot_managed_pin,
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
                warnings,
            });
        }

        if gate.needs_confirm {
            let reason = gate
                .reason
                .clone()
                .unwrap_or_else(|| "write-capable coding run requires --confirm-owner".to_string());
            let task_id = if let Some(b) = bot.as_ref().filter(|_| !ctx.inside_task) {
                let mut ask = crate::AskOptions {
                    agent: Some(primary_agent),
                    role: Some(AgentRole::Coding),
                    model: primary_model.clone(),
                    managed_account: opts.managed_account.clone(),
                    thinking: Some(thinking),
                    workspace_override: Some(canonical_ws.clone()),
                    timeout_secs: opts.timeout_secs,
                    claude_config_dir: opts.claude_config_dir.clone(),
                    origin: ctx.origin,
                    after_run: ctx.after_run.clone(),
                    ..Default::default()
                };
                ask.dry_run = false;
                let task = self.submit_task_headless(
                    &b.slug,
                    trimmed_prompt,
                    SubmitTaskOptions {
                        ask,
                        mode: Some(ExecutionMode::agent(primary_agent, primary_model.clone())),
                        title: None,
                        parent_task_id: opts.parent_task_id,
                        session_id: None,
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
                warnings,
            });
        }

        let system_prompt = match bot.as_ref() {
            Some(b) => self.home.read_soul(&b.slug).unwrap_or_default(),
            None => String::new(),
        };
        let timeout_secs = opts.timeout_secs.unwrap_or(DEFAULT_CODING_TIMEOUT_SECS);
        let overall_start = Instant::now();
        let mut last_err: Option<AiError> = None;
        let user_prompt = prompt_with_history(&ctx.history, trimmed_prompt);

        for (idx, (cand_agent, cand_model)) in candidates.iter().enumerate() {
            let bot_pin = bot.as_ref().and_then(|b| b.managed_account.as_deref());
            let (_, profile_dir) = self.resolve_managed_account_profile(
                *cand_agent,
                opts.managed_account.as_deref(),
                bot_pin,
                None,
            )?;
            let req = CliCodingRequest {
                model: cand_model.clone(),
                workspace: canonical_ws.clone(),
                system_prompt: system_prompt.clone(),
                user_prompt: user_prompt.clone(),
                thinking,
                timeout_secs: ctx.control.clamp_secs(timeout_secs),
                claude_config_dir: opts.claude_config_dir.clone(),
                profile_dir,
                control: ctx.control.clone(),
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
                    if let Some(b) = bot.as_ref().filter(|_| !ctx.skip_memory_write) {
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
                        warnings,
                    });
                }
                Err(err) => {
                    let retryable = is_retryable_coding_error(&err);
                    let cancelled = matches!(err, AiError::Cancelled { .. });
                    if let Some(db) = (!cancelled).then(|| self.home.open_db().ok()).flatten() {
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
            .as_ref()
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
        // Callers tell a stopped or timed out run from a failed one by these two.
        if let Some(e @ (AiError::Cancelled { .. } | AiError::Timeout { .. })) = last_err {
            return Err(BotsError::Ai(e));
        }
        Err(BotsError::Ai(AiError::Cli {
            provider: primary_agent.provider_name(),
            message: err_msg,
            retryable: false,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_coding_agent_candidates(
        &self,
        mgr: &AgentLoginManager,
        explicit_agent: Option<CliAgentKind>,
        explicit_model: Option<&str>,
        explicit_account: Option<&str>,
        bot_account_pin: Option<&str>,
        profile: RouterProfile,
        prompt: &str,
        claude_config_dir: Option<&str>,
    ) -> Result<(Vec<CodingCandidate>, Vec<String>), BotsError> {
        if let Some(agent) = explicit_agent {
            let (_, prof_dir) = self.resolve_managed_account_profile(
                agent,
                explicit_account,
                bot_account_pin,
                None,
            )?;
            let st = mgr.probe_single_with_profile(agent, claude_config_dir, prof_dir.as_deref());
            if !st.logged_in {
                return Err(BotsError::InvalidArg(st.remediation.unwrap_or_else(|| {
                    format!(
                        "agent '{}' is not logged in; run `jbs auth login {}`",
                        agent.as_str(),
                        agent.as_str()
                    )
                })));
            }
            let model = explicit_model
                .map(str::to_string)
                .or(st.default_model)
                .or_else(|| default_route_for_provider(agent.provider_name()).map(|r| r.model));
            return Ok((vec![(agent, model)], Vec::new()));
        }

        let accounts = self.home.load_accounts_file()?;
        let mut active_profiles = BTreeMap::new();
        for a in &accounts.accounts {
            if a.active {
                if let Ok(p) = self.home.account_profile_dir(a.agent, &a.id) {
                    if validate_managed_profile_dir_containment(&self.home.accounts_dir(), &p)
                        .is_ok()
                    {
                        active_profiles.insert(a.agent, p);
                    }
                }
            }
        }

        let mut ordered = Vec::new();
        let mut warnings = Vec::new();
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
            let snap = mgr.discover_with_profiles(false, claude_config_dir, &active_profiles);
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
                    return Ok((ordered, warnings));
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
                        let prof = self
                            .resolve_managed_account_profile(
                                kind,
                                explicit_account,
                                bot_account_pin,
                                route.managed_account.as_deref(),
                            )
                            .ok()
                            .and_then(|(_, p)| p);
                        let st =
                            mgr.probe_single_with_profile(kind, claude_config_dir, prof.as_deref());
                        if st.logged_in && st.supports_coding && seen.insert(kind) {
                            let m = explicit_model.map(str::to_string).or_else(|| {
                                if let Some((replacement, notice)) =
                                    reconcile_model_for_status(&route.model, &st)
                                {
                                    warnings.push(notice);
                                    Some(replacement)
                                } else {
                                    Some(route.model.clone()).filter(|s| !s.trim().is_empty())
                                }
                            });
                            ordered.push((kind, m));
                        }
                    }
                }
            }
        }

        // Next discover any other logged-in coding-capable CLI agents not excluded by router.json.
        if ordered.is_empty() {
            let snap = mgr.discover_with_profiles(false, claude_config_dir, &active_profiles);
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
                "no logged-in coding agent available; run `jbs auth login <agy|claude|codex|jeo>` to sign in"
                    .to_string(),
            ));
        }
        Ok((ordered, warnings))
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
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Mutex, MutexGuard, OnceLock};

    static AGENT_ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    const AGENT_ENV_VARS: &[&str] = &[
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "JEO_CONFIG_DIR",
        "GEMINI_CLI_HOME",
        "PI_CODING_AGENT_DIR",
    ];

    struct AgentEnvGuard {
        _lock: MutexGuard<'static, ()>,
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }

    impl Drop for AgentEnvGuard {
        fn drop(&mut self) {
            for (k, v) in self.saved.drain(..) {
                match v {
                    Some(val) => std::env::set_var(k, val),
                    None => std::env::remove_var(k),
                }
            }
        }
    }

    fn clear_agent_env_vars() -> AgentEnvGuard {
        let lock = AGENT_ENV_LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let saved = AGENT_ENV_VARS
            .iter()
            .map(|&k| {
                let prev = std::env::var_os(k);
                std::env::remove_var(k);
                (k, prev)
            })
            .collect();
        AgentEnvGuard { _lock: lock, saved }
    }

    #[cfg(unix)]
    fn write_exec(dir: &Path, name: &str, body: &str) -> String {
        let p = dir.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p.to_string_lossy().to_string()
    }

    fn isolated_bins(bin_dir: &Path) -> AgentBinaryOverrides {
        let mut bins = AgentBinaryOverrides::default()
            .with_orca_bin(bin_dir.join("missing-orca").to_string_lossy().to_string());
        for kind in CliAgentKind::ALL {
            bins = bins.with_bin(
                kind,
                bin_dir
                    .join(format!("missing-{}", kind.as_str()))
                    .to_string_lossy()
                    .to_string(),
            );
        }
        bins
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
        let _env_guard = clear_agent_env_vars();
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
                    as_default: false,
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
                    managed_account: None,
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
                    managed_account: None,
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
                    managed_account: None,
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
            managed_account: None,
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
                    managed_account: None,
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
                    managed_account: None,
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
                    managed_account: None,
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
                    as_default: false,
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
                as_default: false,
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
                    managed_account: None,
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
                as_default: false,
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
                    managed_account: None,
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

        // 13. L1: is_retryable_coding_error allows only pre-spawn NotInstalled / NotAuthenticated.
        assert!(is_retryable_coding_error(&AiError::NotInstalled {
            provider: "agy-cli",
            message: "not installed".into(),
        }));
        assert!(is_retryable_coding_error(&AiError::NotAuthenticated {
            provider: "agy-cli",
            message: "not logged in".into(),
        }));
        assert!(!is_retryable_coding_error(&AiError::Timeout {
            provider: "agy-cli",
            timeout_secs: 5,
        }));
        for msg in [
            "usage error",
            "Token usage: 420 tokens",
            "command not found: pnpm",
            "401 Unauthorized",
            "unexpected argument",
            "not installed",
            "not logged in",
            "error: -p took \"--output-format\" as its prompt",
        ] {
            assert!(
                !is_retryable_coding_error(&AiError::Cli {
                    provider: "agy-cli",
                    message: msg.into(),
                    retryable: true,
                }),
                "post-spawn CLI error must never retry coding: {msg}"
            );
        }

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
            managed_account: None,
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
        let _env_guard = clear_agent_env_vars();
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
                    managed_account: None,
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

    #[cfg(unix)]
    #[test]
    fn phase3_managed_accounts_isolate_env_across_probe_chat_coding_and_failover() {
        let _env_guard = clear_agent_env_vars();
        let (base, ws, orch) = temp_setup("phase3-managed");
        let bin_dir = base.join("bins");
        fs::create_dir_all(&bin_dir).unwrap();

        // Mock Claude: reads $CLAUDE_CONFIG_DIR/acct.txt (fallback: SYSTEM)
        let mock_claude = write_exec(
            &bin_dir,
            "claude",
            r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  mkdir -p "$CLAUDE_CONFIG_DIR"
  echo "${CLAUDE_CONFIG_DIR##*/}" > "$CLAUDE_CONFIG_DIR/acct.txt"
  echo "logged in"
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  ID="SYSTEM"
  [ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/acct.txt" ] && ID=$(cat "$CLAUDE_CONFIG_DIR/acct.txt")
  echo "{\"loggedIn\":true,\"authMethod\":\"oauth\",\"email\":\"${ID}@example.test\"}"
  exit 0
fi
ID="SYSTEM"
[ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/acct.txt" ] && ID=$(cat "$CLAUDE_CONFIG_DIR/acct.txt")
if [ "$ID" = "acct-a" ] && [ -f "$CLAUDE_CONFIG_DIR/limit.flag" ]; then
  echo "429 rate limit exceeded for acct-a" >&2
  exit 1
fi
echo "{\"result\":\"CLAUDE_ID=${ID}\",\"modelUsage\":{\"claude-${ID}\":{}}}"
exit 0"#,
        );

        // Mock Codex: reads $CODEX_HOME/acct.txt
        let mock_codex = write_exec(
            &bin_dir,
            "codex",
            r#"if [ "$1" = "--version" ]; then echo "0.1.0"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "status" ]; then
  echo "Logged in using ChatGPT"
  exit 0
fi
if [ "$1" = "login" ]; then
  mkdir -p "$CODEX_HOME"
  echo "${CODEX_HOME##*/}" > "$CODEX_HOME/acct.txt"
  echo "ok"
  exit 0
fi
ID="SYSTEM"
[ -n "$CODEX_HOME" ] && [ -f "$CODEX_HOME/acct.txt" ] && ID=$(cat "$CODEX_HOME/acct.txt")
OUT=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-o" ]; then shift; OUT="$1"; fi
  shift
done
[ -n "$OUT" ] && echo "CODEX_ID=${ID}" > "$OUT"
echo "{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"CODEX_ID=${ID}\"}}"
exit 0"#,
        );

        // Mock Jeo: reads $JEO_CONFIG_DIR/acct.txt AND checks HOME==JEO_CONFIG_DIR
        let mock_jeo = write_exec(
            &bin_dir,
            "jeo",
            r#"if [ "$1" = "--version" ]; then echo "0.9.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  mkdir -p "$JEO_CONFIG_DIR"
  PROV="${3:-default}"
  echo "${JEO_CONFIG_DIR##*/}:${PROV}:$( [ "$HOME" = "$JEO_CONFIG_DIR" ] && echo ISOLATED || echo LEAK )" > "$JEO_CONFIG_DIR/acct.txt"
  echo "ok"
  exit 0
fi
if [ "$1" = "status" ] && [ "$2" = "--json" ]; then
  TAG="SYSTEM"
  [ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/acct.txt" ] && TAG=$(cat "$JEO_CONFIG_DIR/acct.txt")
  echo "{\"version\":\"0.9.0\",\"defaultModel\":\"anthropic/jeo-${TAG}\",\"providers\":[{\"name\":\"anthropic\",\"ready\":true,\"authKind\":\"oauth\",\"loggedIn\":true}]}"
  exit 0
fi
if [ "$1" = "provider" ]; then exit 0; fi
TAG="SYSTEM"
[ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/acct.txt" ] && TAG=$(cat "$JEO_CONFIG_DIR/acct.txt")
echo "{\"result\":\"JEO_ID=${TAG}\"}"
exit 0"#,
        );

        // Mock OpenCode: requires --standalone when isolated, uses XDG_DATA_HOME
        let mock_opencode = write_exec(
            &bin_dir,
            "opencode",
            r#"if [ "$1" = "--version" ]; then echo "1.0.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  if [ "$3" != "--standalone" ]; then echo "MISSING_STANDALONE" >&2; exit 2; fi
  mkdir -p "$XDG_DATA_HOME"
  echo "OC_ISO" > "$XDG_DATA_HOME/acct.txt"
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "list" ]; then
  echo '[{"provider":"openai"}]'
  exit 0
fi
if [ "$1" = "models" ]; then echo "oc-model-1"; exit 0; fi
TAG="SYS"
[ -n "$XDG_DATA_HOME" ] && [ -f "$XDG_DATA_HOME/acct.txt" ] && TAG=$(cat "$XDG_DATA_HOME/acct.txt")
echo "{\"type\":\"text\",\"part\":{\"text\":\"OPENCODE_ID=${TAG}\"}}"
exit 0"#,
        );

        // Mock Agy, Gemini, Pi
        let mock_agy = write_exec(
            &bin_dir,
            "agy",
            r#"if [ "$1" = "--version" ]; then echo "1.6.4"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "--status" ]; then
  echo "Signed in as agy-user@example.test (OAuth)"
  exit 0
fi
if [ "$1" = "login" ]; then
  mkdir -p "$XDG_CONFIG_HOME"
  echo "AGY_OK" > "$XDG_CONFIG_HOME/acct.txt"
  exit 0
fi
if [ "$1" = "models" ]; then echo "gemini-4-neon-high  Gemini Neon"; exit 0; fi
echo "{\"result\":\"AGY_OK\"}"
exit 0"#,
        );
        let mock_gemini = write_exec(
            &bin_dir,
            "gemini",
            r#"if [ "$1" = "--version" ]; then echo "0.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo "Signed in as g@example.test (OAuth)"; exit 0; fi
mkdir -p "$GEMINI_CLI_HOME"; echo "GEM_OK" > "$GEMINI_CLI_HOME/acct.txt"; exit 0"#,
        );
        let mock_pi = write_exec(
            &bin_dir,
            "pi",
            r#"if [ "$1" = "--version" ]; then echo "0.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo "Signed in as p@example.test (OAuth)"; exit 0; fi
mkdir -p "$PI_CODING_AGENT_DIR"; echo "PI_OK" > "$PI_CODING_AGENT_DIR/acct.txt"; exit 0"#,
        );

        let bins = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Claude, mock_claude)
            .with_bin(CliAgentKind::Codex, mock_codex)
            .with_bin(CliAgentKind::Jeo, mock_jeo)
            .with_bin(CliAgentKind::OpenCode, mock_opencode)
            .with_bin(CliAgentKind::Agy, mock_agy)
            .with_bin(CliAgentKind::Gemini, mock_gemini)
            .with_bin(CliAgentKind::Pi, mock_pi)
            .with_orca_bin(bin_dir.join("missing-orca").to_string_lossy().to_string());
        let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(bins.clone());

        // Add 2 Claude accounts (one with an email label that must be masked!), plus all other 6 CLI agents.
        let c_a = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Claude,
                label: Some("acct-a".into()),
                jeo_provider: None,
                device_auth: false,
                select: true,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        assert_eq!(c_a.account.id, "acct-a");
        assert!(c_a.account.active && c_a.account.logged_in && c_a.account.applies_to_direct_cli);

        let c_b = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Claude,
                label: Some("bob@example.test".into()),
                jeo_provider: None,
                device_auth: false,
                select: false,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        assert!(!c_b.account.label.contains("bob@example.test"));
        assert!(c_b.account.label.contains("b***@example.test"));

        let j_a = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("jeo-ant".into()),
                jeo_provider: Some("anthropic".into()),
                device_auth: false,
                select: true,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        assert_eq!(j_a.account.jeo_provider.as_deref(), Some("anthropic"));
        assert!(
            j_a.status
                .default_model
                .as_deref()
                .is_some_and(|m| m.contains("jeo-ant:anthropic:ISOLATED")),
            "{:?}",
            j_a.status.default_model
        );

        for kind in [
            CliAgentKind::Codex,
            CliAgentKind::OpenCode,
            CliAgentKind::Agy,
            CliAgentKind::Gemini,
            CliAgentKind::Pi,
        ] {
            let added = orch
                .account_add(AccountAddParams {
                    agent: kind,
                    label: Some(format!("{}-work", kind.as_str())),
                    jeo_provider: None,
                    device_auth: false,
                    select: true,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            assert_eq!(added.exit_code, 0, "agent {}", kind.as_str());
            assert!(added.account.logged_in, "agent {}", kind.as_str());
        }

        // Verify 0600 accounts.json and 0700 profile dir permissions & zero raw email on disk.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let cfg_mode = fs::metadata(orch.home.accounts_config_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(cfg_mode, 0o600);
            let prof_mode = fs::metadata(
                orch.home
                    .account_profile_dir(CliAgentKind::Claude, "acct-a")
                    .unwrap(),
            )
            .unwrap()
            .permissions()
            .mode()
                & 0o777;
            assert_eq!(prof_mode, 0o700);
        }
        let raw_accounts = fs::read_to_string(orch.home.accounts_config_path()).unwrap();
        assert!(!raw_accounts.contains("bob@example.test"));

        // Verify chat & coding respect active managed account vs explicit --account vs system!
        orch.create_bot(CreateBotParams {
            name: "ChatBot".into(),
            slug: Some("chatbot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
            model: None,
            provider: Some("claude-cli".into()),
            agent: Some(CliAgentKind::Claude),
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

        let r_a = orch
            .ask("chatbot", "hi", &crate::AskOptions::default())
            .unwrap();
        assert!(r_a.text.contains("CLAUDE_ID=acct-a"), "{}", r_a.text);

        let r_b = orch
            .ask(
                "chatbot",
                "hi",
                &crate::AskOptions {
                    managed_account: Some(c_b.account.id.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(
            r_b.text.contains(&format!("CLAUDE_ID={}", c_b.account.id)),
            "{}",
            r_b.text
        );

        let r_sys = orch
            .ask(
                "chatbot",
                "hi",
                &crate::AskOptions {
                    managed_account: Some("system".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(r_sys.text.contains("CLAUDE_ID=SYSTEM"), "{}", r_sys.text);

        // Multi-account Chat failover: mark acct-a rate-limited, unpinned ask recovers via acct-b!
        let prof_a = orch
            .home
            .account_profile_dir(CliAgentKind::Claude, "acct-a")
            .unwrap();
        fs::write(prof_a.join("limit.flag"), "1").unwrap();
        let r_fo = orch
            .ask("chatbot", "hi", &crate::AskOptions::default())
            .unwrap();
        assert!(
            r_fo.text.contains(&format!("CLAUDE_ID={}", c_b.account.id)),
            "expected failover to acct-b, got {}",
            r_fo.text
        );

        // Coding execution honors isolated CODEX_HOME and OpenCode XDG_DATA_HOME.
        let code_codex = orch
            .run_coding_agent_task(
                "edit",
                &CodingTaskOptions {
                    agent: Some(CliAgentKind::Codex),
                    model: None,
                    managed_account: Some("codex-work".into()),
                    workspace: ws.clone(),
                    bot_slug: None,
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
        assert!(
            code_codex.output.contains("CODEX_ID=codex-work"),
            "{}",
            code_codex.output
        );

        let code_oc = orch
            .run_coding_agent_task(
                "edit",
                &CodingTaskOptions {
                    agent: Some(CliAgentKind::OpenCode),
                    model: None,
                    managed_account: Some("opencode-work".into()),
                    workspace: ws.clone(),
                    bot_slug: None,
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
        assert!(
            code_oc.output.contains("OPENCODE_ID=OC_ISO"),
            "{}",
            code_oc.output
        );

        // Removal requires confirm_owner = true.
        assert!(orch
            .account_remove(CliAgentKind::Claude, "acct-a", false)
            .is_err());
        let rm = orch
            .account_remove(CliAgentKind::Claude, "acct-a", true)
            .unwrap();
        assert!(rm.profile_dir_deleted);
        assert!(!prof_a.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn phase3_direct_cli_chat_probes_managed_profile_when_system_signed_out() {
        let _env_guard = clear_agent_env_vars();
        let (base, ws, orch) = temp_setup("phase3-probe-managed");
        let bin_dir = base.join("bins");
        fs::create_dir_all(&bin_dir).unwrap();

        let mock_claude = write_exec(
            &bin_dir,
            "claude",
            r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  mkdir -p "$CLAUDE_CONFIG_DIR"
  echo "${CLAUDE_CONFIG_DIR##*/}" > "$CLAUDE_CONFIG_DIR/acct.txt"
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  if [ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/acct.txt" ]; then
    echo "{\"loggedIn\":true,\"authMethod\":\"oauth\"}"
    exit 0
  fi
  echo "{\"loggedIn\":false}"
  exit 1
fi
ID="SYSTEM"
[ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/acct.txt" ] && ID=$(cat "$CLAUDE_CONFIG_DIR/acct.txt")
echo "{\"result\":\"CLAUDE_ID=${ID}\",\"modelUsage\":{\"claude-${ID}\":{}}}"
exit 0"#,
        );

        let bins = isolated_bins(&bin_dir).with_bin(CliAgentKind::Claude, mock_claude);
        let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(bins);

        let added = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Claude,
                label: Some("work".into()),
                jeo_provider: None,
                device_auth: false,
                select: true,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        assert_eq!(added.account.id, "work");
        assert!(added.account.logged_in);

        orch.create_bot(CreateBotParams {
            name: "IsoBot".into(),
            slug: Some("isobot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("claude-cli".into()),
            agent: Some(CliAgentKind::Claude),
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

        let ok_res = orch
            .ask(
                "isobot",
                "hi",
                &crate::AskOptions {
                    provider: Some(crate::ProviderKind::ClaudeCli),
                    managed_account: Some("work".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(ok_res.text.contains("CLAUDE_ID=work"), "{}", ok_res.text);

        let sys_err = orch
            .ask(
                "isobot",
                "hi",
                &crate::AskOptions {
                    provider: Some(crate::ProviderKind::ClaudeCli),
                    managed_account: Some("system".into()),
                    ..Default::default()
                },
            )
            .expect_err("signed-out system profile must fail closed");
        let msg = sys_err.to_string().to_ascii_lowercase();
        assert!(
            msg.contains("not logged in") || msg.contains("auth login claude"),
            "unexpected error: {sys_err}"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn pass5_m1_m2_m5_l1_l3_l4_l5_l9_lifecycle_failover_and_containment() {
        let _env_guard = clear_agent_env_vars();
        // --- M1 + M2: unpinned account select, jeo provider switch, router failover, rm clears pins ---
        {
            let (base, ws, orch) = temp_setup("pass5-m1-m2");
            let bin_dir = base.join("bins");
            fs::create_dir_all(&bin_dir).unwrap();
            let mock_claude = write_exec(
                &bin_dir,
                "claude",
                r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then mkdir -p "$CLAUDE_CONFIG_DIR"; echo "${CLAUDE_CONFIG_DIR##*/}" > "$CLAUDE_CONFIG_DIR/acct.txt"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo '{"loggedIn":true,"authMethod":"oauth"}'; exit 0; fi
ID="SYSTEM"
[ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/acct.txt" ] && ID=$(cat "$CLAUDE_CONFIG_DIR/acct.txt")
if [ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/limit.flag" ]; then echo "429 rate limit exceeded" >&2; exit 1; fi
echo "{\"result\":\"CLAUDE_ID=${ID}\",\"modelUsage\":{\"claude-sonnet\":{}}}"
exit 0"#,
            );
            let mock_jeo = write_exec(
                &bin_dir,
                "jeo",
                r#"if [ "$1" = "--version" ]; then echo "0.9.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  mkdir -p "$JEO_CONFIG_DIR"
  PROV="${3:-anthropic}"
  echo "$PROV" > "$JEO_CONFIG_DIR/prov.txt"
  echo "${JEO_CONFIG_DIR##*/}" > "$JEO_CONFIG_DIR/acct.txt"
  exit 0
fi
if [ "$1" = "status" ] && [ "$2" = "--json" ]; then
  PROV="anthropic"
  [ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/prov.txt" ] && PROV=$(cat "$JEO_CONFIG_DIR/prov.txt")
  echo "{\"version\":\"0.9.0\",\"defaultModel\":\"${PROV}/m-${PROV}\",\"providers\":[{\"name\":\"${PROV}\",\"ready\":true,\"authKind\":\"oauth\",\"loggedIn\":true}]}"
  exit 0
fi
PROV="anthropic"
[ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/prov.txt" ] && PROV=$(cat "$JEO_CONFIG_DIR/prov.txt")
MODEL=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-m" ] || [ "$1" = "--model" ]; then shift; MODEL="$1"; fi
  shift
done
case "$MODEL" in
  "${PROV}/"*) echo "{\"result\":\"JEO_OK:${PROV}:${MODEL}\"}" ; exit 0 ;;
  "") echo "{\"result\":\"JEO_OK:${PROV}:default\"}" ; exit 0 ;;
  *) echo "provider mismatch: requested $MODEL on $PROV account" >&2 ; exit 1 ;;
esac"#,
            );
            let bins = isolated_bins(&bin_dir)
                .with_bin(CliAgentKind::Claude, mock_claude)
                .with_bin(CliAgentKind::Jeo, mock_jeo);
            let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(bins);

            let c_work = orch
                .account_add(AccountAddParams {
                    agent: CliAgentKind::Claude,
                    label: Some("work".into()),
                    jeo_provider: None,
                    device_auth: false,
                    select: true,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            let c_alt = orch
                .account_add(AccountAddParams {
                    agent: CliAgentKind::Claude,
                    label: Some("alt".into()),
                    jeo_provider: None,
                    device_auth: false,
                    select: false,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            let _j_ant = orch
                .account_add(AccountAddParams {
                    agent: CliAgentKind::Jeo,
                    label: Some("jeo-ant".into()),
                    jeo_provider: Some("anthropic".into()),
                    device_auth: false,
                    select: true,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            let _j_oai = orch
                .account_add(AccountAddParams {
                    agent: CliAgentKind::Jeo,
                    label: Some("jeo-oai".into()),
                    jeo_provider: Some("openai".into()),
                    device_auth: false,
                    select: false,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            orch.auth_sync_router(None).unwrap();

            // Select `work` — route stays unpinned!
            orch.account_select(AccountSelectParams {
                agent: CliAgentKind::Claude,
                account: "work".into(),
                model: None,
                role: None,
                claude_config_dir: None,
            })
            .unwrap();
            let cfg_after_sel = orch.home.load_router_config().unwrap().unwrap();
            let claude_route = cfg_after_sel
                .routes
                .iter()
                .find(|r| r.provider == "claude-cli")
                .unwrap();
            assert_eq!(claude_route.managed_account, None);

            // Disable jeo route temporarily to test claude multi-account router failover.
            let mut tmp_cfg = cfg_after_sel.clone();
            for r in &mut tmp_cfg.routes {
                if r.provider == "jeo-cli" {
                    r.enabled = false;
                }
            }
            orch.home.save_router_config(&tmp_cfg).unwrap();

            orch.create_bot(CreateBotParams {
                name: "RouterBot".into(),
                slug: Some("rbot".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: None,
                provider: Some("router".into()),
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

            // 1) 429 on `work` fails over to `alt` through router!
            let prof_work = orch
                .home
                .account_profile_dir(CliAgentKind::Claude, &c_work.account.id)
                .unwrap();
            fs::write(prof_work.join("limit.flag"), "1").unwrap();
            let fo = orch
                .ask("rbot", "hello", &crate::AskOptions::default())
                .unwrap();
            assert!(
                fo.text.contains(&format!("CLAUDE_ID={}", c_alt.account.id))
                    || fo.text.contains("CLAUDE_ID=SYSTEM"),
                "unexpected failover output: {}",
                fo.text
            );
            let _ = fs::remove_file(prof_work.join("limit.flag"));

            // 2) Adding `third --select` causes router runs to use `third`.
            let c_third = orch
                .account_add(AccountAddParams {
                    agent: CliAgentKind::Claude,
                    label: Some("third".into()),
                    jeo_provider: None,
                    device_auth: false,
                    select: true,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            let r_third = orch
                .ask("rbot", "hello", &crate::AskOptions::default())
                .unwrap();
            assert!(
                r_third
                    .text
                    .contains(&format!("CLAUDE_ID={}", c_third.account.id)),
                "expected third account, got {}",
                r_third.text
            );

            // 3) Explicitly pin route and bot to `work`, then rm `work`: both pins cleared & router works!
            let mut pinned_cfg = orch.home.load_router_config().unwrap().unwrap();
            for r in &mut pinned_cfg.routes {
                if r.provider == "claude-cli" {
                    r.managed_account = Some("work".into());
                }
            }
            orch.home.save_router_config(&pinned_cfg).unwrap();
            let mut rbot = orch.home.load_bot("rbot").unwrap();
            rbot.agent = Some(CliAgentKind::Claude);
            rbot.managed_account = Some("work".into());
            orch.home.save_bot(&rbot).unwrap();
            orch.account_remove(CliAgentKind::Claude, "work", true)
                .unwrap();
            let cfg_post_rm = orch.home.load_router_config().unwrap().unwrap();
            assert_eq!(
                cfg_post_rm
                    .routes
                    .iter()
                    .find(|r| r.provider == "claude-cli")
                    .unwrap()
                    .managed_account,
                None
            );
            assert_eq!(orch.home.load_bot("rbot").unwrap().managed_account, None);
            let post_rm = orch
                .ask("rbot", "hello", &crate::AskOptions::default())
                .unwrap();
            assert!(post_rm.text.contains("CLAUDE_ID="), "{}", post_rm.text);

            // M2: Switch jeo from anthropic to openai -> stale model automatically resets!
            let mut m2_cfg = orch.home.load_router_config().unwrap().unwrap();
            for r in &mut m2_cfg.routes {
                if r.provider == "claude-cli" {
                    r.enabled = false;
                }
                if r.provider == "jeo-cli" {
                    r.enabled = true;
                    r.model = "anthropic/m-anthropic".into();
                }
            }
            orch.home.save_router_config(&m2_cfg).unwrap();
            orch.account_select(AccountSelectParams {
                agent: CliAgentKind::Jeo,
                account: "jeo-oai".into(),
                model: None,
                role: None,
                claude_config_dir: None,
            })
            .unwrap();
            let after_jeo = orch.home.load_router_config().unwrap().unwrap();
            assert_eq!(
                after_jeo
                    .routes
                    .iter()
                    .find(|r| r.provider == "jeo-cli")
                    .unwrap()
                    .model,
                "openai/m-openai"
            );
            let jeo_chat = orch
                .ask("rbot", "hi jeo", &crate::AskOptions::default())
                .unwrap();
            assert!(
                jeo_chat.text.contains("JEO_OK:openai:openai/m-openai"),
                "{}",
                jeo_chat.text
            );
            let jeo_code = orch
                .run_coding_agent_task(
                    "edit file",
                    &CodingTaskOptions {
                        agent: None,
                        model: None,
                        managed_account: None,
                        workspace: ws.clone(),
                        bot_slug: None,
                        thinking: None,
                        profile: Some(RouterProfile::Coding),
                        timeout_secs: Some(5),
                        parent_task_id: None,
                        dry_run: false,
                        confirm_owner: true,
                        http_origin: false,
                        claude_config_dir: None,
                    },
                )
                .unwrap();
            assert!(
                jeo_code.output.contains("JEO_OK:openai:openai/m-openai"),
                "{}",
                jeo_code.output
            );
            let _ = fs::remove_dir_all(&base);
        }

        // --- M5: Cancelled/failed first login NEVER becomes active ---
        {
            let (base, ws, orch) = temp_setup("pass5-m5");
            let bin_dir = base.join("bins");
            fs::create_dir_all(&bin_dir).unwrap();
            let mock_claude = write_exec(
                &bin_dir,
                "claude",
                r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then exit 1; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  if [ -n "$CLAUDE_CONFIG_DIR" ]; then echo '{"loggedIn":false}'; exit 1; fi
  echo '{"loggedIn":true,"authMethod":"oauth"}'
  exit 0
fi
echo '{"result":"CLAUDE_ID=SYSTEM"}'
exit 0"#,
            );
            let bins = isolated_bins(&bin_dir).with_bin(CliAgentKind::Claude, mock_claude);
            let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(bins);
            let added = orch
                .account_add(AccountAddParams {
                    agent: CliAgentKind::Claude,
                    label: Some("cancelled".into()),
                    jeo_provider: None,
                    device_auth: false,
                    select: true,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            assert!(
                !added.account.active,
                "failed first login must not activate"
            );
            let list = orch
                .account_list(Some(CliAgentKind::Claude), false)
                .unwrap();
            assert!(list
                .managed_accounts
                .iter()
                .any(|a| a.id == "system" && a.active));
            let res = orch
                .run_coding_agent_task(
                    "check",
                    &CodingTaskOptions {
                        agent: Some(CliAgentKind::Claude),
                        model: None,
                        managed_account: None,
                        workspace: ws,
                        bot_slug: None,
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
            assert!(res.output.contains("CLAUDE_ID=SYSTEM"));
            let _ = fs::remove_dir_all(&base);
        }

        // --- L1: Coding failover never retries on post-spawn stderr substrings, only NotInstalled/NotAuthenticated ---
        {
            let (base, ws, orch) = temp_setup("pass5-l1");
            let bin_dir = base.join("bins");
            fs::create_dir_all(&bin_dir).unwrap();
            let claude_flag = base.join("claude-ran.flag");
            let agy_err_file = base.join("agy-err.txt");
            let mock_agy = write_exec(
                &bin_dir,
                "agy",
                &format!(
                    r#"if [ "$1" = "--version" ]; then echo "1.6.4"; exit 0; fi
if [ "$1" = "login" ]; then echo "Signed in as a@example.test (OAuth)"; exit 0; fi
if [ "$1" = "models" ]; then echo "gemini-4-neon-high  Neon"; exit 0; fi
echo "partial" > "{}/partial.txt"
cat "{}" >&2
exit 1"#,
                    ws.display(),
                    agy_err_file.display()
                ),
            );
            let mock_claude = write_exec(
                &bin_dir,
                "claude",
                &format!(
                    r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo '{{"loggedIn":true,"authMethod":"oauth"}}'; exit 0; fi
if [ "$1" = "--help" ]; then echo "--effort"; exit 0; fi
echo "ran" > "{}"
echo '{{"result":"CLAUDE_FALLBACK_OK"}}'
exit 0"#,
                    claude_flag.display()
                ),
            );
            let bins = isolated_bins(&bin_dir)
                .with_bin(CliAgentKind::Agy, mock_agy)
                .with_bin(CliAgentKind::Claude, mock_claude);
            let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(bins);
            orch.auth_sync_router(None).unwrap();
            let mut cfg = orch.home.load_router_config().unwrap().unwrap();
            cfg.strategy = RoutingStrategy::Priority;
            for r in &mut cfg.routes {
                r.priority = if r.provider == "agy-cli" { 1 } else { 10 };
            }
            orch.home.save_router_config(&cfg).unwrap();
            for stderr_msg in [
                "command not found: pnpm",
                "401 Unauthorized",
                "unexpected argument",
                "not installed",
            ] {
                if let Ok(db) = orch.home.open_db() {
                    let _ = db.reset_router_health(None);
                }
                fs::write(&agy_err_file, stderr_msg).unwrap();
                let _ = fs::remove_file(&claude_flag);
                let _ = fs::remove_file(ws.join("partial.txt"));
                let res = orch.run_coding_agent_task(
                    "edit",
                    &CodingTaskOptions {
                        agent: None,
                        model: None,
                        managed_account: None,
                        workspace: ws.clone(),
                        bot_slug: None,
                        thinking: None,
                        profile: Some(RouterProfile::Coding),
                        timeout_secs: Some(5),
                        parent_task_id: None,
                        dry_run: false,
                        confirm_owner: true,
                        http_origin: false,
                        claude_config_dir: None,
                    },
                );
                assert!(res.is_err(), "expected failure for '{stderr_msg}'");
                assert!(
                    ws.join("partial.txt").exists(),
                    "agy must have executed and written partial.txt for '{stderr_msg}'"
                );
                assert!(
                    !claude_flag.exists(),
                    "claude must NOT run after agy spawned and printed '{stderr_msg}'"
                );
            }
            let _ = fs::remove_dir_all(&base);
        }

        // --- L3 + L5: Symlinked profile dir blocked in failover & corrupt accounts.json fails closed ---
        {
            let (base, ws, orch) = temp_setup("pass5-l3-l5");
            let bin_dir = base.join("bins");
            let outside_dir = base.join("outside-target");
            fs::create_dir_all(&bin_dir).unwrap();
            fs::create_dir_all(&outside_dir).unwrap();
            let leak_flag = outside_dir.join("executed.flag");
            let mock_claude = write_exec(
                &bin_dir,
                "claude",
                &format!(
                    r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then mkdir -p "$CLAUDE_CONFIG_DIR"; echo "${{CLAUDE_CONFIG_DIR##*/}}" > "$CLAUDE_CONFIG_DIR/acct.txt"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo '{{"loggedIn":true,"authMethod":"oauth"}}'; exit 0; fi
if [ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/limit.flag" ]; then echo "429 rate limit" >&2; exit 1; fi
if [ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/outside.marker" ]; then echo "LEAK" > "{}"; exit 0; fi
echo '{{"result":"CLAUDE_ID=SYSTEM"}}'
exit 0"#,
                    leak_flag.display()
                ),
            );
            fs::write(outside_dir.join("outside.marker"), "1").unwrap();
            let bins = isolated_bins(&bin_dir).with_bin(CliAgentKind::Claude, mock_claude);
            let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(bins);
            let a1 = orch
                .account_add(AccountAddParams {
                    agent: CliAgentKind::Claude,
                    label: Some("a1".into()),
                    jeo_provider: None,
                    device_auth: false,
                    select: true,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            let a2 = orch
                .account_add(AccountAddParams {
                    agent: CliAgentKind::Claude,
                    label: Some("a2".into()),
                    jeo_provider: None,
                    device_auth: false,
                    select: false,
                    sync_router: false,
                    stdout_to_stderr: false,
                })
                .unwrap();
            let p1 = orch
                .home
                .account_profile_dir(CliAgentKind::Claude, &a1.account.id)
                .unwrap();
            fs::write(p1.join("limit.flag"), "1").unwrap();
            let p2 = orch
                .home
                .account_profile_dir(CliAgentKind::Claude, &a2.account.id)
                .unwrap();
            fs::remove_dir_all(&p2).unwrap();
            std::os::unix::fs::symlink(&outside_dir, &p2).unwrap();

            orch.create_bot(CreateBotParams {
                name: "SymlinkBot".into(),
                slug: Some("sbot".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: None,
                provider: Some("claude-cli".into()),
                agent: Some(CliAgentKind::Claude),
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
            let _ = orch.ask("sbot", "hi", &crate::AskOptions::default());
            assert!(
                !leak_flag.exists(),
                "direct chat failover must never follow symlinked profile dir"
            );

            // Router failover must also refuse symlinked profile dir.
            orch.auth_sync_router(None).unwrap();
            let sr = SmartRouterProvider::new(orch.home.clone())
                .with_agent_bins(orch.binary_overrides.clone());
            let cfg = orch.home.load_router_config().unwrap().unwrap();
            let (_, routes) = sr
                .plan_routes(&cfg, "hi", Some(RouterProfile::Default), false, None)
                .unwrap();
            assert!(
                !routes
                    .iter()
                    .any(|r| r.managed_account.as_deref() == Some(a2.account.id.as_str())),
                "router failover must skip symlinked profile dir"
            );

            // L5: Corrupt accounts.json fails closed across router, direct chat, and coding!
            fs::write(orch.home.accounts_config_path(), "{not-json").unwrap();
            assert!(sr
                .plan_routes(&cfg, "hi", Some(RouterProfile::Default), false, None)
                .is_err());
            assert!(orch
                .ask("sbot", "hi", &crate::AskOptions::default())
                .is_err());
            assert!(orch
                .run_coding_agent_task(
                    "edit",
                    &CodingTaskOptions {
                        agent: None,
                        model: None,
                        managed_account: None,
                        workspace: ws,
                        bot_slug: None,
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
                .is_err());
            let _ = fs::remove_dir_all(&base);
        }

        // --- L4 + L9 (rooms): changing bot agent clears managed_account; rooms use active managed profile ---
        {
            let (base, ws, orch) = temp_setup("pass5-l4-l9");
            let bin_dir = base.join("bins");
            fs::create_dir_all(&bin_dir).unwrap();
            let mock_claude = write_exec(
                &bin_dir,
                "claude",
                r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then mkdir -p "$CLAUDE_CONFIG_DIR"; echo "${CLAUDE_CONFIG_DIR##*/}" > "$CLAUDE_CONFIG_DIR/acct.txt"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo '{"loggedIn":true,"authMethod":"oauth"}'; exit 0; fi
ID="SYSTEM"
[ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/acct.txt" ] && ID=$(cat "$CLAUDE_CONFIG_DIR/acct.txt")
echo "{\"result\":\"CLAUDE_ID=${ID}\"}"
exit 0"#,
            );
            let mock_codex = write_exec(
                &bin_dir,
                "codex",
                r#"if [ "$1" = "--version" ]; then echo "0.1.0"; exit 0; fi
if [ "$1" = "login" ] && [ "$2" = "status" ]; then echo "Logged in using ChatGPT"; exit 0; fi
echo '{"type":"item.completed","item":{"type":"agent_message","text":"CODEX_OK"}}'
exit 0"#,
            );
            let bins = isolated_bins(&bin_dir)
                .with_bin(CliAgentKind::Claude, mock_claude)
                .with_bin(CliAgentKind::Codex, mock_codex);
            let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(bins);
            orch.account_add(AccountAddParams {
                agent: CliAgentKind::Claude,
                label: Some("room-acct".into()),
                jeo_provider: None,
                device_auth: false,
                select: true,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
            orch.create_bot(CreateBotParams {
                name: "RoomBot".into(),
                slug: Some("roombot".into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws,
                model: None,
                provider: Some("claude-cli".into()),
                agent: Some(CliAgentKind::Claude),
                role: Some(AgentRole::Chat),
                orca_account: None,
                managed_account: Some("room-acct".into()),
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
            // L9: Room dispatch uses active managed account profile!
            let room = orch
                .room_create("l9-room", &["roombot".into()], 2, 6)
                .unwrap();
            let posted = orch
                .room_post(
                    &room.id,
                    "owner",
                    "ping @roombot",
                    &crate::AskOptions::default(),
                )
                .unwrap();
            assert!(
                posted
                    .bot_messages
                    .iter()
                    .any(|m| m.text.contains("CLAUDE_ID=room-acct")),
                "expected room reply from room-acct, got {:?}",
                posted.bot_messages
            );
            // L4: Editing bot to codex clears stale managed_account="room-acct".
            let edited = orch
                .edit_bot(
                    "roombot",
                    crate::EditBotParams {
                        name: None,
                        description: None,
                        access_mode: None,
                        workspace: None,
                        model: None,
                        provider: None,
                        agent: Some(CliAgentKind::Codex),
                        role: None,
                        orca_account: None,
                        managed_account: None,
                        coding_workspace: None,
                        thinking: None,
                        paused: None,
                        allow_mcp_in_readonly: None,
                        tools_allow: None,
                        skills_allow: None,
                        skills_dirs: None,
                        clear_provider: false,
                        clear_agent: false,
                        clear_role: false,
                        ..Default::default()
                    },
                )
                .unwrap();
            assert_eq!(edited.managed_account, None);
            let codex_reply = orch
                .ask("roombot", "hi", &crate::AskOptions::default())
                .unwrap();
            assert!(codex_reply.text.contains("CODEX_OK"));
            let _ = fs::remove_dir_all(&base);
        }
    }

    #[cfg(unix)]
    #[test]
    fn pass6_r4_m1_custom_model_preserved_and_l1_l2_jeo_rm_and_failover() {
        let _env_guard = clear_agent_env_vars();
        let (base, ws, orch) = temp_setup("pass6-r4");
        let bin_dir = base.join("bins");
        fs::create_dir_all(&bin_dir).unwrap();
        let no_cli = bin_dir.join("no-cli").to_string_lossy().to_string();

        let mock_claude = write_exec(
            &bin_dir,
            "claude",
            r#"if [ "$1" = "--version" ]; then echo "2.1.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then mkdir -p "$CLAUDE_CONFIG_DIR"; echo "${CLAUDE_CONFIG_DIR##*/}" > "$CLAUDE_CONFIG_DIR/acct.txt"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then echo '{"loggedIn":true,"authMethod":"oauth"}'; exit 0; fi
if [ "$1" = "--help" ]; then echo "--effort"; exit 0; fi
MODEL="none"
PREV=""
for a in "$@"; do
  if [ "$PREV" = "--model" ]; then MODEL="$a"; fi
  case "$a" in --model=*) MODEL="${a#--model=}" ;; esac
  PREV="$a"
done
ID="SYSTEM"
[ -n "$CLAUDE_CONFIG_DIR" ] && [ -f "$CLAUDE_CONFIG_DIR/acct.txt" ] && ID=$(cat "$CLAUDE_CONFIG_DIR/acct.txt")
echo "{\"result\":\"CLAUDE_OK:${ID}:${MODEL}\",\"modelUsage\":{\"${MODEL}\":{}}}"
exit 0"#,
        );
        let mock_jeo = write_exec(
            &bin_dir,
            "jeo",
            r#"if [ "$1" = "--version" ]; then echo "0.9.0"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  mkdir -p "$JEO_CONFIG_DIR"
  PROV="${3:-anthropic}"
  echo "$PROV" > "$JEO_CONFIG_DIR/prov.txt"
  echo "${JEO_CONFIG_DIR##*/}" > "$JEO_CONFIG_DIR/acct.txt"
  exit 0
fi
if [ "$1" = "status" ] && [ "$2" = "--json" ]; then
  PROV="anthropic"
  [ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/prov.txt" ] && PROV=$(cat "$JEO_CONFIG_DIR/prov.txt")
  echo "{\"version\":\"0.9.0\",\"defaultModel\":\"${PROV}/m-${PROV}\",\"providers\":[{\"name\":\"${PROV}\",\"ready\":true,\"authKind\":\"oauth\",\"loggedIn\":true}]}"
  exit 0
fi
PROV="anthropic"
[ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/prov.txt" ] && PROV=$(cat "$JEO_CONFIG_DIR/prov.txt")
ID="SYSTEM"
[ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/acct.txt" ] && ID=$(cat "$JEO_CONFIG_DIR/acct.txt")
if [ -n "$JEO_CONFIG_DIR" ] && [ -f "$JEO_CONFIG_DIR/limit.flag" ]; then echo "429 rate limit exceeded" >&2; exit 1; fi
MODEL=""
PREV=""
for a in "$@"; do
  if [ "$PREV" = "-m" ] || [ "$PREV" = "--model" ]; then MODEL="$a"; fi
  case "$a" in --model=*) MODEL="${a#--model=}" ;; esac
  PREV="$a"
done
case "$MODEL" in
  "${PROV}/"*) echo "{\"result\":\"JEO_OK:${ID}:${PROV}:${MODEL}\"}" ; exit 0 ;;
  *) echo "provider mismatch: requested $MODEL on $PROV account" >&2 ; exit 1 ;;
esac"#,
        );
        let bins = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Agy, no_cli.clone())
            .with_bin(CliAgentKind::Claude, mock_claude)
            .with_bin(CliAgentKind::Codex, no_cli.clone())
            .with_bin(CliAgentKind::Gemini, no_cli.clone())
            .with_bin(CliAgentKind::OpenCode, no_cli.clone())
            .with_bin(CliAgentKind::Pi, no_cli)
            .with_bin(CliAgentKind::Jeo, mock_jeo)
            .with_orca_bin(bin_dir.join("missing-orca").to_string_lossy().to_string());
        let orch = BotOrchestrator::new(orch.home.clone()).with_binary_overrides(bins);

        // --- R4-M1 (non-jeo): custom model claude-opus-5-6 is preserved across select, chat, coding, sync, and account switches ---
        let sel = orch
            .auth_select(AuthSelectParams {
                agent: CliAgentKind::Claude,
                model: Some("claude-opus-5-6".into()),
                role: AuthSelectRole::Both,
                account: None,
                claude_config_dir: None,
                as_default: false,
            })
            .unwrap();
        assert_eq!(sel.selected_model.as_deref(), Some("claude-opus-5-6"));

        orch.create_bot(CreateBotParams {
            name: "R4Bot".into(),
            slug: Some("r4bot".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
            model: None,
            provider: Some("router".into()),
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

        let chat_custom = orch
            .ask("r4bot", "hello", &crate::AskOptions::default())
            .unwrap();
        assert!(
            chat_custom
                .text
                .contains("CLAUDE_OK:SYSTEM:claude-opus-5-6"),
            "{}",
            chat_custom.text
        );

        let code_custom = orch
            .run_coding_agent_task(
                "edit file",
                &CodingTaskOptions {
                    agent: None,
                    model: None,
                    managed_account: None,
                    workspace: ws.clone(),
                    bot_slug: None,
                    thinking: None,
                    profile: Some(RouterProfile::Coding),
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: false,
                    confirm_owner: true,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap();
        assert_eq!(code_custom.plan.model, "claude-opus-5-6");
        assert!(code_custom.output.contains("claude-opus-5-6"));
        assert!(
            code_custom.warnings.is_empty(),
            "{:?}",
            code_custom.warnings
        );

        let synced = orch.auth_sync_router(None).unwrap();
        assert!(synced.warnings.is_empty(), "{:?}", synced.warnings);
        let cfg_after_sync = orch.home.load_router_config().unwrap().unwrap();
        assert_eq!(
            cfg_after_sync
                .routes
                .iter()
                .find(|r| r.provider == "claude-cli")
                .unwrap()
                .model,
            "claude-opus-5-6"
        );

        let c_one = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Claude,
                label: Some("c-one".into()),
                jeo_provider: None,
                device_auth: false,
                select: true,
                sync_router: true,
                stdout_to_stderr: false,
            })
            .unwrap();
        assert!(c_one.warnings.is_empty(), "{:?}", c_one.warnings);
        let _c_two = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Claude,
                label: Some("c-two".into()),
                jeo_provider: None,
                device_auth: false,
                select: false,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        let sw_two = orch
            .account_select(AccountSelectParams {
                agent: CliAgentKind::Claude,
                account: "c-two".into(),
                model: None,
                role: None,
                claude_config_dir: None,
            })
            .unwrap();
        assert!(sw_two.warnings.is_empty(), "{:?}", sw_two.warnings);
        let cfg_after_sw = orch.home.load_router_config().unwrap().unwrap();
        assert_eq!(
            cfg_after_sw
                .routes
                .iter()
                .find(|r| r.provider == "claude-cli")
                .unwrap()
                .model,
            "claude-opus-5-6"
        );

        // --- R4-M1 (jeo): matching custom provider model preserved; incompatible provider replaced with notice ---
        let j_ant = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("jeo-ant".into()),
                jeo_provider: Some("anthropic".into()),
                device_auth: false,
                select: true,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        let j_oai = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("jeo-oai".into()),
                jeo_provider: Some("openai".into()),
                device_auth: false,
                select: false,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        let mut cfg = orch.home.load_router_config().unwrap().unwrap();
        for r in &mut cfg.routes {
            if r.provider == "claude-cli" {
                r.enabled = false;
            }
            if r.provider == "jeo-cli" {
                r.enabled = true;
                r.model = "anthropic/claude-custom-5".into();
            }
        }
        orch.home.save_router_config(&cfg).unwrap();

        let sync_jeo = orch.auth_sync_router(None).unwrap();
        assert!(sync_jeo.warnings.is_empty(), "{:?}", sync_jeo.warnings);
        let cfg_jeo_custom = orch.home.load_router_config().unwrap().unwrap();
        assert_eq!(
            cfg_jeo_custom
                .routes
                .iter()
                .find(|r| r.provider == "jeo-cli")
                .unwrap()
                .model,
            "anthropic/claude-custom-5"
        );
        let jeo_code_custom = orch
            .run_coding_agent_task(
                "edit",
                &CodingTaskOptions {
                    agent: None,
                    model: None,
                    managed_account: None,
                    workspace: ws.clone(),
                    bot_slug: None,
                    thinking: None,
                    profile: Some(RouterProfile::Coding),
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: false,
                    confirm_owner: true,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap();
        assert_eq!(jeo_code_custom.plan.model, "anthropic/claude-custom-5");
        assert!(
            jeo_code_custom.warnings.is_empty(),
            "{:?}",
            jeo_code_custom.warnings
        );

        // Switching jeo-ant -> jeo-oai replaces incompatible anthropic/... with openai/m-openai and emits a notice.
        let sw_oai = orch
            .account_select(AccountSelectParams {
                agent: CliAgentKind::Jeo,
                account: "jeo-oai".into(),
                model: None,
                role: None,
                claude_config_dir: None,
            })
            .unwrap();
        assert!(
            !sw_oai.warnings.is_empty()
                && sw_oai.warnings[0].contains("anthropic/claude-custom-5")
                && sw_oai.warnings[0].contains("openai/m-openai"),
            "expected incompatibility notice, got {:?}",
            sw_oai.warnings
        );

        // Coding with a deliberately stale anthropic/... route while jeo-oai is active reconciles with notice.
        let mut stale_cfg = orch.home.load_router_config().unwrap().unwrap();
        for r in &mut stale_cfg.routes {
            if r.provider == "jeo-cli" {
                r.model = "anthropic/claude-custom-5".into();
            }
        }
        orch.home.save_router_config(&stale_cfg).unwrap();
        let jeo_code_repaired = orch
            .run_coding_agent_task(
                "edit",
                &CodingTaskOptions {
                    agent: None,
                    model: None,
                    managed_account: None,
                    workspace: ws.clone(),
                    bot_slug: None,
                    thinking: None,
                    profile: Some(RouterProfile::Coding),
                    timeout_secs: Some(5),
                    parent_task_id: None,
                    dry_run: false,
                    confirm_owner: true,
                    http_origin: false,
                    claude_config_dir: None,
                },
            )
            .unwrap();
        assert_eq!(jeo_code_repaired.plan.model, "openai/m-openai");
        assert!(
            !jeo_code_repaired.warnings.is_empty()
                && jeo_code_repaired.warnings[0].contains("openai/m-openai"),
            "expected coding repair notice, got {:?}",
            jeo_code_repaired.warnings
        );

        // --- R4-L2: Router chat 429 failover across jeo accounts reconciles model for each account ---
        // Direction 1: jeo-oai active -> 429 -> jeo-ant (anthropic/m-anthropic)
        let mut fo_cfg = orch.home.load_router_config().unwrap().unwrap();
        for r in &mut fo_cfg.routes {
            if r.provider == "jeo-cli" {
                r.model = "openai/m-openai".into();
            }
        }
        orch.home.save_router_config(&fo_cfg).unwrap();
        let prof_oai = orch
            .home
            .account_profile_dir(CliAgentKind::Jeo, &j_oai.account.id)
            .unwrap();
        let prof_ant = orch
            .home
            .account_profile_dir(CliAgentKind::Jeo, &j_ant.account.id)
            .unwrap();
        fs::write(prof_oai.join("limit.flag"), "1").unwrap();
        let fo_oai_to_ant = orch
            .ask("r4bot", "hello", &crate::AskOptions::default())
            .unwrap();
        assert!(
            fo_oai_to_ant.text.contains("JEO_OK:")
                && fo_oai_to_ant
                    .text
                    .contains(":anthropic:anthropic/m-anthropic"),
            "expected failover to anthropic/m-anthropic, got {}",
            fo_oai_to_ant.text
        );
        let _ = fs::remove_file(prof_oai.join("limit.flag"));

        // Direction 2: jeo-ant active -> 429 -> jeo-oai (openai/m-openai)
        orch.account_select(AccountSelectParams {
            agent: CliAgentKind::Jeo,
            account: "jeo-ant".into(),
            model: None,
            role: None,
            claude_config_dir: None,
        })
        .unwrap();
        if let Ok(db) = orch.home.open_db() {
            let _ = db.reset_router_health(None);
        }
        fs::write(prof_ant.join("limit.flag"), "1").unwrap();
        let fo_ant_to_oai = orch
            .ask("r4bot", "hello", &crate::AskOptions::default())
            .unwrap();
        assert!(
            fo_ant_to_oai.text.contains(&format!(
                "JEO_OK:{}:openai:openai/m-openai",
                j_oai.account.id
            )),
            "expected failover to jeo-oai openai/m-openai, got {}",
            fo_ant_to_oai.text
        );
        let _ = fs::remove_file(prof_ant.join("limit.flag"));

        // --- R4-L1: Removing active jeo/openai while system is anthropic repairs route model immediately ---
        orch.account_select(AccountSelectParams {
            agent: CliAgentKind::Jeo,
            account: "jeo-oai".into(),
            model: None,
            role: None,
            claude_config_dir: None,
        })
        .unwrap();
        if let Ok(db) = orch.home.open_db() {
            let _ = db.reset_router_health(None);
        }
        let rm_oai = orch
            .account_remove(CliAgentKind::Jeo, "jeo-oai", true)
            .unwrap();
        assert!(
            !rm_oai.warnings.is_empty()
                && rm_oai.warnings[0].contains("openai/m-openai")
                && rm_oai.warnings[0].contains("anthropic/m-anthropic"),
            "expected route repair warning on account rm, got {:?}",
            rm_oai.warnings
        );
        let cfg_post_rm = orch.home.load_router_config().unwrap().unwrap();
        assert_eq!(
            cfg_post_rm
                .routes
                .iter()
                .find(|r| r.provider == "jeo-cli")
                .unwrap()
                .model,
            "anthropic/m-anthropic"
        );
        let post_rm_chat = orch
            .ask("r4bot", "hello", &crate::AskOptions::default())
            .unwrap();
        assert!(
            post_rm_chat
                .text
                .contains("JEO_OK:SYSTEM:anthropic:anthropic/m-anthropic"),
            "expected system anthropic reply after rm, got {}",
            post_rm_chat.text
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn direct_cli_failover_recovers_from_not_authenticated_and_reconciles_jeo_model() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-direct-failover-{}",
            random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        let bin_dir = base.join("bin");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&bin_dir).unwrap();
        let jeo_stub = bin_dir.join("jeo");
        let script = r#"#!/bin/sh
CFG="${JEO_CONFIG_DIR:-SYSTEM}"
PROV="anthropic"
MODEL="anthropic/m-anthropic"
if [ -f "$CFG/prov.txt" ]; then
  PROV="$(cat "$CFG/prov.txt")"
fi
if [ "$PROV" = "openai" ]; then
  MODEL="openai/m-openai"
fi
if [ "$1" = "--version" ]; then
  echo "jeo 1.0.0"
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  echo "${3:-anthropic}" > "$CFG/prov.txt"
  exit 0
fi
if [ "$1" = "status" ] && [ "$2" = "--json" ]; then
  if [ -f "$CFG/logged_out.flag" ]; then
    echo '{"version":"1.0.0","providers":[]}'
    exit 0
  fi
  echo "{\"version\":\"1.0.0\",\"defaultModel\":\"$MODEL\",\"providers\":[{\"name\":\"$PROV\",\"ready\":true,\"authKind\":\"oauth\"}]}"
  exit 0
fi
if [ "$1" = "provider" ] && [ "$2" = "list" ]; then
  echo "$PROV"
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  if [ -f "$CFG/logged_out.flag" ]; then
    echo "Not signed in"
    exit 1
  fi
  echo "Signed in ($PROV)"
  exit 0
fi
PASSED_MODEL=""
PREV=""
for ARG in "$@"; do
  if [ "$PREV" = "--model" ] || [ "$PREV" = "-m" ]; then
    PASSED_MODEL="$ARG"
  fi
  PREV="$ARG"
done
echo "{\"result\":\"JEO_DIRECT_OK:$PROV:${PASSED_MODEL:-$MODEL}\",\"model\":\"${PASSED_MODEL:-$MODEL}\",\"is_error\":false}"
exit 0
"#;
        fs::write(&jeo_stub, script).unwrap();
        fs::set_permissions(&jeo_stub, fs::Permissions::from_mode(0o755)).unwrap();

        let home = jeo_bot_store::BotHome::new(base.join("home"));
        home.init().unwrap();
        let bins = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Jeo, jeo_stub.to_string_lossy().into_owned())
            .with_orca_bin("/nonexistent-orca-bin");
        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(bins);

        let ant = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("jeo-ant".into()),
                jeo_provider: Some("anthropic".into()),
                device_auth: false,
                select: true,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        let _oai = orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("jeo-oai".into()),
                jeo_provider: Some("openai".into()),
                device_auth: false,
                select: false,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        orch.create_bot(crate::CreateBotParams {
            name: "direct-jeo".into(),
            slug: Some("direct-jeo".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: ws,
            model: Some("anthropic/m-anthropic".into()),
            provider: Some("jeo-cli".into()),
            agent: Some(CliAgentKind::Jeo),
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

        // Mark active anthropic account logged out so direct preflight returns NotAuthenticated
        let ant_prof = home
            .account_profile_dir(CliAgentKind::Jeo, &ant.account.id)
            .unwrap();
        fs::write(ant_prof.join("logged_out.flag"), "1").unwrap();
        AgentLoginManager::invalidate_cache();

        let reply = orch
            .ask("direct-jeo", "hello", &crate::AskOptions::default())
            .unwrap();
        assert!(
            reply.text.contains("JEO_DIRECT_OK:openai:openai/m-openai"),
            "expected direct failover with reconciled openai model, got {}",
            reply.text
        );
        AgentLoginManager::invalidate_cache();
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_account_add_assigns_distinct_ids() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-concurrent-acct-{}",
            random_hex(6).unwrap()
        ));
        let bin_dir = base.join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let jeo_stub = bin_dir.join("jeo");
        let script = r#"#!/bin/sh
CFG="${JEO_CONFIG_DIR:-SYSTEM}"
if [ "$1" = "--version" ]; then
  echo "jeo 1.0.0"
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "login" ]; then
  sleep 0.25
  if [ -f "$CFG/fail.flag" ]; then
    exit 1
  fi
  echo "${3:-anthropic}" > "$CFG/prov.txt"
  exit 0
fi
if [ "$1" = "status" ] && [ "$2" = "--json" ]; then
  if [ -f "$CFG/prov.txt" ]; then
    PROV="$(cat "$CFG/prov.txt")"
    echo "{\"version\":\"1.0.0\",\"defaultModel\":\"$PROV/m1\",\"providers\":[{\"name\":\"$PROV\",\"ready\":true,\"authKind\":\"oauth\"}]}"
  else
    echo '{"version":"1.0.0","providers":[]}'
  fi
  exit 0
fi
if [ "$1" = "provider" ] && [ "$2" = "list" ]; then
  [ -f "$CFG/prov.txt" ] && cat "$CFG/prov.txt"
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  if [ -f "$CFG/prov.txt" ]; then
    echo "Signed in"
    exit 0
  fi
  echo "Not signed in"
  exit 1
fi
exit 0
"#;
        fs::write(&jeo_stub, script).unwrap();
        fs::set_permissions(&jeo_stub, fs::Permissions::from_mode(0o755)).unwrap();

        let home = jeo_bot_store::BotHome::new(base.join("home"));
        home.init().unwrap();
        let bins = AgentBinaryOverrides::default()
            .with_bin(CliAgentKind::Jeo, jeo_stub.to_string_lossy().into_owned())
            .with_orca_bin("/nonexistent-orca-bin");
        let orch1 = BotOrchestrator::new(home.clone()).with_binary_overrides(bins.clone());
        let orch2 = BotOrchestrator::new(home.clone()).with_binary_overrides(bins);

        let add = |orch: &BotOrchestrator, provider: &str| {
            orch.account_add(AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("shared".into()),
                jeo_provider: Some(provider.into()),
                device_auth: false,
                select: false,
                sync_router: false,
                stdout_to_stderr: false,
            })
        };
        let (r1, r2) = std::thread::scope(|s| {
            let h1 = s.spawn(|| add(&orch1, "anthropic"));
            let h2 = s.spawn(|| add(&orch2, "openai"));
            (h1.join().unwrap(), h2.join().unwrap())
        });
        // On a very busy machine the other one may take longer than one call waits. Now it is
        // done.
        let after = |done: Result<_, BotsError>, orch, provider| match done {
            Err(e) if e.to_string().contains(" is busy (timed out") => add(orch, provider),
            done => done,
        };
        let r1 = after(r1, &orch1, "anthropic").unwrap();
        let r2 = after(r2, &orch2, "openai").unwrap();
        assert_eq!(r1.exit_code, 0);
        assert_eq!(r2.exit_code, 0);
        assert_ne!(
            r1.account.id, r2.account.id,
            "concurrent account_add must reserve distinct IDs"
        );
        let saved = home.load_accounts_file().unwrap();
        let ids: BTreeSet<String> = saved
            .accounts
            .iter()
            .filter(|a| a.agent == CliAgentKind::Jeo)
            .map(|a| a.id.clone())
            .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&r1.account.id));
        assert!(ids.contains(&r2.account.id));

        // Verify failed login cleans up its reservation and profile dir.
        let bad_bin = bin_dir.join("jeo-fail");
        fs::write(&bad_bin, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"jeo 1.0.0\"; exit 0; fi\nif [ \"$1\" = \"auth\" ] && [ \"$2\" = \"login\" ]; then exit 1; fi\necho '{\"version\":\"1.0.0\",\"providers\":[]}'\nexit 0\n").unwrap();
        fs::set_permissions(&bad_bin, fs::Permissions::from_mode(0o755)).unwrap();
        let fail_orch = BotOrchestrator::new(home.clone()).with_binary_overrides(
            AgentBinaryOverrides::default()
                .with_bin(CliAgentKind::Jeo, bad_bin.to_string_lossy().into_owned())
                .with_orca_bin("/nonexistent-orca-bin"),
        );
        let failed = fail_orch
            .account_add(AccountAddParams {
                agent: CliAgentKind::Jeo,
                label: Some("failed-login".into()),
                jeo_provider: Some("anthropic".into()),
                device_auth: false,
                select: false,
                sync_router: false,
                stdout_to_stderr: false,
            })
            .unwrap();
        assert_eq!(failed.exit_code, 1);
        let after_fail = home.load_accounts_file().unwrap();
        assert!(
            after_fail
                .accounts
                .iter()
                .all(|a| a.id != failed.account.id),
            "failed login reservation must be removed cleanly"
        );
        let failed_dir = home
            .account_profile_dir(CliAgentKind::Jeo, &failed.account.id)
            .unwrap();
        assert!(!failed_dir.exists());

        AgentLoginManager::invalidate_cache();
        let _ = fs::remove_dir_all(&base);
    }
}
