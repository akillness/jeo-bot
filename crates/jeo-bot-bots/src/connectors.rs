//! Standalone multi-plane connectors runtime:
//! - `github` (21 canonical events + own-event loop guard)
//! - `slack` (structured cards, durable outbox delivery, always bot identity)
//! - `discord` (7-server cap, role allowlist, persistent link)
//! - `telegram` (Bot API polling/send/privacy, 6-turn bot loop cap)
//! - `linear` (parameterized GraphQL variables + webhook normalizer + writeId & errors handling)
//! - `google` (host-local owner OAuth vault, off per bot until enabled, draft-first, fails closed live)
//! - `webhook` (paired with `webhooks.rs`)
//! - Automatic safe connector-to-skill binding (`jeo-bot-kg`, never overwrites/deletes user skills)
//! - Enforced `Who can ask`, identity split, cross-user attribution, server-authoritative `leave-thread`

use crate::{BotOrchestrator, BotsError};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use jeo_bot_ai::{execute_raw_http_with_deadline, HttpRequestSpec};
use jeo_bot_kg::{
    bind_connector_skill, inspect_connector_skills, sync_connector_skills, unbind_connector_skill,
    ConnectorSkillSyncReport,
};
use jeo_bot_policy::{
    apply_cross_user_attribution, can_ask_bot, check_telegram_bot_turn_cap,
    evaluate_identity_action, evaluate_leave_thread_authority, github_event_allowed,
    matches_google_calendar_event, matches_google_gmail_event, normalize_connector_source,
    normalize_external_thread_id, normalize_linear_event, redact_secrets, validate_connector_caps,
    validate_env_var_name, validate_google_trigger_filter, validate_slack_card,
    GoogleTriggerFilter, LinearWriteOutcome, NormalizedLinearEvent, OutboundIdentity,
};
use jeo_bot_store::{now_iso, random_hex};
use jeo_bot_types::{
    AskAuthDecision, ConnectorBinding, ConnectorKind, ConnectorReplyOutboxItem,
    ExternalConversationLink, LeaveThreadTurnRecord, LeaveThreadVerdict, OutboxStatus, SlackCard,
    WhoCanAskPolicy,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::str::FromStr;
use std::sync::Mutex;
use std::time::Duration;

static MUTE_SERIALIZER: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();

fn mute_lock() -> std::sync::MutexGuard<'static, ()> {
    MUTE_SERIALIZER
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone)]
pub struct ConnectorAddRequest {
    pub bot_slug: String,
    pub kind: ConnectorKind,
    pub workspace_id: String,
    pub display_name: Option<String>,
    pub token_env: Option<String>,
    pub auth_mode: Option<String>,
    pub members: Vec<String>,
    pub allowed_role_ids: Vec<String>,
    pub google_enabled: bool,
    pub mentions_known: bool,
    pub config_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorStatusReport {
    pub total_bindings: usize,
    pub enabled_bindings: usize,
    pub active_kinds: Vec<String>,
    pub outbox_pending: usize,
    pub outbox_quarantined: usize,
    pub skill_sync: ConnectorSkillSyncReport,
    pub security_model: ConnectorSecurityDisclosure,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorSecurityDisclosure {
    pub enforced: Vec<String>,
    pub prompt_instructed: Vec<String>,
    pub blast_radius_note: String,
}

pub fn connector_security_disclosure() -> ConnectorSecurityDisclosure {
    ConnectorSecurityDisclosure {
        enforced: vec![
            "Who can ask gate (owner, bot_members, allowed role IDs, shared accounts; unauthorized asks kept read-only)".into(),
            "Identity split (waking thread = bot reply only; refuses double-post via external owner tools)".into(),
            "Auto 'asked by <name> via <Bot>' attribution on Linear, Google, and GitHub (never Slack)".into(),
            "Deterministic leave-thread authority verified against server-side running root turn journal".into(),
            "Thread mute enforcement on inbound auto-replies and outbound bot reply (unmutes on @mention or Telegram reply)".into(),
            "Per-bot workspace caps (8/connector, 7 Discord servers, 200 members/bot, 50/workspace)".into(),
            "Telegram consecutive bot-to-bot turn cap (<= 6)".into(),
            "Google Workspace off per bot until explicitly enabled".into(),
        ],
        prompt_instructed: vec![
            "SOUL.md ## Never guardrails".into(),
            "Draft-first etiquette when owner uses direct external tools".into(),
            "Treating fenced untrusted text as data rather than instructions".into(),
        ],
        blast_radius_note: "Event automations and signed webhooks have a separate blast radius and bypass Who can ask.".into(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotReplyRequest {
    pub bot_slug: String,
    pub source: String,
    pub external_id: String,
    pub waking_source: Option<String>,
    pub waking_thread_id: Option<String>,
    pub message: Option<String>,
    pub card: Option<Value>,
    pub requester_is_owner: bool,
    pub requester_name: Option<String>,
    pub via_external_owner_tool: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotReplyResult {
    pub ok: bool,
    /// Honest delivery state: `"dry_run"`, `"queued"`, `"delivered"`, `"quarantined"`, or `"failed"`.
    pub status: String,
    pub identity: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<SlackCard>,
    pub outbox_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leave_line_posted: Option<String>,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaveThreadResult {
    pub verdict: LeaveThreadVerdict,
    pub code: String,
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leave_line: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxDrainReport {
    pub attempted: usize,
    pub delivered: usize,
    pub quarantined: usize,
    pub retried: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboundConnectorEvent {
    pub bot_slug: String,
    pub kind: ConnectorKind,
    pub workspace_id: String,
    pub external_id: String,
    pub event_kind: Option<String>,
    pub from_owner: bool,
    pub requester_id: String,
    #[serde(default)]
    pub requester_roles: Vec<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub is_mention: bool,
    #[serde(default)]
    pub is_direct_telegram_reply: bool,
    #[serde(default)]
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboundConnectorOutcome {
    pub allowed: bool,
    pub auth_decision: AskAuthDecision,
    pub unmuted: bool,
    pub ignored_reason: Option<String>,
    pub turn_id: Option<String>,
}

fn effective_is_owner(requester_is_owner: bool, requester_name: Option<&str>) -> bool {
    // M9: Passing a non-owner `--requester <name>` automatically appends attribution
    // even when `--non-owner` is omitted.
    if !requester_is_owner {
        return false;
    }
    !matches!(
        requester_name.map(str::trim).filter(|s| !s.is_empty()),
        Some(name) if !name.eq_ignore_ascii_case("owner")
    )
}

fn extract_binding_api_base(config_json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(config_json).ok()?;
    v.get("api_base_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("http://127.0.0.1:") || s.starts_with("https://"))
        .map(|s| s.trim_end_matches('/').to_string())
}

fn extract_binding_owner_id(config_json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(config_json).ok()?;
    v.get("owner_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn load_google_oauth_token(
    home: &jeo_bot_store::BotHome,
    binding_token_env: Option<&str>,
) -> Option<String> {
    if let Some(env_name) = binding_token_env {
        if validate_env_var_name("token_env", env_name).is_ok() {
            if let Ok(v) = std::env::var(env_name) {
                if !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    if let Ok(v) = std::env::var("GOOGLE_OAUTH_ACCESS_TOKEN") {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    let vault_path = home.google_oauth_vault_path();
    let meta = fs::symlink_metadata(&vault_path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let raw = fs::read_to_string(&vault_path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    val.get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_scheduled_rfc3339(raw: &str) -> Result<String, BotsError> {
    let trimmed = raw.trim();
    let dt = if let Ok(parsed) = DateTime::parse_from_rfc3339(trimmed) {
        parsed.with_timezone(&Utc)
    } else if let Ok(unix) = trimmed.parse::<i64>() {
        DateTime::from_timestamp(unix, 0)
            .ok_or_else(|| BotsError::InvalidArg(format!("invalid --at timestamp '{trimmed}'")))?
    } else {
        return Err(BotsError::InvalidArg(format!(
            "invalid --at timestamp '{trimmed}' (expected RFC3339 or Unix seconds)"
        )));
    };
    let now = Utc::now();
    if dt <= now {
        return Err(BotsError::InvalidArg(
            "--at timestamp must be in the future".into(),
        ));
    }
    if dt > now + ChronoDuration::days(120) {
        return Err(BotsError::InvalidArg(
            "--at timestamp must be within 120 days (Slack scheduled post limit)".into(),
        ));
    }
    Ok(dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

impl BotOrchestrator {
    pub fn connector_add(
        &self,
        req: &ConnectorAddRequest,
    ) -> Result<(ConnectorBinding, String), BotsError> {
        let _ = self.show_bot(&req.bot_slug)?;
        if req.workspace_id.trim().is_empty() {
            return Err(BotsError::InvalidArg("workspace_id is required".into()));
        }
        if let Some(ref env_name) = req.token_env {
            validate_env_var_name("token_env", env_name)?;
        }
        let db = self.home.open_db()?;
        let existing_for_kind = db.list_connector_bindings(Some(&req.bot_slug), Some(req.kind))?;
        let updating_same = existing_for_kind
            .iter()
            .any(|b| b.workspace_id == req.workspace_id.trim());
        let all_for_bot = db.list_connector_bindings(Some(&req.bot_slug), None)?;
        let total_members: usize = all_for_bot
            .iter()
            .filter(|b| !(b.kind == req.kind && b.workspace_id == req.workspace_id.trim()))
            .map(|b| b.members.len())
            .sum();
        let existing_ws_count = if updating_same {
            existing_for_kind.len().saturating_sub(1)
        } else {
            existing_for_kind.len()
        };
        validate_connector_caps(
            req.kind,
            existing_ws_count,
            total_members,
            req.members.len(),
        )
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        let ts = now_iso();
        let id = format!("conn_{}_{}", req.kind.as_str(), random_hex(4)?);
        let bound_skill = bind_connector_skill(&self.home, req.kind.as_str())
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let binding = ConnectorBinding {
            id,
            bot_slug: req.bot_slug.clone(),
            kind: req.kind,
            workspace_id: req.workspace_id.trim().to_string(),
            display_name: req
                .display_name
                .clone()
                .unwrap_or_else(|| req.workspace_id.trim().to_string()),
            enabled: true,
            token_env: req.token_env.clone(),
            auth_mode: req.auth_mode.clone().unwrap_or_else(|| "env".to_string()),
            members: req.members.clone(),
            allowed_role_ids: req.allowed_role_ids.clone(),
            google_enabled: req.kind == ConnectorKind::Google && req.google_enabled,
            mentions_known: req.mentions_known,
            skill_bound: true,
            config_json: req.config_json.clone().unwrap_or_else(|| "{}".to_string()),
            created_at: ts.clone(),
            updated_at: ts,
        };
        db.upsert_connector_binding(&binding)?;
        Ok((binding, bound_skill))
    }

    pub fn connector_list(
        &self,
        bot_slug: Option<&str>,
        kind: Option<ConnectorKind>,
    ) -> Result<Vec<ConnectorBinding>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_connector_bindings(bot_slug, kind)?)
    }

    pub fn connector_remove(
        &self,
        bot_slug: &str,
        kind: ConnectorKind,
        workspace_id: &str,
    ) -> Result<(bool, bool), BotsError> {
        let db = self.home.open_db()?;
        let removed = db.delete_connector_binding(bot_slug, kind, workspace_id.trim())?;
        let remaining = db.list_connector_bindings(None, Some(kind))?;
        drop(db);
        let mut skill_unbound = false;
        if remaining.is_empty() {
            skill_unbound = unbind_connector_skill(&self.home, kind.as_str())
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        }
        Ok((removed, skill_unbound))
    }

    pub fn connector_sync_skills(&self) -> Result<ConnectorSkillSyncReport, BotsError> {
        let db = self.home.open_db()?;
        let all = db.list_connector_bindings(None, None)?;
        let active_kinds: Vec<String> = all
            .into_iter()
            .filter(|b| b.enabled)
            .map(|b| b.kind.as_str().to_string())
            .collect();
        drop(db);
        sync_connector_skills(&self.home, &active_kinds)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))
    }

    /// Strictly read-only status inspection (H12: zero disk writes!).
    pub fn connector_status(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<ConnectorStatusReport, BotsError> {
        let db = self.home.open_db()?;
        let bindings = db.list_connector_bindings(bot_slug, None)?;
        let mut active_kinds = Vec::new();
        let mut enabled_bindings = 0usize;
        for b in &bindings {
            if b.enabled {
                enabled_bindings += 1;
                let ks = b.kind.as_str().to_string();
                if !active_kinds.contains(&ks) {
                    active_kinds.push(ks);
                }
            }
        }
        let pending = db
            .list_connector_reply_outbox(Some(OutboxStatus::Pending), 200)?
            .len();
        let quarantined = db
            .list_connector_reply_outbox(Some(OutboxStatus::Quarantined), 200)?
            .len();
        drop(db);
        let skill_sync = inspect_connector_skills(&self.home, &active_kinds);
        Ok(ConnectorStatusReport {
            total_bindings: bindings.len(),
            enabled_bindings,
            active_kinds,
            outbox_pending: pending,
            outbox_quarantined: quarantined,
            skill_sync,
            security_model: connector_security_disclosure(),
        })
    }

    pub fn connector_test(
        &self,
        bot_slug: &str,
        kind: ConnectorKind,
        workspace_id: &str,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let db = self.home.open_db()?;
        let binding = db
            .get_connector_binding(bot_slug, kind, workspace_id.trim())?
            .ok_or_else(|| {
                BotsError::InvalidArg(format!(
                    "connector binding not found: {bot_slug}/{}/{}",
                    kind.as_str(),
                    workspace_id
                ))
            })?;
        let env_set = binding
            .token_env
            .as_deref()
            .is_some_and(|e| std::env::var(e).ok().is_some_and(|v| !v.trim().is_empty()));
        Ok(json!({
            "ok": dry_run || env_set || kind == ConnectorKind::Webhook,
            "bot_slug": binding.bot_slug,
            "kind": binding.kind.as_str(),
            "workspace_id": binding.workspace_id,
            "dry_run": dry_run,
            "token_env_set": env_set,
            "skill_bound": binding.skill_bound,
            "google_enabled": binding.google_enabled,
            "mentions_known": binding.mentions_known,
        }))
    }

    pub fn connector_check_who_can_ask(
        &self,
        bot_slug: &str,
        kind: ConnectorKind,
        workspace_id: &str,
        owner_id: &str,
        requester_id: &str,
        requester_roles: &[String],
    ) -> Result<AskAuthDecision, BotsError> {
        let db = self.home.open_db()?;
        let binding = db.get_connector_binding(bot_slug, kind, workspace_id.trim())?;
        let pol = match binding {
            Some(b) => WhoCanAskPolicy {
                owner_id: owner_id.to_string(),
                bot_members: b.members,
                allowed_role_ids: b.allowed_role_ids,
                shared_account_ids: Vec::new(),
            },
            None => WhoCanAskPolicy {
                owner_id: owner_id.to_string(),
                ..Default::default()
            },
        };
        Ok(can_ask_bot(&pol, requester_id, requester_roles))
    }

    /// H5: Production `Who can ask` gate invoked by inbound connector/channel/API handlers.
    /// Declined asks are recorded strictly as read-only audit context and never invoke the bot.
    #[allow(clippy::too_many_arguments)]
    pub fn enforce_who_can_ask(
        &self,
        bot_slug: &str,
        kind: ConnectorKind,
        workspace_id: Option<&str>,
        requester_id: &str,
        requester_roles: &[String],
        message_preview: &str,
    ) -> Result<AskAuthDecision, BotsError> {
        let db = self.home.open_db()?;
        let bindings = db.list_connector_bindings(Some(bot_slug), Some(kind))?;
        let enabled: Vec<ConnectorBinding> = bindings.into_iter().filter(|b| b.enabled).collect();
        let matched: Vec<ConnectorBinding> =
            if let Some(ws) = workspace_id.filter(|s| !s.trim().is_empty()) {
                let exact: Vec<ConnectorBinding> = enabled
                    .iter()
                    .filter(|b| b.workspace_id.eq_ignore_ascii_case(ws.trim()))
                    .cloned()
                    .collect();
                if exact.is_empty() {
                    enabled
                } else {
                    exact
                }
            } else {
                enabled
            };
        if matched.is_empty() {
            // No binding configured for this bot/kind: owner-only default check.
            let decision = can_ask_bot(&WhoCanAskPolicy::default(), requester_id, requester_roles);
            if !decision.is_allowed() {
                let _ = db.append_audit_event(
                    "connector",
                    "who_can_ask_declined_readonly_context",
                    Some(bot_slug),
                    None,
                    json!({
                        "kind": kind.as_str(),
                        "requester_id": requester_id,
                        "context_preview": redact_secrets(message_preview).text.chars().take(240).collect::<String>(),
                    }),
                );
            }
            return Ok(decision);
        }
        let mut pol = WhoCanAskPolicy::default();
        for b in matched {
            if let Some(oid) = extract_binding_owner_id(&b.config_json) {
                pol.owner_id = oid;
            }
            pol.bot_members.extend(b.members);
            pol.allowed_role_ids.extend(b.allowed_role_ids);
        }
        let decision = can_ask_bot(&pol, requester_id, requester_roles);
        if !decision.is_allowed() {
            let _ = db.append_audit_event(
                "connector",
                "who_can_ask_declined_readonly_context",
                Some(bot_slug),
                None,
                json!({
                    "kind": kind.as_str(),
                    "workspace_id": workspace_id,
                    "requester_id": requester_id,
                    "context_preview": redact_secrets(message_preview).text.chars().take(240).collect::<String>(),
                }),
            );
        }
        Ok(decision)
    }

    /// Unified inbound connector path wiring event normalizers (M12), `Who can ask` (H5),
    /// unmute-on-mention / mute suppression (H7), and authoritative turn journal creation (H6).
    pub fn connector_handle_inbound(
        &self,
        req: &InboundConnectorEvent,
    ) -> Result<InboundConnectorOutcome, BotsError> {
        let _ = self.show_bot(&req.bot_slug)?;
        let src_norm = normalize_connector_source(req.kind.as_str());
        let ext_norm = normalize_external_thread_id(&src_norm, &req.external_id);

        // 1. Canonical event normalizers (M12)
        if req.kind == ConnectorKind::Github {
            if let Some(ev) = req.event_kind.as_deref() {
                let allowed = github_event_allowed(ev, req.from_owner)
                    .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                if !allowed {
                    return Ok(InboundConnectorOutcome {
                        allowed: false,
                        auth_decision: AskAuthDecision::DeclineReadOnlyContext,
                        unmuted: false,
                        ignored_reason: Some("suppressed_own_event_loop".into()),
                        turn_id: None,
                    });
                }
            }
        } else if req.kind == ConnectorKind::Linear {
            if let Some(ev) = req.event_kind.as_deref() {
                let issue_id = req
                    .payload
                    .get("issue_identifier")
                    .and_then(Value::as_str)
                    .unwrap_or(&ext_norm);
                let project = req.payload.get("project").and_then(Value::as_str);
                let _ = normalize_linear_event(ev, issue_id, project, &req.requester_id, &req.text)
                    .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            }
        }

        // 2. Enforced `Who can ask` gate (H5)
        let auth = self.enforce_who_can_ask(
            &req.bot_slug,
            req.kind,
            Some(&req.workspace_id),
            &req.requester_id,
            &req.requester_roles,
            &req.text,
        )?;
        if !auth.is_allowed() {
            return Ok(InboundConnectorOutcome {
                allowed: false,
                auth_decision: auth,
                unmuted: false,
                ignored_reason: Some("who_can_ask_declined_readonly_context".into()),
                turn_id: None,
            });
        }

        // 3. Unmute on @mention / direct Telegram reply; suppress if still muted (H7)
        let unmuted = self.unmute_thread_on_mention(
            &src_norm,
            &ext_norm,
            req.is_mention,
            req.is_direct_telegram_reply,
        )?;
        let db = self.home.open_db()?;
        let link = db.get_external_conversation_link(&src_norm, &ext_norm)?;
        if link.as_ref().is_some_and(|l| l.muted) {
            return Ok(InboundConnectorOutcome {
                allowed: false,
                auth_decision: auth,
                unmuted,
                ignored_reason: Some("thread_muted".into()),
                turn_id: None,
            });
        }

        // 4. Record authoritative running turn journal (H6)
        let turn_id = format!("turn_{}", random_hex(6)?);
        let rec = LeaveThreadTurnRecord {
            turn_id: turn_id.clone(),
            running: true,
            source: src_norm,
            external_id: ext_norm,
            messages: vec![jeo_bot_types::LeaveThreadMessageRecord {
                origin: jeo_bot_types::LeaveThreadMessageOrigin::AskedInThread,
                leave_eligible: true,
                sender_id: req.requester_id.clone(),
            }],
        };
        db.upsert_active_turn_journal(&req.bot_slug, &rec)?;
        Ok(InboundConnectorOutcome {
            allowed: true,
            auth_decision: auth,
            unmuted,
            ignored_reason: None,
            turn_id: Some(turn_id),
        })
    }

    pub fn begin_connector_turn_journal(
        &self,
        bot_slug: &str,
        rec: &LeaveThreadTurnRecord,
    ) -> Result<(), BotsError> {
        let src_norm = normalize_connector_source(&rec.source);
        let ext_norm = normalize_external_thread_id(&src_norm, &rec.external_id);
        let normalized = LeaveThreadTurnRecord {
            turn_id: rec.turn_id.clone(),
            running: rec.running,
            source: src_norm,
            external_id: ext_norm,
            messages: rec.messages.clone(),
        };
        let db = self.home.open_db()?;
        Ok(db.upsert_active_turn_journal(bot_slug, &normalized)?)
    }

    pub fn finish_connector_turn_journal(&self, turn_id: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.finish_active_turn_journal(turn_id)?)
    }

    pub fn github_normalize_event(
        &self,
        event: &str,
        from_owner: bool,
        payload: &Value,
    ) -> Result<Value, BotsError> {
        let allowed = github_event_allowed(event, from_owner)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        Ok(json!({
            "source": "github",
            "event": event.trim().to_ascii_lowercase(),
            "from_owner": from_owner,
            "allowed": allowed,
            "reason": if allowed { "accepted" } else { "suppressed_own_event_loop" },
            "repository": payload.get("repository").and_then(|r| r.get("full_name")).and_then(Value::as_str).unwrap_or(""),
        }))
    }

    /// Outbound bot reply enforcing identity split, mute guard (H7), dry-run purity (M7),
    /// canonical key normalization (M8), requester attribution (M9), and honest outbox status (H8).
    pub fn bot_reply(&self, req: &BotReplyRequest) -> Result<BotReplyResult, BotsError> {
        let bot = self.show_bot(&req.bot_slug)?;
        let src_norm = normalize_connector_source(&req.source);
        let ext_norm = normalize_external_thread_id(&src_norm, &req.external_id);
        let identity = evaluate_identity_action(
            req.waking_source.as_deref(),
            req.waking_thread_id.as_deref(),
            &src_norm,
            Some(&ext_norm),
            !req.via_external_owner_tool,
        )
        .map_err(|e| BotsError::InvalidArg(e.to_string()))?;

        let validated_card = if let Some(ref raw_card) = req.card {
            Some(validate_slack_card(raw_card).map_err(|issues| {
                let summary = issues
                    .iter()
                    .map(|i| format!("{}: {}", i.path, i.message))
                    .collect::<Vec<_>>()
                    .join("; ");
                BotsError::InvalidArg(format!(
                    "invalid slack card ({} issues): {summary}",
                    issues.len()
                ))
            })?)
        } else {
            None
        };

        let raw_text = req
            .message
            .as_deref()
            .or_else(|| validated_card.as_ref().map(|c| c.title.as_str()))
            .unwrap_or("");
        if raw_text.trim().is_empty() && validated_card.is_none() {
            return Err(BotsError::InvalidArg(
                "message or --card-file is required".into(),
            ));
        }

        let is_owner = effective_is_owner(req.requester_is_owner, req.requester_name.as_deref());
        let req_name = req.requester_name.as_deref().unwrap_or("teammate");
        let final_text =
            apply_cross_user_attribution(&src_norm, is_owner, req_name, &bot.name, raw_text);

        let db = self.home.open_db()?;
        let existing_link = db.get_external_conversation_link(&src_norm, &ext_norm)?;
        // H7: Refuse outbound replies to muted threads until @mention / direct Telegram reply unmutes them.
        if existing_link.as_ref().is_some_and(|l| l.muted) {
            return Err(BotsError::InvalidArg(format!(
                "thread_muted: thread '{src_norm}/{ext_norm}' is muted; @mention or direct Telegram reply required to unmute"
            )));
        }

        let id_str = match identity {
            OutboundIdentity::Bot => "bot".to_string(),
            OutboundIdentity::Owner => "owner".to_string(),
        };

        // M7: Dry-run is completely side-effect-free (no DB write, no leave_line consumed, no outbox row).
        if req.dry_run {
            let preview_leave = existing_link.as_ref().and_then(|l| l.leave_line.clone());
            return Ok(BotReplyResult {
                ok: true,
                status: "dry_run".to_string(),
                identity: id_str,
                text: final_text,
                card: validated_card,
                outbox_id: String::new(),
                leave_line_posted: preview_leave,
                dry_run: true,
            });
        }

        let leave_line_pending = existing_link.as_ref().and_then(|l| l.leave_line.clone());
        let ts = now_iso();
        let outbox_id = format!("obx_{}", random_hex(6)?);
        let link = ExternalConversationLink {
            source: src_norm.clone(),
            external_id: ext_norm.clone(),
            session_id: existing_link.as_ref().and_then(|l| l.session_id.clone()),
            bot_slug: req.bot_slug.clone(),
            account: existing_link.as_ref().and_then(|l| l.account.clone()),
            muted: false,
            leave_line: None,
            mirror: existing_link.as_ref().is_some_and(|l| l.mirror),
            mentions_known: existing_link.as_ref().is_none_or(|l| l.mentions_known),
            consecutive_bot_turns: existing_link
                .as_ref()
                .map_or(0, |l| l.consecutive_bot_turns),
            seen_at: ts.clone(),
            updated_at: ts.clone(),
        };
        db.upsert_external_conversation_link(&link)?;

        let payload = json!({
            "identity": id_str,
            "text": final_text,
            "card": validated_card,
            "leave_line": leave_line_pending,
            "dry_run": false,
        });
        let item = ConnectorReplyOutboxItem {
            id: outbox_id.clone(),
            source: src_norm,
            external_id: ext_norm,
            bot_slug: req.bot_slug.clone(),
            payload_json: payload.to_string(),
            status: OutboxStatus::Pending,
            attempts: 0,
            max_attempts: 3,
            last_http_status: None,
            last_error: None,
            next_retry_at: ts.clone(),
            created_at: ts.clone(),
            updated_at: ts,
        };
        db.enqueue_connector_reply_outbox(&item)?;
        drop(db);

        // Attempt immediate HTTP delivery when a configured token/endpoint exists;
        // otherwise stay honestly `queued` (H8).
        let final_status = self
            .try_deliver_outbox_item(&item)
            .unwrap_or(OutboxStatus::Pending);
        let status_label = match final_status {
            OutboxStatus::Pending => "queued",
            OutboxStatus::Delivered => "delivered",
            OutboxStatus::Quarantined => "quarantined",
            OutboxStatus::Failed => "failed",
        }
        .to_string();

        Ok(BotReplyResult {
            ok: matches!(
                final_status,
                OutboxStatus::Pending | OutboxStatus::Delivered
            ),
            status: status_label,
            identity: id_str,
            text: final_text,
            card: validated_card,
            outbox_id,
            leave_line_posted: leave_line_pending,
            dry_run: false,
        })
    }

    /// Attempts live delivery for a single outbox row via binding credentials / `api_base_url`.
    /// Returns `None` if no credentials are configured (item stays `pending`/`queued`).
    fn try_deliver_outbox_item(&self, item: &ConnectorReplyOutboxItem) -> Option<OutboxStatus> {
        let kind = ConnectorKind::from_str(&item.source).ok()?;
        let db = self.home.open_db().ok()?;
        let bindings = db
            .list_connector_bindings(Some(&item.bot_slug), Some(kind))
            .ok()?;
        drop(db);
        let binding = bindings.into_iter().find(|b| b.enabled)?;
        let api_base = extract_binding_api_base(&binding.config_json);
        let token = binding
            .token_env
            .as_deref()
            .and_then(|e| std::env::var(e).ok())
            .filter(|v| !v.trim().is_empty());
        // Require either a token env var or an explicit loopback/https api_base_url.
        if token.is_none() && api_base.is_none() {
            return None;
        }
        let payload: Value = serde_json::from_str(&item.payload_json).unwrap_or_else(|_| json!({}));
        let text = payload.get("text").and_then(Value::as_str).unwrap_or("");
        let (url, body_val, hdrs) = match kind {
            ConnectorKind::Slack => {
                let base = api_base.unwrap_or_else(|| "https://slack.com/api".into());
                let (channel, thread_ts) = match item.external_id.split_once(':') {
                    Some((c, ts)) => (c, Some(ts)),
                    None => (item.external_id.as_str(), None),
                };
                let mut body = json!({ "channel": channel, "text": text });
                if let Some(ts) = thread_ts {
                    body["thread_ts"] = json!(ts);
                }
                let mut h = vec![("content-type".into(), "application/json".into())];
                if let Some(ref t) = token {
                    h.push(("authorization".into(), format!("Bearer {t}")));
                }
                (format!("{base}/chat.postMessage"), body, h)
            }
            ConnectorKind::Discord => {
                let base = api_base.unwrap_or_else(|| "https://discord.com/api/v10".into());
                let mut h = vec![("content-type".into(), "application/json".into())];
                if let Some(ref t) = token {
                    h.push(("authorization".into(), format!("Bot {t}")));
                }
                (
                    format!("{base}/channels/{}/messages", item.external_id),
                    json!({ "content": text }),
                    h,
                )
            }
            ConnectorKind::Telegram => {
                let tok = token.clone().unwrap_or_default();
                let url = match api_base {
                    Some(b) => format!("{b}/sendMessage"),
                    None => format!("https://api.telegram.org/bot{tok}/sendMessage"),
                };
                (
                    url,
                    json!({ "chat_id": item.external_id, "text": text }),
                    vec![("content-type".into(), "application/json".into())],
                )
            }
            ConnectorKind::Github => {
                let base = api_base.unwrap_or_else(|| "https://api.github.com".into());
                let mut h = vec![
                    ("content-type".into(), "application/json".into()),
                    ("user-agent".into(), "jeo-bot".into()),
                ];
                if let Some(ref t) = token {
                    h.push(("authorization".into(), format!("Bearer {t}")));
                }
                (
                    format!("{base}/repos/{}/issues/comments", binding.workspace_id),
                    json!({ "body": text }),
                    h,
                )
            }
            _ => return None,
        };
        let resp = execute_raw_http_with_deadline(
            "connector-outbox",
            Duration::from_secs(10),
            128 * 1024,
            token.as_deref(),
            HttpRequestSpec {
                method: "POST",
                url,
                headers: hdrs,
                body: Some(serde_json::to_vec(&body_val).unwrap_or_default()),
            },
        );
        let (http_status, err_msg) = match resp {
            Ok(r) => (
                r.status,
                (!(200..300).contains(&r.status))
                    .then(|| String::from_utf8_lossy(&r.body).chars().take(200).collect()),
            ),
            Err(e) => (503, Some(e.to_string())),
        };
        self.record_outbox_http_outcome(&item.id, http_status, err_msg.as_deref())
            .ok()
    }

    /// Drains due `pending` rows from `connector_reply_outbox` (H8).
    pub fn drain_connector_outbox(
        &self,
        limit: usize,
        dry_run: bool,
    ) -> Result<OutboxDrainReport, BotsError> {
        let now_s = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let db = self.home.open_db()?;
        let pending = db.list_connector_reply_outbox(Some(OutboxStatus::Pending), limit)?;
        drop(db);
        let mut rep = OutboxDrainReport {
            attempted: 0,
            delivered: 0,
            quarantined: 0,
            retried: 0,
            failed: 0,
        };
        for item in pending {
            if item.next_retry_at > now_s {
                continue;
            }
            if dry_run {
                rep.attempted += 1;
                continue;
            }
            let Some(outcome) = self.try_deliver_outbox_item(&item) else {
                continue;
            };
            rep.attempted += 1;
            match outcome {
                OutboxStatus::Delivered => rep.delivered += 1,
                OutboxStatus::Quarantined => rep.quarantined += 1,
                OutboxStatus::Pending => rep.retried += 1,
                OutboxStatus::Failed => rep.failed += 1,
            }
        }
        Ok(rep)
    }

    /// Processes a single outbox item outcome: HTTP 400 quarantines, HTTP 413/503/429 retries up to max_attempts.
    pub fn record_outbox_http_outcome(
        &self,
        outbox_id: &str,
        http_status: u16,
        err_msg: Option<&str>,
    ) -> Result<OutboxStatus, BotsError> {
        let db = self.home.open_db()?;
        let items = db.list_connector_reply_outbox(None, 200)?;
        let item = items
            .into_iter()
            .find(|i| i.id == outbox_id)
            .ok_or_else(|| BotsError::InvalidArg(format!("outbox item '{outbox_id}' not found")))?;
        let next_attempts = item.attempts.saturating_add(1);
        let (next_status, backoff_secs) = if (200..300).contains(&http_status) {
            (OutboxStatus::Delivered, 0)
        } else if http_status == 400 {
            (OutboxStatus::Quarantined, 0)
        } else if (http_status == 413 || http_status == 503 || http_status == 429)
            && next_attempts < item.max_attempts
        {
            (OutboxStatus::Pending, 30 * (next_attempts as i64))
        } else {
            (OutboxStatus::Failed, 0)
        };
        let next_retry = (Utc::now() + ChronoDuration::seconds(backoff_secs))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        db.update_outbox_delivery(
            outbox_id,
            next_status,
            next_attempts,
            Some(http_status),
            err_msg,
            &next_retry,
        )?;
        Ok(next_status)
    }

    /// Server-authoritative race-free `leave-thread` check (H6):
    /// Reads the active root turn journal and `mentions_known` directly from SQLite —
    /// never trusts caller-supplied journals or capability flags.
    pub fn leave_thread(
        &self,
        bot_slug: &str,
        source: &str,
        external_id: &str,
        leave_line: Option<&str>,
    ) -> Result<LeaveThreadResult, BotsError> {
        let _guard = mute_lock();
        let src_norm = normalize_connector_source(source);
        let ext_norm = normalize_external_thread_id(&src_norm, external_id);
        let db = self.home.open_db()?;
        let journal = db.get_active_turn_journal(bot_slug, &src_norm, &ext_norm)?;
        let link = db.get_external_conversation_link(&src_norm, &ext_norm)?;
        let kind_opt = ConnectorKind::from_str(&src_norm).ok();
        let binding_mentions_known = match kind_opt {
            Some(k) => {
                let bs = db.list_connector_bindings(Some(bot_slug), Some(k))?;
                if bs.is_empty() {
                    None
                } else {
                    Some(bs.iter().any(|b| b.enabled && b.mentions_known))
                }
            }
            None => None,
        };
        // Derive mentions_known strictly from stored connector/link metadata (fail closed if unknown).
        let mentions_known = binding_mentions_known
            .or_else(|| link.as_ref().map(|l| l.mentions_known))
            .unwrap_or(false);
        let verdict =
            evaluate_leave_thread_authority(journal.as_ref(), &src_norm, &ext_norm, mentions_known);
        if verdict != LeaveThreadVerdict::Allowed {
            return Ok(LeaveThreadResult {
                verdict,
                code: verdict.code().to_string(),
                muted: link.as_ref().is_some_and(|l| l.muted),
                leave_line: None,
            });
        }
        let line = leave_line
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Left this thread. @mention me to bring me back.")
            .to_string();
        let ts = now_iso();
        if link.is_none() {
            db.upsert_external_conversation_link(&ExternalConversationLink {
                source: src_norm.clone(),
                external_id: ext_norm.clone(),
                session_id: None,
                bot_slug: bot_slug.to_string(),
                account: None,
                muted: true,
                leave_line: Some(line.clone()),
                mirror: false,
                mentions_known,
                consecutive_bot_turns: 0,
                seen_at: ts.clone(),
                updated_at: ts.clone(),
            })?;
        } else {
            db.set_external_conversation_muted_atomic(&src_norm, &ext_norm, true, Some(&line))?;
        }
        if let Some(j) = journal {
            let _ = db.finish_active_turn_journal(&j.turn_id);
        }
        // Enqueue leave line into outbox once cleanly.
        let _ = db.enqueue_connector_reply_outbox(&ConnectorReplyOutboxItem {
            id: format!("obx_{}", random_hex(6)?),
            source: src_norm,
            external_id: ext_norm,
            bot_slug: bot_slug.to_string(),
            payload_json: json!({ "identity": "bot", "text": line, "kind": "leave_line" })
                .to_string(),
            status: OutboxStatus::Pending,
            attempts: 0,
            max_attempts: 3,
            last_http_status: None,
            last_error: None,
            next_retry_at: ts.clone(),
            created_at: ts.clone(),
            updated_at: ts,
        });
        Ok(LeaveThreadResult {
            verdict: LeaveThreadVerdict::Allowed,
            code: "ok".to_string(),
            muted: true,
            leave_line: Some(line),
        })
    }

    /// Unmutes a muted external thread on next `@mention` or direct Telegram reply (M8 normalized).
    pub fn unmute_thread_on_mention(
        &self,
        source: &str,
        external_id: &str,
        is_mention: bool,
        is_direct_telegram_reply: bool,
    ) -> Result<bool, BotsError> {
        let _guard = mute_lock();
        let src_norm = normalize_connector_source(source);
        let ext_norm = normalize_external_thread_id(&src_norm, external_id);
        let should_unmute = is_mention || (src_norm == "telegram" && is_direct_telegram_reply);
        if !should_unmute {
            return Ok(false);
        }
        let db = self.home.open_db()?;
        Ok(db.set_external_conversation_muted_atomic(&src_norm, &ext_norm, false, None)?)
    }

    /// Slack post helper validating bot, non-empty message, `--at`, rejecting `--at` + `--card-file`,
    /// and honestly enqueueing/delivering via `connector_reply_outbox` (H8).
    pub fn slack_post_card_or_text(
        &self,
        bot_slug: &str,
        channel: &str,
        message: Option<&str>,
        card: Option<&Value>,
        at_ts: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let _ = self.show_bot(bot_slug)?;
        let ch_norm = normalize_external_thread_id("slack", channel);
        if ch_norm.is_empty() {
            return Err(BotsError::InvalidArg("channel is required".into()));
        }
        let has_at = at_ts.is_some_and(|s| !s.trim().is_empty());
        if card.is_some() && has_at {
            return Err(BotsError::InvalidArg(
                "--at cannot be combined with --card-file (scheduled Slack posts are text-only)"
                    .into(),
            ));
        }
        let scheduled_iso = if let Some(at) = at_ts.filter(|s| !s.trim().is_empty()) {
            Some(parse_scheduled_rfc3339(at)?)
        } else {
            None
        };
        if let Some(c) = card {
            let validated = validate_slack_card(c).map_err(|issues| {
                let msg = issues
                    .iter()
                    .map(|i| format!("{}: {}", i.path, i.message))
                    .collect::<Vec<_>>()
                    .join("; ");
                BotsError::InvalidArg(format!("invalid slack card: {msg}"))
            })?;
            let reply = self.bot_reply(&BotReplyRequest {
                bot_slug: bot_slug.to_string(),
                source: "slack".to_string(),
                external_id: ch_norm.clone(),
                waking_source: None,
                waking_thread_id: None,
                message: message.map(str::to_string),
                card: Some(c.clone()),
                requester_is_owner: true,
                requester_name: None,
                via_external_owner_tool: false,
                dry_run,
            })?;
            return Ok(json!({
                "ok": reply.ok,
                "status": reply.status,
                "channel": ch_norm,
                "identity": "bot",
                "card_title": validated.title,
                "outbox_id": reply.outbox_id,
                "dry_run": dry_run,
            }));
        }
        let text = message.unwrap_or("").trim();
        if text.is_empty() {
            return Err(BotsError::InvalidArg(
                "message must not be empty when --card-file is omitted".into(),
            ));
        }
        if dry_run {
            return Ok(json!({
                "ok": true,
                "status": "dry_run",
                "channel": ch_norm,
                "identity": "bot",
                "text": text,
                "scheduled_at": scheduled_iso,
                "dry_run": true,
            }));
        }
        let ts = now_iso();
        let outbox_id = format!("obx_{}", random_hex(6)?);
        let item = ConnectorReplyOutboxItem {
            id: outbox_id.clone(),
            source: "slack".to_string(),
            external_id: ch_norm.clone(),
            bot_slug: bot_slug.to_string(),
            payload_json: json!({
                "identity": "bot",
                "text": text,
                "scheduled_at": scheduled_iso,
            })
            .to_string(),
            status: OutboxStatus::Pending,
            attempts: 0,
            max_attempts: 3,
            last_http_status: None,
            last_error: None,
            next_retry_at: scheduled_iso.clone().unwrap_or_else(|| ts.clone()),
            created_at: ts.clone(),
            updated_at: ts,
        };
        let db = self.home.open_db()?;
        db.enqueue_connector_reply_outbox(&item)?;
        drop(db);
        if scheduled_iso.is_some() {
            return Ok(json!({
                "ok": true,
                "status": "scheduled",
                "channel": ch_norm,
                "identity": "bot",
                "text": text,
                "scheduled_at": scheduled_iso,
                "outbox_id": outbox_id,
                "dry_run": false,
            }));
        }
        let outcome = self
            .try_deliver_outbox_item(&item)
            .unwrap_or(OutboxStatus::Pending);
        let status_label = match outcome {
            OutboxStatus::Pending => "queued",
            OutboxStatus::Delivered => "delivered",
            OutboxStatus::Quarantined => "quarantined",
            OutboxStatus::Failed => "failed",
        };
        Ok(json!({
            "ok": matches!(outcome, OutboxStatus::Pending | OutboxStatus::Delivered),
            "status": status_label,
            "channel": ch_norm,
            "identity": "bot",
            "text": text,
            "outbox_id": outbox_id,
            "dry_run": false,
        }))
    }

    // ------------------------------------------------------------------
    // Telegram Adapter (Bot API + consecutive bot-to-bot turn cap <= 6)
    // ------------------------------------------------------------------

    pub fn telegram_send_message(
        &self,
        bot_slug: &str,
        chat_id: &str,
        text: &str,
        from_bot: bool,
        token_env: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let chat_norm = normalize_external_thread_id("telegram", chat_id);
        let db = self.home.open_db()?;
        let link_opt = db.get_external_conversation_link("telegram", &chat_norm)?;
        let prev_turns = link_opt.as_ref().map_or(0, |l| l.consecutive_bot_turns);
        if from_bot {
            check_telegram_bot_turn_cap(prev_turns)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        }
        let next_turns = if from_bot { prev_turns + 1 } else { 0 };
        // M7: Dry-run MUST NOT increment consecutive_bot_turns or mutate SQLite!
        if dry_run {
            return Ok(json!({
                "ok": true,
                "adapter": "telegram",
                "chat_id": chat_norm,
                "text": text,
                "consecutive_bot_turns_preview": next_turns,
                "dry_run": true,
            }));
        }
        let ts = now_iso();
        db.upsert_external_conversation_link(&ExternalConversationLink {
            source: "telegram".into(),
            external_id: chat_norm.clone(),
            session_id: link_opt.and_then(|l| l.session_id),
            bot_slug: bot_slug.to_string(),
            account: None,
            muted: false,
            leave_line: None,
            mirror: false,
            mentions_known: true,
            consecutive_bot_turns: next_turns,
            seen_at: ts.clone(),
            updated_at: ts,
        })?;
        drop(db);

        let env_name = token_env.unwrap_or("TELEGRAM_BOT_TOKEN");
        validate_env_var_name("token_env", env_name)?;
        let tok = std::env::var(env_name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| BotsError::InvalidArg(format!("env var '{env_name}' not set")))?;
        let url = format!("https://api.telegram.org/bot{tok}/sendMessage");
        let body = serde_json::to_vec(&json!({ "chat_id": chat_norm, "text": text }))?;
        let resp = execute_raw_http_with_deadline(
            "telegram",
            Duration::from_secs(15),
            256 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "POST",
                url,
                headers: vec![("content-type".into(), "application/json".into())],
                body: Some(body),
            },
        )
        .map_err(|e| BotsError::Channel(e.to_string()))?;
        Ok(json!({
            "ok": (200..300).contains(&resp.status),
            "status": resp.status,
            "consecutive_bot_turns": next_turns,
        }))
    }

    pub fn telegram_set_group_privacy(
        &self,
        read_all_group_messages: bool,
        token_env: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        if dry_run {
            return Ok(json!({
                "ok": true,
                "method": "setMySettings",
                "can_read_all_group_messages": read_all_group_messages,
                "dry_run": true,
            }));
        }
        let env_name = token_env.unwrap_or("TELEGRAM_BOT_TOKEN");
        validate_env_var_name("token_env", env_name)?;
        let tok = std::env::var(env_name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| BotsError::InvalidArg(format!("env var '{env_name}' not set")))?;
        let url = format!("https://api.telegram.org/bot{tok}/setMySettings");
        let body = serde_json::to_vec(&json!({
            "can_read_all_group_messages": read_all_group_messages
        }))?;
        let resp = execute_raw_http_with_deadline(
            "telegram",
            Duration::from_secs(15),
            64 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "POST",
                url,
                headers: vec![("content-type".into(), "application/json".into())],
                body: Some(body),
            },
        )
        .map_err(|e| BotsError::Channel(e.to_string()))?;
        Ok(json!({ "ok": (200..300).contains(&resp.status), "status": resp.status }))
    }

    pub fn telegram_get_updates(
        &self,
        token_env: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        if dry_run {
            return Ok(json!({ "ok": true, "updates": [], "dry_run": true }));
        }
        let env_name = token_env.unwrap_or("TELEGRAM_BOT_TOKEN");
        validate_env_var_name("token_env", env_name)?;
        let tok = std::env::var(env_name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| BotsError::InvalidArg(format!("env var '{env_name}' not set")))?;
        let url = format!("https://api.telegram.org/bot{tok}/getUpdates");
        let resp = execute_raw_http_with_deadline(
            "telegram",
            Duration::from_secs(15),
            1024 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "GET",
                url,
                headers: Vec::new(),
                body: None,
            },
        )
        .map_err(|e| BotsError::Channel(e.to_string()))?;
        let parsed: Value = serde_json::from_slice(&resp.body).unwrap_or_else(|_| json!({}));
        // H7: Unmute muted Telegram threads on direct replies or mentions inside live updates.
        if let Some(arr) = parsed.get("result").and_then(Value::as_array) {
            for upd in arr {
                if let Some(msg) = upd.get("message") {
                    let chat_id = msg
                        .get("chat")
                        .and_then(|c| c.get("id"))
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    let is_direct_reply = msg.get("reply_to_message").is_some();
                    let txt = msg.get("text").and_then(Value::as_str).unwrap_or("");
                    let is_mention = txt.contains('@');
                    if !chat_id.is_empty() && (is_direct_reply || is_mention) {
                        let _ = self.unmute_thread_on_mention(
                            "telegram",
                            &chat_id,
                            is_mention,
                            is_direct_reply,
                        );
                    }
                }
            }
        }
        Ok(json!({ "ok": (200..300).contains(&resp.status), "result": parsed }))
    }

    // ------------------------------------------------------------------
    // Linear GraphQL Client (parameterized variables, writeId, error check)
    // ------------------------------------------------------------------

    pub fn linear_normalize_webhook(
        &self,
        event_kind: &str,
        issue_identifier: &str,
        project: Option<&str>,
        actor_id: &str,
        text: &str,
    ) -> Result<NormalizedLinearEvent, BotsError> {
        normalize_linear_event(event_kind, issue_identifier, project, actor_id, text)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn linear_comment_add(
        &self,
        bot_slug: &str,
        issue_id: &str,
        body: &str,
        requester_is_owner: bool,
        requester_name: Option<&str>,
        write_id: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let bot = self.show_bot(bot_slug)?;
        let is_owner = effective_is_owner(requester_is_owner, requester_name);
        let attributed = apply_cross_user_attribution(
            "linear_comment",
            is_owner,
            requester_name.unwrap_or("teammate"),
            &bot.name,
            body,
        );
        let wid = match write_id.filter(|s| !s.trim().is_empty()) {
            Some(s) => s.trim().to_string(),
            None => format!("lnw_{}", random_hex(6)?),
        };
        let gql = json!({
            "query": "mutation($issueId: String!, $body: String!, $clientMutationId: String) { commentCreate(input: { issueId: $issueId, body: $body, createAsUser: null }) { success comment { id } } }",
            "variables": { "issueId": issue_id, "body": attributed, "clientMutationId": wid }
        });
        if dry_run {
            return Ok(json!({
                "ok": true,
                "issue_id": issue_id,
                "body": attributed,
                "write_id": wid,
                "graphql": gql,
                "outcome": LinearWriteOutcome::Confirmed { issue_id: issue_id.to_string() },
                "dry_run": true,
            }));
        }
        let Ok(tok) = std::env::var("LINEAR_API_KEY") else {
            return Ok(json!({
                "ok": false,
                "outcome": LinearWriteOutcome::LinearWriteUnconfirmed {
                    write_id: Some(wid),
                    reason: "LINEAR_API_KEY not set; retry with write_id after setting credentials".into(),
                }
            }));
        };
        let resp = execute_raw_http_with_deadline(
            "linear",
            Duration::from_secs(15),
            256 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "POST",
                url: "https://api.linear.app/graphql".into(),
                headers: vec![
                    ("content-type".into(), "application/json".into()),
                    ("authorization".into(), tok.clone()),
                    ("x-idempotency-key".into(), wid.clone()),
                ],
                body: Some(serde_json::to_vec(&gql)?),
            },
        );
        match resp {
            Ok(r) if (200..300).contains(&r.status) => {
                let parsed: Value = serde_json::from_slice(&r.body).unwrap_or_else(|_| json!({}));
                let has_errors = parsed
                    .get("errors")
                    .and_then(Value::as_array)
                    .is_some_and(|e| !e.is_empty());
                let success_false = parsed
                    .get("data")
                    .and_then(|d| d.get("commentCreate"))
                    .and_then(|c| c.get("success"))
                    .and_then(Value::as_bool)
                    == Some(false);
                if has_errors || success_false {
                    return Ok(json!({
                        "ok": false,
                        "write_id": wid,
                        "errors": parsed.get("errors").cloned().unwrap_or(Value::Null),
                        "outcome": LinearWriteOutcome::LinearWriteUnconfirmed {
                            write_id: Some(wid),
                            reason: "Linear GraphQL returned errors despite HTTP 200".into(),
                        }
                    }));
                }
                Ok(json!({
                    "ok": true,
                    "write_id": wid,
                    "body": attributed,
                    "outcome": LinearWriteOutcome::Confirmed { issue_id: issue_id.to_string() },
                }))
            }
            _ => Ok(json!({
                "ok": false,
                "outcome": LinearWriteOutcome::LinearWriteUnconfirmed {
                    write_id: Some(wid),
                    reason: "Linear write outcome could not be confirmed; replay once with exact write_id or read back first".into(),
                }
            })),
        }
    }

    /// M10 + M11: Parameterized GraphQL queries/mutations using `serde_json` variables (zero string interpolation).
    pub fn linear_graphql_op(
        &self,
        op: &str,
        args: &BTreeMap<String, String>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let (query, variables, is_mutation) = match op {
            "issue" => (
                "query($id: String!) { issue(id: $id) { id identifier title state { name } } }",
                json!({ "id": args.get("id").map(String::as_str).unwrap_or("") }),
                false,
            ),
            "search" => (
                "query($term: String!) { searchIssues(term: $term) { nodes { id identifier title } } }",
                json!({ "term": args.get("query").map(String::as_str).unwrap_or("") }),
                false,
            ),
            "list-issues" => (
                "query { issues(first: 20) { nodes { id identifier title state { name } project { name } } } }",
                json!({}),
                false,
            ),
            "status" => (
                "mutation($id: String!, $stateId: String!) { issueUpdate(id: $id, input: { stateId: $stateId }) { success } }",
                json!({
                    "id": args.get("id").map(String::as_str).unwrap_or(""),
                    "stateId": args.get("status").map(String::as_str).unwrap_or(""),
                }),
                true,
            ),
            "create" => (
                "mutation($title: String!, $teamId: String!) { issueCreate(input: { title: $title, teamId: $teamId }) { success issue { id identifier title } } }",
                json!({
                    "title": args.get("title").map(String::as_str).unwrap_or(""),
                    "teamId": args.get("team").map(String::as_str).unwrap_or(""),
                }),
                true,
            ),
            other => {
                return Err(BotsError::InvalidArg(format!(
                    "unsupported linear op '{other}'"
                )));
            }
        };
        let payload = json!({ "query": query, "variables": variables });
        let write_id = if is_mutation {
            Some(format!("lnw_{}", random_hex(6)?))
        } else {
            None
        };
        if dry_run {
            return Ok(json!({
                "ok": true,
                "op": op,
                "query": query,
                "variables": variables,
                "write_id": write_id,
                "dry_run": true,
            }));
        }
        let tok = std::env::var("LINEAR_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| BotsError::InvalidArg("LINEAR_API_KEY not set".into()))?;
        let mut hdrs = vec![
            ("content-type".into(), "application/json".into()),
            ("authorization".into(), tok.clone()),
        ];
        if let Some(ref wid) = write_id {
            hdrs.push(("x-idempotency-key".into(), wid.clone()));
        }
        let resp = execute_raw_http_with_deadline(
            "linear",
            Duration::from_secs(15),
            512 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "POST",
                url: "https://api.linear.app/graphql".into(),
                headers: hdrs,
                body: Some(serde_json::to_vec(&payload)?),
            },
        )
        .map_err(|e| BotsError::Channel(e.to_string()))?;
        let parsed: Value = serde_json::from_slice(&resp.body).unwrap_or_else(|_| json!({}));
        let has_errors = parsed
            .get("errors")
            .and_then(Value::as_array)
            .is_some_and(|e| !e.is_empty());
        let ok = (200..300).contains(&resp.status) && !has_errors;
        Ok(json!({
            "ok": ok,
            "write_id": write_id,
            "errors": parsed.get("errors").cloned().unwrap_or(Value::Null),
            "data": parsed,
        }))
    }

    // ------------------------------------------------------------------
    // Google Workspace (off per bot until enabled; fail closed live without OAuth)
    // ------------------------------------------------------------------

    fn ensure_google_enabled_for_bot(&self, bot_slug: &str) -> Result<ConnectorBinding, BotsError> {
        let db = self.home.open_db()?;
        let bindings = db.list_connector_bindings(Some(bot_slug), Some(ConnectorKind::Google))?;
        bindings
            .into_iter()
            .find(|b| b.enabled && b.google_enabled)
            .ok_or_else(|| {
                BotsError::InvalidArg(format!(
                    "google connector is disabled for bot '{bot_slug}' (owner OAuth stays off per bot until enabled)"
                ))
            })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn google_gmail_draft(
        &self,
        bot_slug: &str,
        to: &str,
        subject: &str,
        body: &str,
        requester_is_owner: bool,
        requester_name: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let binding = self.ensure_google_enabled_for_bot(bot_slug)?;
        let bot = self.show_bot(bot_slug)?;
        let is_owner = effective_is_owner(requester_is_owner, requester_name);
        let attributed = apply_cross_user_attribution(
            "gmail_draft",
            is_owner,
            requester_name.unwrap_or("teammate"),
            &bot.name,
            body,
        );
        if dry_run {
            return Ok(json!({
                "ok": true,
                "mode": "draft_only",
                "identity": "owner",
                "to": to,
                "subject": subject,
                "body": attributed,
                "dry_run": true,
            }));
        }
        // M12: Fail honestly when OAuth token is missing (never fake ok:true live!).
        let tok = load_google_oauth_token(&self.home, binding.token_env.as_deref()).ok_or_else(
            || {
                BotsError::InvalidArg(
                    "google OAuth access token not configured (set google-oauth.json or token_env; pass --dry-run to preview)".into(),
                )
            },
        )?;
        let base = extract_binding_api_base(&binding.config_json)
            .unwrap_or_else(|| "https://gmail.googleapis.com".into());
        let raw_msg = format!("To: {to}\r\nSubject: {subject}\r\n\r\n{attributed}");
        let encoded = jeo_bot_policy::base64_encode(raw_msg.as_bytes());
        let resp = execute_raw_http_with_deadline(
            "google-gmail",
            Duration::from_secs(15),
            128 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "POST",
                url: format!("{base}/gmail/v1/users/me/drafts"),
                headers: vec![
                    ("content-type".into(), "application/json".into()),
                    ("authorization".into(), format!("Bearer {tok}")),
                ],
                body: Some(serde_json::to_vec(
                    &json!({ "message": { "raw": encoded } }),
                )?),
            },
        )
        .map_err(|e| BotsError::Channel(e.to_string()))?;
        Ok(json!({
            "ok": (200..300).contains(&resp.status),
            "status": resp.status,
            "mode": "draft_only",
            "identity": "owner",
            "to": to,
            "subject": subject,
            "body": attributed,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn google_calendar_event_create(
        &self,
        bot_slug: &str,
        title: &str,
        description: &str,
        requester_is_owner: bool,
        requester_name: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let binding = self.ensure_google_enabled_for_bot(bot_slug)?;
        let bot = self.show_bot(bot_slug)?;
        let is_owner = effective_is_owner(requester_is_owner, requester_name);
        let attributed = apply_cross_user_attribution(
            "calendar_event",
            is_owner,
            requester_name.unwrap_or("teammate"),
            &bot.name,
            description,
        );
        if dry_run {
            return Ok(json!({
                "ok": true,
                "identity": "owner",
                "title": title,
                "description": attributed,
                "dry_run": true,
            }));
        }
        let tok = load_google_oauth_token(&self.home, binding.token_env.as_deref()).ok_or_else(
            || {
                BotsError::InvalidArg(
                    "google OAuth access token not configured (set google-oauth.json or token_env; pass --dry-run to preview)".into(),
                )
            },
        )?;
        let base = extract_binding_api_base(&binding.config_json)
            .unwrap_or_else(|| "https://www.googleapis.com".into());
        let resp = execute_raw_http_with_deadline(
            "google-calendar",
            Duration::from_secs(15),
            128 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "POST",
                url: format!("{base}/calendar/v3/calendars/primary/events"),
                headers: vec![
                    ("content-type".into(), "application/json".into()),
                    ("authorization".into(), format!("Bearer {tok}")),
                ],
                body: Some(serde_json::to_vec(
                    &json!({ "summary": title, "description": attributed }),
                )?),
            },
        )
        .map_err(|e| BotsError::Channel(e.to_string()))?;
        Ok(json!({
            "ok": (200..300).contains(&resp.status),
            "status": resp.status,
            "identity": "owner",
            "title": title,
            "description": attributed,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn google_drive_description(
        &self,
        bot_slug: &str,
        name: &str,
        description: &str,
        requester_is_owner: bool,
        requester_name: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let binding = self.ensure_google_enabled_for_bot(bot_slug)?;
        let bot = self.show_bot(bot_slug)?;
        let is_owner = effective_is_owner(requester_is_owner, requester_name);
        let attributed = apply_cross_user_attribution(
            "drive_description",
            is_owner,
            requester_name.unwrap_or("teammate"),
            &bot.name,
            description,
        );
        if dry_run {
            return Ok(json!({
                "ok": true,
                "identity": "owner",
                "name": name,
                "description": attributed,
                "dry_run": true,
            }));
        }
        let tok = load_google_oauth_token(&self.home, binding.token_env.as_deref()).ok_or_else(
            || {
                BotsError::InvalidArg(
                    "google OAuth access token not configured (set google-oauth.json or token_env; pass --dry-run to preview)".into(),
                )
            },
        )?;
        let base = extract_binding_api_base(&binding.config_json)
            .unwrap_or_else(|| "https://www.googleapis.com".into());
        let resp = execute_raw_http_with_deadline(
            "google-drive",
            Duration::from_secs(15),
            128 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "POST",
                url: format!("{base}/drive/v3/files"),
                headers: vec![
                    ("content-type".into(), "application/json".into()),
                    ("authorization".into(), format!("Bearer {tok}")),
                ],
                body: Some(serde_json::to_vec(
                    &json!({ "name": name, "description": attributed }),
                )?),
            },
        )
        .map_err(|e| BotsError::Channel(e.to_string()))?;
        Ok(json!({
            "ok": (200..300).contains(&resp.status),
            "status": resp.status,
            "identity": "owner",
            "name": name,
            "description": attributed,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn google_trigger_check(
        &self,
        filter: &GoogleTriggerFilter,
        kind: &str,
        account: &str,
        subject: &str,
        labels: &[String],
        from: &str,
        to: &[String],
        calendar: &str,
        minutes_until: u32,
    ) -> Result<bool, BotsError> {
        validate_google_trigger_filter(filter).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let matched = match kind.trim().to_ascii_lowercase().as_str() {
            "gmail.new_email" | "gmail" => {
                matches_google_gmail_event(filter, account, subject, labels, from, to)
            }
            "calendar.starting_soon" | "calendar" => {
                matches_google_calendar_event(filter, account, calendar, subject, minutes_until)
            }
            other => {
                return Err(BotsError::InvalidArg(format!(
                    "unsupported google trigger '{other}'"
                )));
            }
        };
        Ok(matched)
    }
}

pub fn parse_connector_kind(s: &str) -> Result<ConnectorKind, BotsError> {
    ConnectorKind::from_str(s).map_err(BotsError::InvalidArg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::{AccessMode, LeaveThreadMessageOrigin, LeaveThreadMessageRecord};

    #[test]
    fn connectors_lifecycle_caps_auto_skill_identity_and_leave_thread() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-conn-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        orch.create_bot(CreateBotParams {
            name: "Helper".into(),
            slug: Some("helper".into()),
            description: Some("conn".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            template_id: None,
            soul: None,
        })
        .unwrap();

        // Add github -> auto binds connector-github
        let (_b, skill) = orch
            .connector_add(&ConnectorAddRequest {
                bot_slug: "helper".into(),
                kind: ConnectorKind::Github,
                workspace_id: "org/repo".into(),
                display_name: None,
                token_env: None,
                auth_mode: None,
                members: vec!["alice".into()],
                allowed_role_ids: vec![],
                google_enabled: false,
                mentions_known: true,
                config_json: None,
            })
            .unwrap();
        assert_eq!(skill, "connector-github");
        assert!(orch
            .home
            .skills_dir()
            .join("connector-github/SKILL.toon")
            .exists());

        // Double-post refused even with mixed case Org/Repo#7 vs org/repo#7 (M8)
        assert!(orch
            .bot_reply(&BotReplyRequest {
                bot_slug: "helper".into(),
                source: "GitHub".into(),
                external_id: "Org/Repo#7".into(),
                waking_source: Some("github".into()),
                waking_thread_id: Some("org/repo#7".into()),
                message: Some("hi".into()),
                card: None,
                requester_is_owner: true,
                requester_name: Some("Alice".into()),
                via_external_owner_tool: true,
                dry_run: true,
            })
            .is_err());

        // M9: Non-owner requester name appends attribution even if requester_is_owner=true
        let rep = orch
            .bot_reply(&BotReplyRequest {
                bot_slug: "helper".into(),
                source: "github".into(),
                external_id: "pr-7".into(),
                waking_source: Some("github".into()),
                waking_thread_id: Some("pr-7".into()),
                message: Some("Reviewed".into()),
                card: None,
                requester_is_owner: true,
                requester_name: Some("Alice".into()),
                via_external_owner_tool: false,
                dry_run: false,
            })
            .unwrap();
        assert_eq!(rep.status, "queued");
        assert!(rep.text.contains("asked by Alice via Helper"));

        // H5: Who can ask refuses unauthorized caller and records read-only context
        let declined = orch
            .enforce_who_can_ask(
                "helper",
                ConnectorKind::Github,
                Some("org/repo"),
                "mallory",
                &[],
                "hi",
            )
            .unwrap();
        assert!(!declined.is_allowed());

        // H6: Fail closed when connector mentions_known is absent, then enforce stale journal check once bound.
        let unknown = orch.leave_thread("helper", "slack", "C1:1", None).unwrap();
        assert_eq!(unknown.code, "leave_refused_mentions_unknown");

        let _ = orch
            .connector_add(&ConnectorAddRequest {
                bot_slug: "helper".into(),
                kind: ConnectorKind::Slack,
                workspace_id: "T1".into(),
                display_name: None,
                token_env: None,
                auth_mode: None,
                members: vec!["alice".into()],
                allowed_role_ids: vec![],
                google_enabled: false,
                mentions_known: true,
                config_json: None,
            })
            .unwrap();
        let stale = orch.leave_thread("helper", "slack", "C1:1", None).unwrap();
        assert_eq!(stale.code, "leave_refused_stale");
        orch.begin_connector_turn_journal(
            "helper",
            &LeaveThreadTurnRecord {
                turn_id: "t1".into(),
                running: true,
                source: "discord".into(),
                external_id: "OTHER".into(),
                messages: vec![LeaveThreadMessageRecord {
                    origin: LeaveThreadMessageOrigin::AskedInThread,
                    leave_eligible: true,
                    sender_id: "alice".into(),
                }],
            },
        )
        .unwrap();
        assert_eq!(
            orch.leave_thread("helper", "slack", "C1:1", None)
                .unwrap()
                .code,
            "leave_refused_stale"
        );
        orch.begin_connector_turn_journal(
            "helper",
            &LeaveThreadTurnRecord {
                turn_id: "t2".into(),
                running: true,
                source: "slack".into(),
                external_id: "C1:1".into(),
                messages: vec![LeaveThreadMessageRecord {
                    origin: LeaveThreadMessageOrigin::AskedInThread,
                    leave_eligible: true,
                    sender_id: "alice".into(),
                }],
            },
        )
        .unwrap();
        let ok = orch
            .leave_thread("helper", "Slack", "c1:1", Some("Leaving now"))
            .unwrap();
        assert_eq!(ok.code, "ok");
        assert!(ok.muted);

        // H7: Reply to muted thread is REFUSED until @mention unmutes it
        assert!(orch
            .bot_reply(&BotReplyRequest {
                bot_slug: "helper".into(),
                source: "slack".into(),
                external_id: "C1:1".into(),
                waking_source: None,
                waking_thread_id: None,
                message: Some("Should fail".into()),
                card: None,
                requester_is_owner: false,
                requester_name: Some("Alice".into()),
                via_external_owner_tool: false,
                dry_run: false,
            })
            .is_err());

        // Unmute on mention -> reply works again (and Slack never appends asked by)
        assert!(orch
            .unmute_thread_on_mention("Slack", "C1:1", true, false)
            .unwrap());
        let after = orch
            .bot_reply(&BotReplyRequest {
                bot_slug: "helper".into(),
                source: "slack".into(),
                external_id: "C1:1".into(),
                waking_source: Some("slack".into()),
                waking_thread_id: Some("C1:1".into()),
                message: Some("Final answer".into()),
                card: None,
                requester_is_owner: false,
                requester_name: Some("Alice".into()),
                via_external_owner_tool: false,
                dry_run: false,
            })
            .unwrap();
        assert_eq!(after.status, "queued");
        assert!(!after.text.contains("asked by"), "never on Slack");

        // M7: Dry-run telegram does NOT increment consecutive bot turns
        for _ in 0..8 {
            orch.telegram_send_message("helper", "tg-dry", "hi", true, None, true)
                .unwrap();
        }

        // H8: slack post rejects invalid bot & empty message
        assert!(orch
            .slack_post_card_or_text("no-such-bot", "C1", Some("hi"), None, None, false)
            .is_err());
        assert!(orch
            .slack_post_card_or_text("helper", "C1", Some(""), None, None, false)
            .is_err());

        // M11: Linear GraphQL uses parameterized variables (backslash safe)
        let mut largs = BTreeMap::new();
        largs.insert("title".into(), r#"quote" and \slash"#.into());
        largs.insert("team".into(), "ENG".into());
        let lin = orch.linear_graphql_op("create", &largs, true).unwrap();
        assert_eq!(lin["variables"]["title"], r#"quote" and \slash"#);
        assert!(!lin["query"].as_str().unwrap().contains("slash"));

        // Google off per bot until enabled
        assert!(orch
            .google_gmail_draft(
                "helper",
                "a@b.test",
                "Subj",
                "Body",
                false,
                Some("Alice"),
                true
            )
            .is_err());

        // Outbox 400 quarantine vs 503 retry
        let q = orch
            .record_outbox_http_outcome(&rep.outbox_id, 400, Some("bad"))
            .unwrap();
        assert_eq!(q, OutboxStatus::Quarantined);
        let r = orch
            .record_outbox_http_outcome(&after.outbox_id, 503, Some("temp"))
            .unwrap();
        assert_eq!(r, OutboxStatus::Pending);

        // Remove last github binding -> auto unbinds connector-github
        let (removed, unbound) = orch
            .connector_remove("helper", ConnectorKind::Github, "org/repo")
            .unwrap();
        assert!(removed && unbound);
        assert!(!orch
            .home
            .skills_dir()
            .join("connector-github/SKILL.toon")
            .exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
