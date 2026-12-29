//! Standalone multi-plane connectors runtime:
//! - `github` (21 canonical events + own-event loop guard)
//! - `slack` (structured cards, outbox delivery, always bot identity)
//! - `discord` (7-server cap, role allowlist, persistent link)
//! - `telegram` (Bot API polling/send/privacy, 6-turn bot loop cap)
//! - `linear` (GraphQL + webhook normalizer + writeId unconfirmed handling)
//! - `google` (host-local owner OAuth in 0600 vault, off per bot until enabled, draft-first)
//! - `webhook` (paired with `webhooks.rs`)
//! - Automatic connector-to-skill binding (`jeo-bot-kg`)
//! - Enforced `Who can ask`, identity split, cross-user attribution, deterministic `leave-thread`

use crate::{BotOrchestrator, BotsError};
use chrono::{Duration as ChronoDuration, Utc};
use jeo_bot_ai::{execute_raw_http_with_deadline, HttpRequestSpec};
use jeo_bot_kg::{
    bind_connector_skill, sync_connector_skills, unbind_connector_skill, ConnectorSkillSyncReport,
};
use jeo_bot_policy::{
    apply_cross_user_attribution, can_ask_bot, check_telegram_bot_turn_cap,
    evaluate_identity_action, evaluate_leave_thread_authority, github_event_allowed,
    matches_google_calendar_event, matches_google_gmail_event, normalize_linear_event,
    validate_connector_caps, validate_env_var_name, validate_google_trigger_filter,
    validate_slack_card, GoogleTriggerFilter, LinearWriteOutcome, NormalizedLinearEvent,
    OutboundIdentity,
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
            "Who can ask gate (owner, bot_members, allowed role IDs, shared accounts)".into(),
            "Identity split (waking thread = bot reply only; refuses double-post via external owner tools)".into(),
            "Auto 'asked by <name> via <Bot>' attribution on Linear, Google, and GitHub (never Slack)".into(),
            "Deterministic leave-thread authority verified against running root turn journal".into(),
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
        let id = format!(
            "conn_{}_{}",
            req.kind.as_str(),
            random_hex(4).unwrap_or_else(|_| "0000".into())
        );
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
        let skill_sync = self.connector_sync_skills()?;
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

    pub fn bot_reply(&self, req: &BotReplyRequest) -> Result<BotReplyResult, BotsError> {
        let bot = self.show_bot(&req.bot_slug)?;
        let identity = evaluate_identity_action(
            req.waking_source.as_deref(),
            req.waking_thread_id.as_deref(),
            &req.source,
            Some(&req.external_id),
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
        let req_name = req.requester_name.as_deref().unwrap_or("teammate");
        let final_text = apply_cross_user_attribution(
            &req.source,
            req.requester_is_owner,
            req_name,
            &bot.name,
            raw_text,
        );

        let ts = now_iso();
        let outbox_id = format!("obx_{}", random_hex(6).unwrap_or_else(|_| "000000".into()));
        let db = self.home.open_db()?;
        let existing_link = db.get_external_conversation_link(&req.source, &req.external_id)?;
        let leave_line_pending = existing_link.as_ref().and_then(|l| l.leave_line.clone());

        let link = ExternalConversationLink {
            source: req.source.trim().to_ascii_lowercase(),
            external_id: req.external_id.trim().to_string(),
            session_id: existing_link.as_ref().and_then(|l| l.session_id.clone()),
            bot_slug: req.bot_slug.clone(),
            account: existing_link.as_ref().and_then(|l| l.account.clone()),
            muted: existing_link.as_ref().is_some_and(|l| l.muted),
            // Clear pending leave_line once posted strictly after final reply.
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
            "identity": match identity { OutboundIdentity::Bot => "bot", OutboundIdentity::Owner => "owner" },
            "text": final_text,
            "card": validated_card,
            "leave_line": leave_line_pending,
            "dry_run": req.dry_run,
        });
        db.enqueue_connector_reply_outbox(&ConnectorReplyOutboxItem {
            id: outbox_id.clone(),
            source: link.source.clone(),
            external_id: link.external_id.clone(),
            bot_slug: req.bot_slug.clone(),
            payload_json: payload.to_string(),
            status: if req.dry_run {
                OutboxStatus::Delivered
            } else {
                OutboxStatus::Pending
            },
            attempts: 0,
            max_attempts: 3,
            last_http_status: None,
            last_error: None,
            next_retry_at: ts.clone(),
            created_at: ts.clone(),
            updated_at: ts,
        })?;

        Ok(BotReplyResult {
            ok: true,
            identity: match identity {
                OutboundIdentity::Bot => "bot".to_string(),
                OutboundIdentity::Owner => "owner".to_string(),
            },
            text: final_text,
            card: validated_card,
            outbox_id,
            leave_line_posted: leave_line_pending,
            dry_run: req.dry_run,
        })
    }

    /// Processes a single outbox item outcome: HTTP 400 quarantines, HTTP 413/503 retries up to max_attempts.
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
            // Quarantine invalid 400 payloads instead of silently dropping or infinite-looping.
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

    /// Deterministic race-free `leave-thread` authority check + serialized mute persistence.
    pub fn leave_thread(
        &self,
        bot_slug: &str,
        source: &str,
        external_id: &str,
        running_turn_journal: Option<&LeaveThreadTurnRecord>,
        mentions_known: bool,
        leave_line: Option<&str>,
    ) -> Result<LeaveThreadResult, BotsError> {
        let _guard = mute_lock();
        let verdict = evaluate_leave_thread_authority(running_turn_journal, mentions_known);
        if verdict != LeaveThreadVerdict::Allowed {
            return Ok(LeaveThreadResult {
                verdict,
                code: verdict.code().to_string(),
                muted: false,
                leave_line: None,
            });
        }
        let line = leave_line
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Left this thread. @mention me to bring me back.")
            .to_string();
        let ts = now_iso();
        let db = self.home.open_db()?;
        let src_norm = source.trim().to_ascii_lowercase();
        let ext_norm = external_id.trim().to_string();
        if db
            .get_external_conversation_link(&src_norm, &ext_norm)?
            .is_none()
        {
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
                updated_at: ts,
            })?;
        } else {
            db.set_external_conversation_muted_atomic(&src_norm, &ext_norm, true, Some(&line))?;
        }
        Ok(LeaveThreadResult {
            verdict: LeaveThreadVerdict::Allowed,
            code: "ok".to_string(),
            muted: true,
            leave_line: Some(line),
        })
    }

    /// Unmutes a muted external thread on next `@mention` or direct Telegram reply.
    pub fn unmute_thread_on_mention(
        &self,
        source: &str,
        external_id: &str,
        is_mention: bool,
        is_direct_telegram_reply: bool,
    ) -> Result<bool, BotsError> {
        let _guard = mute_lock();
        let src_norm = source.trim().to_ascii_lowercase();
        let should_unmute = is_mention || (src_norm == "telegram" && is_direct_telegram_reply);
        if !should_unmute {
            return Ok(false);
        }
        let db = self.home.open_db()?;
        Ok(db.set_external_conversation_muted_atomic(&src_norm, external_id.trim(), false, None)?)
    }

    /// Slack post helper rejecting `--at` combined with `--card-file`.
    pub fn slack_post_card_or_text(
        &self,
        bot_slug: &str,
        channel: &str,
        message: Option<&str>,
        card: Option<&Value>,
        at_ts: Option<&str>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        if card.is_some() && at_ts.is_some_and(|s| !s.trim().is_empty()) {
            return Err(BotsError::InvalidArg(
                "--at cannot be combined with --card-file (scheduled Slack posts are text-only)"
                    .into(),
            ));
        }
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
                external_id: channel.to_string(),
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
                "ok": true,
                "channel": channel,
                "identity": "bot",
                "card_title": validated.title,
                "outbox_id": reply.outbox_id,
                "dry_run": dry_run,
            }));
        }
        Ok(json!({
            "ok": true,
            "channel": channel,
            "identity": "bot",
            "text": message.unwrap_or(""),
            "scheduled_at": at_ts,
            "dry_run": dry_run,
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
        let db = self.home.open_db()?;
        let link_opt = db.get_external_conversation_link("telegram", chat_id)?;
        let prev_turns = link_opt.as_ref().map_or(0, |l| l.consecutive_bot_turns);
        if from_bot {
            check_telegram_bot_turn_cap(prev_turns)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        }
        let next_turns = if from_bot { prev_turns + 1 } else { 0 };
        let ts = now_iso();
        db.upsert_external_conversation_link(&ExternalConversationLink {
            source: "telegram".into(),
            external_id: chat_id.to_string(),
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

        if dry_run {
            return Ok(json!({
                "ok": true,
                "adapter": "telegram",
                "chat_id": chat_id,
                "text": text,
                "consecutive_bot_turns": next_turns,
                "dry_run": true,
            }));
        }
        let env_name = token_env.unwrap_or("TELEGRAM_BOT_TOKEN");
        validate_env_var_name("token_env", env_name)?;
        let tok = std::env::var(env_name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| BotsError::InvalidArg(format!("env var '{env_name}' not set")))?;
        let url = format!("https://api.telegram.org/bot{tok}/sendMessage");
        let body = serde_json::to_vec(&json!({ "chat_id": chat_id, "text": text }))?;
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
        Ok(json!({ "ok": (200..300).contains(&resp.status), "result": parsed }))
    }

    // ------------------------------------------------------------------
    // Linear GraphQL Client + Webhook Normalizer + writeId handling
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
        let attributed = apply_cross_user_attribution(
            "linear_comment",
            requester_is_owner,
            requester_name.unwrap_or("teammate"),
            &bot.name,
            body,
        );
        let wid = write_id.map(str::to_string).unwrap_or_else(|| {
            format!("lnw_{}", random_hex(6).unwrap_or_else(|_| "000000".into()))
        });
        if dry_run {
            return Ok(json!({
                "ok": true,
                "issue_id": issue_id,
                "body": attributed,
                "write_id": wid,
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
        let gql = json!({
            "query": "mutation($issueId: String!, $body: String!) { commentCreate(input: { issueId: $issueId, body: $body }) { success comment { id } } }",
            "variables": { "issueId": issue_id, "body": attributed }
        });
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
                ],
                body: Some(serde_json::to_vec(&gql)?),
            },
        );
        match resp {
            Ok(r) if (200..300).contains(&r.status) => Ok(json!({
                "ok": true,
                "write_id": wid,
                "body": attributed,
                "outcome": LinearWriteOutcome::Confirmed { issue_id: issue_id.to_string() },
            })),
            _ => Ok(json!({
                "ok": false,
                "outcome": LinearWriteOutcome::LinearWriteUnconfirmed {
                    write_id: Some(wid),
                    reason: "Linear write outcome could not be confirmed; replay once with exact write_id or read back first".into(),
                }
            })),
        }
    }

    pub fn linear_graphql_op(
        &self,
        op: &str,
        args: &BTreeMap<String, String>,
        dry_run: bool,
    ) -> Result<Value, BotsError> {
        let query = match op {
            "issue" => format!(
                r#"query {{ issue(id: "{}") {{ id identifier title state {{ name }} }} }}"#,
                args.get("id").map(String::as_str).unwrap_or("").replace('"', "")
            ),
            "search" => format!(
                r#"query {{ searchIssues(term: "{}") {{ nodes {{ id identifier title }} }} }}"#,
                args.get("query").map(String::as_str).unwrap_or("").replace('"', "")
            ),
            "list-issues" => "query { issues(first: 20) { nodes { id identifier title state { name } project { name } } } }".to_string(),
            "status" => format!(
                r#"mutation {{ issueUpdate(id: "{}", input: {{ stateId: "{}" }}) {{ success }} }}"#,
                args.get("id").map(String::as_str).unwrap_or("").replace('"', ""),
                args.get("status").map(String::as_str).unwrap_or("").replace('"', ""),
            ),
            "create" => format!(
                r#"mutation {{ issueCreate(input: {{ title: "{}", teamId: "{}" }}) {{ success issue {{ id identifier title }} }} }}"#,
                args.get("title").map(String::as_str).unwrap_or("").replace('"', ""),
                args.get("team").map(String::as_str).unwrap_or("").replace('"', ""),
            ),
            other => {
                return Err(BotsError::InvalidArg(format!(
                    "unsupported linear op '{other}'"
                )));
            }
        };
        if dry_run {
            return Ok(json!({ "ok": true, "op": op, "query": query, "dry_run": true }));
        }
        let tok = std::env::var("LINEAR_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| BotsError::InvalidArg("LINEAR_API_KEY not set".into()))?;
        let resp = execute_raw_http_with_deadline(
            "linear",
            Duration::from_secs(15),
            512 * 1024,
            Some(&tok),
            HttpRequestSpec {
                method: "POST",
                url: "https://api.linear.app/graphql".into(),
                headers: vec![
                    ("content-type".into(), "application/json".into()),
                    ("authorization".into(), tok.clone()),
                ],
                body: Some(serde_json::to_vec(&json!({ "query": query }))?),
            },
        )
        .map_err(|e| BotsError::Channel(e.to_string()))?;
        let parsed: Value = serde_json::from_slice(&resp.body).unwrap_or_else(|_| json!({}));
        Ok(json!({ "ok": (200..300).contains(&resp.status), "data": parsed }))
    }

    // ------------------------------------------------------------------
    // Google Workspace (off per bot until enabled; draft-first + attribution)
    // ------------------------------------------------------------------

    fn ensure_google_enabled_for_bot(&self, bot_slug: &str) -> Result<(), BotsError> {
        let db = self.home.open_db()?;
        let bindings = db.list_connector_bindings(Some(bot_slug), Some(ConnectorKind::Google))?;
        if bindings.iter().any(|b| b.enabled && b.google_enabled) {
            return Ok(());
        }
        Err(BotsError::InvalidArg(format!(
            "google connector is disabled for bot '{bot_slug}' (owner OAuth stays off per bot until enabled)"
        )))
    }

    pub fn google_gmail_draft(
        &self,
        bot_slug: &str,
        to: &str,
        subject: &str,
        body: &str,
        requester_is_owner: bool,
        requester_name: Option<&str>,
    ) -> Result<Value, BotsError> {
        self.ensure_google_enabled_for_bot(bot_slug)?;
        let bot = self.show_bot(bot_slug)?;
        let attributed = apply_cross_user_attribution(
            "gmail_draft",
            requester_is_owner,
            requester_name.unwrap_or("teammate"),
            &bot.name,
            body,
        );
        Ok(json!({
            "ok": true,
            "mode": "draft_only",
            "identity": "owner",
            "to": to,
            "subject": subject,
            "body": attributed,
        }))
    }

    pub fn google_calendar_event_create(
        &self,
        bot_slug: &str,
        title: &str,
        description: &str,
        requester_is_owner: bool,
        requester_name: Option<&str>,
    ) -> Result<Value, BotsError> {
        self.ensure_google_enabled_for_bot(bot_slug)?;
        let bot = self.show_bot(bot_slug)?;
        let attributed = apply_cross_user_attribution(
            "calendar_event",
            requester_is_owner,
            requester_name.unwrap_or("teammate"),
            &bot.name,
            description,
        );
        Ok(json!({
            "ok": true,
            "identity": "owner",
            "title": title,
            "description": attributed,
        }))
    }

    pub fn google_drive_description(
        &self,
        bot_slug: &str,
        name: &str,
        description: &str,
        requester_is_owner: bool,
        requester_name: Option<&str>,
    ) -> Result<Value, BotsError> {
        self.ensure_google_enabled_for_bot(bot_slug)?;
        let bot = self.show_bot(bot_slug)?;
        let attributed = apply_cross_user_attribution(
            "drive_description",
            requester_is_owner,
            requester_name.unwrap_or("teammate"),
            &bot.name,
            description,
        );
        Ok(json!({
            "ok": true,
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

        // Double-post refused in waking thread
        assert!(orch
            .bot_reply(&BotReplyRequest {
                bot_slug: "helper".into(),
                source: "github".into(),
                external_id: "pr-7".into(),
                waking_source: Some("github".into()),
                waking_thread_id: Some("pr-7".into()),
                message: Some("hi".into()),
                card: None,
                requester_is_owner: false,
                requester_name: Some("Alice".into()),
                via_external_owner_tool: true,
                dry_run: true,
            })
            .is_err());

        // Proper bot reply appends attribution for non-owner on github
        let rep = orch
            .bot_reply(&BotReplyRequest {
                bot_slug: "helper".into(),
                source: "github".into(),
                external_id: "pr-7".into(),
                waking_source: Some("github".into()),
                waking_thread_id: Some("pr-7".into()),
                message: Some("Reviewed".into()),
                card: None,
                requester_is_owner: false,
                requester_name: Some("Alice".into()),
                via_external_owner_tool: false,
                dry_run: true,
            })
            .unwrap();
        assert!(rep.text.contains("asked by Alice via Helper"));

        // leave-thread: stale, mixed, allowed, and unmute on mention
        let stale = orch
            .leave_thread("helper", "slack", "C1:1", None, true, None)
            .unwrap();
        assert_eq!(stale.code, "leave_refused_stale");

        let mixed_turn = LeaveThreadTurnRecord {
            turn_id: "t1".into(),
            running: true,
            source: "slack".into(),
            external_id: "C1:1".into(),
            messages: vec![LeaveThreadMessageRecord {
                origin: LeaveThreadMessageOrigin::AnotherBot,
                leave_eligible: false,
                sender_id: "other-bot".into(),
            }],
        };
        let mixed = orch
            .leave_thread("helper", "slack", "C1:1", Some(&mixed_turn), true, None)
            .unwrap();
        assert_eq!(mixed.code, "leave_refused_mixed");

        let clean_turn = LeaveThreadTurnRecord {
            turn_id: "t2".into(),
            running: true,
            source: "slack".into(),
            external_id: "C1:1".into(),
            messages: vec![LeaveThreadMessageRecord {
                origin: LeaveThreadMessageOrigin::AskedInThread,
                leave_eligible: true,
                sender_id: "alice".into(),
            }],
        };
        let ok = orch
            .leave_thread(
                "helper",
                "slack",
                "C1:1",
                Some(&clean_turn),
                true,
                Some("Leaving now"),
            )
            .unwrap();
        assert_eq!(ok.code, "ok");
        assert!(ok.muted);

        // Next bot reply drains pending leave_line strictly after final reply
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
                dry_run: true,
            })
            .unwrap();
        assert_eq!(after.leave_line_posted.as_deref(), Some("Leaving now"));
        assert!(!after.text.contains("asked by"), "never on Slack");

        // Unmute on mention
        assert!(orch
            .unmute_thread_on_mention("slack", "C1:1", true, false)
            .unwrap());

        // Google off per bot until enabled
        assert!(orch
            .google_gmail_draft("helper", "a@b.test", "Subj", "Body", false, Some("Alice"))
            .is_err());

        // Telegram 6-turn bot loop cap
        for _ in 0..6 {
            orch.telegram_send_message("helper", "tg-1", "hi", true, None, true)
                .unwrap();
        }
        assert!(orch
            .telegram_send_message("helper", "tg-1", "hi", true, None, true)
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
