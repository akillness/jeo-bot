//! Persistent stateful multi-turn provider sessions (`provider_sessions` + `provider_session_turns`).
//!
//! Supports ALL providers under `jeo-bot`:
//! - 18 CLI/ACP agents (`agy`, `claude`, `codex`, `jeo`, `gemini`, `opencode`, `pi`, + 11 ACP agents)
//! - 10 API/local providers (`openai`, `anthropic`, `gemini`, `openrouter`, `deepseek`, `ollama`,
//!   `lmstudio`, `llama-cpp`, `vllm`, `openai-compat`)
//! - `router`
//!
//! Preserves `session.id`, `native_session_id`, and turn history across `session send` calls
//! (never recreating a fresh session per turn). Supports `fork` (parentage preserved) and
//! `compact` (via Jev `jev_prune_context` when active, or deterministic pinned-invariant fallback).

use crate::{AskOptions, BotOrchestrator, BotsError};
use jeo_bot_ai::{ChatMessage, ProviderKind};
use jeo_bot_jev::{jev_prune_context, ContextBlock, PruneBlockKind};
use jeo_bot_plugins::PluginHost;
use jeo_bot_policy::{redact_secrets_and_pii, validate_bot_slug};
use jeo_bot_store::{now_iso, random_hex};
use jeo_bot_types::{
    CliAgentKind, JevRuntimeMode, PluginHookEvent, ProviderSessionRecord, ProviderSessionState,
    ProviderSessionTurn, API_PROVIDER_NAMES,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct SessionStartRequest {
    pub bot_slug: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub account_id: Option<String>,
    pub worktree_path: Option<String>,
    pub native_session_id: Option<String>,
    pub initial_prompt: Option<String>,
    pub pinned_rule: Option<String>,
    pub confirm_owner: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct SessionSendRequest {
    pub session_id: String,
    pub prompt: String,
    pub pinned: bool,
    pub dispatch_id: Option<String>,
    pub confirm_owner: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionDetail {
    pub session: ProviderSessionRecord,
    pub turns: Vec<ProviderSessionTurn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSendResult {
    pub session: ProviderSessionRecord,
    pub user_turn: ProviderSessionTurn,
    pub assistant_turn: ProviderSessionTurn,
    pub reply_text: String,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCompactResult {
    pub session: ProviderSessionRecord,
    pub compacted_turns: usize,
    pub pinned_preserved: usize,
    pub kept_turns: usize,
    pub used_jev_prune: bool,
    pub summary: String,
}

/// Validates and canonicalizes any supported `jeo-bot` provider name (CLI, ACP, API/local, or `router`).
pub fn canonicalize_session_provider(raw: &str) -> Result<String, BotsError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Err(BotsError::InvalidArg(
            "provider name must not be empty".into(),
        ));
    }
    if trimmed == "router" {
        return Ok("router".to_string());
    }
    if let Ok(agent) = CliAgentKind::from_str(&trimmed) {
        return Ok(agent.as_str().to_string());
    }
    if let Some(agent) = CliAgentKind::from_provider_name(&trimmed) {
        return Ok(agent.as_str().to_string());
    }
    if API_PROVIDER_NAMES.contains(&trimmed.as_str()) {
        return Ok(trimmed);
    }
    Err(BotsError::InvalidArg(format!(
        "unsupported provider '{raw}' (expected CLI/ACP agent, API/local provider, or 'router')"
    )))
}

fn build_session_capabilities_json(provider: &str) -> String {
    if let Ok(agent) = CliAgentKind::from_str(provider) {
        let mut caps = agent.session_capabilities();
        let genuine_resume = matches!(agent, CliAgentKind::Claude | CliAgentKind::Codex)
            || jeo_bot_ai::acp_adapter::acp_spec_for(agent).is_some_and(|s| {
                s.transport == jeo_bot_ai::acp_adapter::AcpTransport::JsonRpcStdio
            });
        // H2 + R2-H2: report resume and fork honestly (fork copies turns; never fake native fork).
        caps.resume = genuine_resume;
        let mut v = serde_json::to_value(&caps).unwrap_or_else(|_| json!({}));
        if let Some(obj) = v.as_object_mut() {
            obj.insert("resume".to_string(), json!(genuine_resume));
            obj.insert("fork".to_string(), json!("copy"));
            obj.insert("history_replay".to_string(), json!(true));
        }
        return v.to_string();
    }
    json!({
        "resume": false,
        "history_replay": true,
        "fork": "session_copy",
        "compact": true,
        "steering": "queue",
        "provider_kind": if API_PROVIDER_NAMES.contains(&provider) { "api_or_local" } else { "router" }
    })
    .to_string()
}

fn deterministic_compaction_summary(turns: &[&ProviderSessionTurn]) -> String {
    let mut lines = Vec::new();
    lines.push(format!("Compacted {} earlier turn(s):", turns.len()));
    for t in turns.iter().take(12) {
        let snippet: String = t
            .content
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(120)
            .collect();
        lines.push(format!("- [#{} {}] {}", t.turn_index, t.role, snippet));
    }
    if turns.len() > 12 {
        lines.push(format!("- ... ({} more omitted)", turns.len() - 12));
    }
    redact_secrets_and_pii(&lines.join("\n")).text
}

/// Replaces UUID tokens (`8-4-4-4-12` ASCII hex bounded by non-hex chars) with `<uuid>` so
/// numeric HTTP status checks never match hex digits inside a session/thread UUID (R3-M1).
fn strip_uuid_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 36 <= bytes.len() {
            let before_ok = i == 0 || !bytes[i - 1].is_ascii_hexdigit();
            let after_ok = i + 36 == bytes.len() || !bytes[i + 36].is_ascii_hexdigit();
            let chunk = &bytes[i..i + 36];
            let is_uuid = before_ok
                && after_ok
                && chunk[8] == b'-'
                && chunk[13] == b'-'
                && chunk[18] == b'-'
                && chunk[23] == b'-'
                && chunk
                    .iter()
                    .enumerate()
                    .all(|(idx, &b)| matches!(idx, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit());
            if is_uuid {
                out.push_str("<uuid>");
                i += 36;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn contains_whole_token(haystack: &str, token: &str) -> bool {
    let hb = haystack.as_bytes();
    let tb = token.as_bytes();
    if tb.is_empty() || hb.len() < tb.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(token) {
        let pos = start + rel;
        let end = pos + tb.len();
        let before_ok = pos == 0 || !hb[pos - 1].is_ascii_alphanumeric();
        let after_ok = end == hb.len() || !hb[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn is_stale_native_session_error(err: &BotsError, session_id: Option<&str>) -> bool {
    let mut msg = err.to_string().to_ascii_lowercase();
    // R3-M1: Strip the known session/thread ID and all UUIDs before matching HTTP status codes.
    if let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) {
        msg = msg.replace(&sid.to_ascii_lowercase(), "<uuid>");
    }
    let msg = strip_uuid_tokens(&msg);
    // Never fall back on auth, quota, rate-limit, user confirmation, cancel, or timeout errors.
    for never in [
        "not authenticated",
        "unauthorized",
        "forbidden",
        "quota",
        "rate limit",
        "too many requests",
        "credit balance",
        "confirm",
        "cancelled",
        "canceled",
        "timeout",
        "timed out",
        "blocked by plugin",
        "paused",
    ] {
        if msg.contains(never) {
            return false;
        }
    }
    for code in ["401", "403", "429"] {
        if contains_whole_token(&msg, code) {
            return false;
        }
    }
    [
        "no rollout found",
        "no conversation found",
        "conversation not found",
        "session not found",
        "no session found",
        "unknown session",
        "thread not found",
        "no thread found",
        "unknown thread",
        "invalid session",
        "missing session",
        "failed to resume",
        "could not resume",
    ]
    .iter()
    .any(|needle| msg.contains(needle))
}

impl BotOrchestrator {
    pub fn session_list(
        &self,
        bot_slug: Option<&str>,
        state: Option<ProviderSessionState>,
        limit: usize,
    ) -> Result<Vec<ProviderSessionRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_provider_sessions(bot_slug, state, limit)?)
    }

    pub fn session_show(&self, session_id: &str) -> Result<SessionDetail, BotsError> {
        let db = self.home.open_db()?;
        let session = db
            .get_provider_session(session_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("session '{session_id}' not found")))?;
        let turns = db.list_provider_session_turns(session_id, true)?;
        Ok(SessionDetail { session, turns })
    }

    pub fn session_start(&self, req: &SessionStartRequest) -> Result<SessionDetail, BotsError> {
        validate_bot_slug(&req.bot_slug).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let bot = self.home.load_bot(&req.bot_slug)?;

        let provider = if let Some(ref p) = req.provider {
            canonicalize_session_provider(p)?
        } else if let Some(agent) = bot.agent {
            agent.as_str().to_string()
        } else if let Some(ref p) = bot.provider {
            canonicalize_session_provider(p)?
        } else {
            "router".to_string()
        };

        let bot_provider_canonical = bot
            .agent
            .map(|a| a.as_str().to_string())
            .or_else(|| bot.provider.clone());
        let same_provider_as_bot = bot_provider_canonical.as_deref() == Some(provider.as_str());

        // M10: Never inherit incompatible model/account across mismatched providers.
        let model = req
            .model
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| same_provider_as_bot.then(|| bot.model.clone()).flatten());
        let account_id = req
            .account_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                same_provider_as_bot
                    .then(|| bot.managed_account.clone())
                    .flatten()
            });
        let worktree_path = if let Some(ref wt) = req
            .worktree_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            let p = PathBuf::from(wt);
            if !p.is_dir() {
                return Err(BotsError::InvalidArg(format!(
                    "session --worktree '{}' does not exist or is not a directory",
                    p.display()
                )));
            }
            std::fs::canonicalize(&p)
                .unwrap_or(p)
                .to_string_lossy()
                .to_string()
        } else {
            bot.workspace.clone()
        };

        let session_id = format!("sess_{}", random_hex(6)?);
        // H2: Never fabricate native_session_id; capture only real provider IDs (or caller override).
        let native_sid = req
            .native_session_id
            .clone()
            .filter(|s| !s.trim().is_empty());
        let phost = PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                PluginHookEvent::OnSessionEvent,
                json!({ "action": "start", "session_id": session_id, "bot": req.bot_slug, "provider": provider }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_session_event hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "session start blocked by plugin hook: {reason}"
            )));
        }

        let ts = now_iso();
        let rec = ProviderSessionRecord {
            id: session_id.clone(),
            bot_slug: req.bot_slug.clone(),
            parent_bot_slug: Some(req.bot_slug.clone()),
            provider: provider.clone(),
            model,
            account_id,
            worktree_path,
            native_session_id: native_sid,
            state: ProviderSessionState::Active,
            turn_count: 0,
            live_preamble_delivered: false,
            parent_session_id: None,
            compacted_summary: None,
            capabilities_json: build_session_capabilities_json(&provider),
            created_at: ts.clone(),
            updated_at: ts,
            stopped_at: None,
        };
        let db = self.home.open_db()?;
        db.insert_provider_session(&rec)?;
        if let Some(ref rule) = req.pinned_rule {
            let clean = redact_secrets_and_pii(rule.trim()).text;
            if !clean.is_empty() {
                let _ = db.append_provider_session_turn(
                    &session_id,
                    "system",
                    &clean,
                    true,
                    None,
                    None,
                )?;
            }
        }
        drop(db);

        // L8: Roll back newly created session if initial prompt fails (no orphan row).
        if let Some(ref prompt) = req.initial_prompt {
            if !prompt.trim().is_empty() {
                if let Err(err) = self.session_send(&SessionSendRequest {
                    session_id: session_id.clone(),
                    prompt: prompt.clone(),
                    pinned: false,
                    dispatch_id: None,
                    confirm_owner: req.confirm_owner,
                    dry_run: req.dry_run,
                }) {
                    if let Ok(db) = self.home.open_db() {
                        let _ = db.delete_provider_session(&session_id);
                    }
                    return Err(err);
                }
            }
        }
        self.session_show(&session_id)
    }

    pub fn session_send(&self, req: &SessionSendRequest) -> Result<SessionSendResult, BotsError> {
        let prompt_clean = req.prompt.trim();
        if prompt_clean.is_empty() {
            return Err(BotsError::InvalidArg("prompt must not be empty".into()));
        }
        let db = self.home.open_db()?;
        let session = db.get_provider_session(&req.session_id)?.ok_or_else(|| {
            BotsError::InvalidArg(format!("session '{}' not found", req.session_id))
        })?;
        if session.state == ProviderSessionState::Stopped {
            return Err(BotsError::InvalidArg(format!(
                "session '{}' is stopped; run `jeo-bot session resume {}` first",
                session.id, session.id
            )));
        }
        let existing_turns = db.list_provider_session_turns(&session.id, false)?;
        let memory_snapshot_before = if !req.dry_run {
            self.home
                .read_memory_md_lines(&session.bot_slug)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let pre_compaction_watermark = jeo_bot_store::SessionCompactionWatermark {
            compacted_turn_count: db.count_compacted_provider_session_turns(&session.id)?,
            compacted_summary: session.compacted_summary.clone(),
            was_compacted_state: session.state == ProviderSessionState::Compacted,
            had_native_session_id: session
                .native_session_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
        };
        drop(db);

        // Plugin v2 before_turn hook (fail-closed if plugin denies or onError: deny)
        let redacted_for_hook = redact_secrets_and_pii(prompt_clean).text;
        let phost = PluginHost::new(self.home.clone());
        let hook_rep = phost
            .dispatch_hook(
                PluginHookEvent::BeforeTurn,
                json!({
                    "session_id": session.id,
                    "bot": session.bot_slug,
                    "provider": session.provider,
                    "prompt": redacted_for_hook,
                }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hook_rep.allowed {
            let reason = hook_rep
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "session turn blocked by plugin before_turn hook: {reason}"
            )));
        }
        // R2-H3 + R2-M8: Only replace prompt sent to provider if a hook explicitly rewrote it.
        let prompt_for_provider: String = hook_rep
            .payload
            .get("prompt")
            .and_then(serde_json::Value::as_str)
            .filter(|rewritten| !hook_rep.outcomes.is_empty() && *rewritten != redacted_for_hook)
            .map(str::to_string)
            .unwrap_or_else(|| prompt_clean.to_string());

        // Build full seeded history from compacted summary + active turns (used on fresh start,
        // fallback from stale native session, or non-native-resume providers).
        let mut full_history = Vec::new();
        if let Some(ref summary) = session.compacted_summary {
            if !summary.trim().is_empty() {
                full_history.push(ChatMessage {
                    role: "system".to_string(),
                    content: summary.clone(),
                    parts: Vec::new(),
                    tool_calls: Vec::new(),
                    tool_call_id: None,
                });
            }
        }
        for t in &existing_turns {
            let role = match t.role.as_str() {
                "assistant" => "assistant",
                "system" => "system",
                _ => "user",
            };
            full_history.push(ChatMessage {
                role: role.to_string(),
                content: t.content.clone(),
                parts: Vec::new(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            });
        }

        let agent_opt = CliAgentKind::from_str(&session.provider).ok();
        let is_cli_native_resume =
            matches!(agent_opt, Some(CliAgentKind::Claude | CliAgentKind::Codex))
                && session
                    .native_session_id
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty());

        // R3-M2 + R4-L2: When attaching to an external native session ID with zero prior LIVE
        // dialogue turns (ignoring dry-run turns), deliver pinned rules and any existing summary
        // inside the user prompt preamble on the first live turn.
        let has_prior_dialogue = existing_turns
            .iter()
            .any(|t| !t.is_dry_run && (t.role == "user" || t.role == "assistant"));
        let is_first_attached_native_turn = !session.live_preamble_delivered
            && !has_prior_dialogue
            && session
                .native_session_id
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
        let attached_rules_preamble = if is_first_attached_native_turn {
            let mut sections: Vec<String> = Vec::new();
            if let Some(ref summary) = session.compacted_summary {
                let s = summary.trim();
                if !s.is_empty() {
                    sections.push(format!("[Session Summary]\n{s}"));
                }
            }
            let pinned_lines: Vec<String> = existing_turns
                .iter()
                .filter(|t| t.pinned || t.role == "system")
                .map(|t| format!("- {}", t.content.trim()))
                .filter(|l| l.len() > 2)
                .collect();
            if !pinned_lines.is_empty() {
                sections.push(format!("[Pinned Rules]\n{}", pinned_lines.join("\n")));
            }
            (!sections.is_empty()).then(|| sections.join("\n\n"))
        } else {
            None
        };

        // R2-M9: Do NOT replay full prior history when resuming a live native CLI session.
        // ACP adapters receive both `fresh_prompt` and `resume_prompt` and pick automatically.
        let mut ask_opts = AskOptions {
            dry_run: req.dry_run,
            model: session.model.clone(),
            managed_account: session.account_id.clone(),
            workspace_override: PathBuf::from(&session.worktree_path)
                .is_dir()
                .then(|| PathBuf::from(&session.worktree_path)),
            confirm_owner: req.confirm_owner,
            history: if is_cli_native_resume {
                Vec::new()
            } else {
                full_history.clone()
            },
            persistent_session: true,
            resume_session_id: session.native_session_id.clone(),
            resume_rules_preamble: attached_rules_preamble,
            skip_plugin_turn_hooks: true,
            session_id: Some(session.id.clone()),
            ..Default::default()
        };
        if let Some(agent) = agent_opt {
            ask_opts.agent = Some(agent);
            ask_opts.provider = ProviderKind::from_str(agent.provider_name()).ok();
        } else if let Ok(pk) = ProviderKind::from_str(&session.provider) {
            ask_opts.provider = Some(pk);
        }

        let scrubbed_prompt = redact_secrets_and_pii(&prompt_for_provider).text;
        let mut replaced_native_id = false;
        let (reply_text, captured_native_id) = if req.dry_run {
            (
                format!(
                    "[session:{} native:{} provider:{} turn:{}] {}",
                    session.id,
                    session.native_session_id.as_deref().unwrap_or("-"),
                    session.provider,
                    session.turn_count + 1,
                    scrubbed_prompt
                ),
                None,
            )
        } else {
            let resp = match self.ask(&session.bot_slug, &prompt_for_provider, &ask_opts) {
                Ok(r) => r,
                Err(err)
                    if is_cli_native_resume
                        && is_stale_native_session_error(
                            &err,
                            session.native_session_id.as_deref(),
                        ) =>
                {
                    // R2-M3 + R3-M1: Expired/missing Claude or Codex native session -> fall back ONCE
                    // to a fresh session seeded with pinned rules, summary, and full history.
                    let mut fallback_opts = ask_opts.clone();
                    fallback_opts.resume_session_id = None;
                    fallback_opts.resume_rules_preamble = None;
                    fallback_opts.history = full_history;
                    replaced_native_id = true;
                    self.ask(&session.bot_slug, &prompt_for_provider, &fallback_opts)?
                }
                Err(err) => return Err(err),
            };
            // H14: Never record a confirmation-required gate prompt as a completed assistant turn.
            if resp.needs_confirm {
                return Err(BotsError::InvalidArg(format!(
                    "confirmation required before running turn: {}",
                    resp.text
                )));
            }
            (
                redact_secrets_and_pii(&resp.text).text,
                resp.native_session_id,
            )
        };

        let db = self.home.open_db()?;
        let (user_turn, assistant_turn) = db.append_provider_session_turn_pair(
            &session.id,
            &scrubbed_prompt,
            req.pinned,
            &reply_text,
            req.dispatch_id.as_deref(),
            captured_native_id.as_deref(),
            replaced_native_id,
            Some(&pre_compaction_watermark),
            req.dry_run,
        )?;
        let updated = db.get_provider_session(&session.id)?.unwrap_or(session);
        drop(db);

        if !req.dry_run {
            let _ = self.reconcile_memory_md_on_turn_end(
                &updated.bot_slug,
                &memory_snapshot_before,
                prompt_clean,
            );
        }
        let _ = phost.dispatch_hook(
            PluginHookEvent::AfterTurn,
            json!({
                "session_id": updated.id,
                "bot": updated.bot_slug,
                "turn_count": updated.turn_count,
                "dispatch_id": req.dispatch_id,
            }),
        );

        Ok(SessionSendResult {
            session: updated,
            user_turn,
            assistant_turn,
            reply_text,
            dry_run: req.dry_run,
        })
    }

    pub fn session_resume(&self, session_id: &str) -> Result<ProviderSessionRecord, BotsError> {
        let db = self.home.open_db()?;
        let rec = db
            .get_provider_session(session_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("session '{session_id}' not found")))?;
        drop(db);
        // R2-H3: Enforce on_session_event hook BEFORE mutating state.
        let phost = PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                PluginHookEvent::OnSessionEvent,
                json!({ "action": "resume", "session_id": rec.id }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_session_event hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "session resume blocked: {reason}"
            )));
        }
        let db = self.home.open_db()?;
        db.update_provider_session_state(
            session_id,
            ProviderSessionState::Active,
            rec.native_session_id.as_deref(),
        )?;
        let updated = db.get_provider_session(session_id)?.unwrap_or(rec);
        Ok(updated)
    }

    pub fn session_stop(&self, session_id: &str) -> Result<ProviderSessionRecord, BotsError> {
        let db = self.home.open_db()?;
        let rec = db
            .get_provider_session(session_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("session '{session_id}' not found")))?;
        drop(db);
        // R2-H3: Enforce on_session_event hook BEFORE mutating state.
        let phost = PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                PluginHookEvent::OnSessionEvent,
                json!({ "action": "stop", "session_id": rec.id }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_session_event hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "session stop blocked: {reason}"
            )));
        }
        let db = self.home.open_db()?;
        db.update_provider_session_state(
            session_id,
            ProviderSessionState::Stopped,
            rec.native_session_id.as_deref(),
        )?;
        let updated = db.get_provider_session(session_id)?.unwrap_or(rec);
        Ok(updated)
    }

    pub fn session_fork(
        &self,
        parent_session_id: &str,
        initial_prompt: Option<&str>,
        dry_run: bool,
    ) -> Result<SessionDetail, BotsError> {
        let db = self.home.open_db()?;
        let parent = db.get_provider_session(parent_session_id)?.ok_or_else(|| {
            BotsError::InvalidArg(format!("session '{parent_session_id}' not found"))
        })?;
        let parent_turns = db.list_provider_session_turns(parent_session_id, false)?;
        drop(db);

        let child_id = format!("sess_{}", random_hex(6)?);
        // R2-H3: Enforce on_session_event hook BEFORE inserting child session.
        let phost = PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                PluginHookEvent::OnSessionEvent,
                json!({ "action": "fork", "parent_session_id": parent_session_id, "child_session_id": child_id }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_session_event hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "session fork blocked: {reason}"
            )));
        }

        let ts = now_iso();
        let child = ProviderSessionRecord {
            id: child_id.clone(),
            bot_slug: parent.bot_slug.clone(),
            parent_bot_slug: parent
                .parent_bot_slug
                .clone()
                .or_else(|| Some(parent.bot_slug.clone())),
            provider: parent.provider.clone(),
            model: parent.model.clone(),
            account_id: parent.account_id.clone(),
            worktree_path: parent.worktree_path.clone(),
            // R2-H2: Never copy parent's native session ID or derive from turn refs;
            // the child acquires its own real provider session on its next live turn.
            native_session_id: None,
            state: ProviderSessionState::Active,
            turn_count: 0,
            live_preamble_delivered: false,
            parent_session_id: Some(parent.id.clone()),
            compacted_summary: parent.compacted_summary.clone(),
            capabilities_json: parent.capabilities_json.clone(),
            created_at: ts.clone(),
            updated_at: ts,
            stopped_at: None,
        };
        let db = self.home.open_db()?;
        db.insert_provider_session(&child)?;
        for t in &parent_turns {
            let _ = db.append_provider_session_turn(
                &child_id,
                &t.role,
                &t.content,
                t.pinned,
                t.dispatch_id.as_deref(),
                None,
            )?;
        }
        drop(db);

        if let Some(p) = initial_prompt.filter(|s| !s.trim().is_empty()) {
            let _ = self.session_send(&SessionSendRequest {
                session_id: child_id.clone(),
                prompt: p.to_string(),
                pinned: false,
                dispatch_id: None,
                confirm_owner: false,
                dry_run,
            })?;
        }
        self.session_show(&child_id)
    }

    /// Compacts older unpinned turns via Jev `PruneContext` (when enabled) or deterministic
    /// pinned-invariant fallback, strictly keeping ALL `pinned == true` and `system` turns intact.
    pub fn session_compact(
        &self,
        session_id: &str,
        keep_recent: usize,
    ) -> Result<SessionCompactResult, BotsError> {
        let db = self.home.open_db()?;
        let session = db
            .get_provider_session(session_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("session '{session_id}' not found")))?;
        let active_turns = db.list_provider_session_turns(session_id, false)?;
        drop(db);

        // R2-H3: Enforce on_session_event hook BEFORE compacting session.
        let phost = PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                PluginHookEvent::OnSessionEvent,
                json!({ "action": "compact", "session_id": session.id, "keep_recent": keep_recent }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_session_event hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "session compact blocked: {reason}"
            )));
        }

        let pinned_count = active_turns
            .iter()
            .filter(|t| t.pinned || t.role == "system")
            .count();
        let unpinned: Vec<&ProviderSessionTurn> = active_turns
            .iter()
            .filter(|t| !t.pinned && t.role != "system")
            .collect();

        if unpinned.len() <= keep_recent {
            return Ok(SessionCompactResult {
                session,
                compacted_turns: 0,
                pinned_preserved: pinned_count,
                kept_turns: active_turns.len(),
                used_jev_prune: false,
                summary: "nothing to compact".to_string(),
            });
        }

        let candidate_count = unpinned.len() - keep_recent;
        let candidates: Vec<&ProviderSessionTurn> = unpinned[..candidate_count].to_vec();

        // Try Jev PruneContext when configured; strictly preserve pinned invariants in both paths.
        let mut used_jev_prune = false;
        let mut drop_ids: Vec<u64> = candidates.iter().map(|t| t.id).collect();
        if let Ok(jev_cfg) = self.load_jev_config() {
            let mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::PruneContext);
            if mode != JevRuntimeMode::Off {
                if let Some(router) = self.build_jev_router(&jev_cfg) {
                    let blocks: Vec<ContextBlock> = active_turns
                        .iter()
                        .map(|t| ContextBlock {
                            id: t.id.to_string(),
                            kind: if t.pinned || t.role == "system" {
                                PruneBlockKind::UserRule
                            } else {
                                PruneBlockKind::RoomHistory
                            },
                            pinned: t.pinned || t.role == "system",
                            text: t.content.clone(),
                        })
                        .collect();
                    let budget = blocks.iter().map(|b| b.text.len()).sum::<usize>() / 2;
                    let out = jev_prune_context(
                        &router,
                        &blocks,
                        budget.max(128),
                        "session compaction preserving pinned rules and recent turns",
                        &session.id,
                        mode == JevRuntimeMode::Enforce,
                        Instant::now() + Duration::from_millis(1500),
                    );
                    if !out.fallback_used && !out.rejected_unsafe_prune {
                        used_jev_prune = true;
                        let candidate_set: std::collections::BTreeSet<String> =
                            candidates.iter().map(|t| t.id.to_string()).collect();
                        let jev_dropped: Vec<u64> = out
                            .dropped_ids
                            .iter()
                            .filter(|id| candidate_set.contains(*id))
                            .filter_map(|id| id.parse::<u64>().ok())
                            .collect();
                        if !jev_dropped.is_empty() {
                            drop_ids = jev_dropped;
                        }
                    }
                }
            }
        }

        let dropped_turns: Vec<&ProviderSessionTurn> = candidates
            .into_iter()
            .filter(|t| drop_ids.contains(&t.id))
            .collect();
        let new_chunk = deterministic_compaction_summary(&dropped_turns);
        let merged_summary = match session.compacted_summary {
            Some(ref prev) if !prev.trim().is_empty() => format!("{prev}\n{new_chunk}"),
            _ => new_chunk,
        };

        let db = self.home.open_db()?;
        let compacted =
            db.mark_provider_session_turns_compacted(session_id, &drop_ids, &merged_summary)?;
        let updated = db.get_provider_session(session_id)?.unwrap_or(session);
        let kept_turns = db.list_provider_session_turns(session_id, false)?.len();
        drop(db);

        let phost = PluginHost::new(self.home.clone());
        let _ = phost.dispatch_hook(
            PluginHookEvent::OnSessionEvent,
            json!({
                "action": "compact",
                "session_id": updated.id,
                "compacted_turns": compacted,
                "pinned_preserved": pinned_count,
                "used_jev_prune": used_jev_prune
            }),
        );

        Ok(SessionCompactResult {
            session: updated,
            compacted_turns: compacted,
            pinned_preserved: pinned_count,
            kept_turns,
            used_jev_prune,
            summary: merged_summary,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_store::BotHome;
    use jeo_bot_types::AccessMode;
    use std::fs;

    #[test]
    fn session_lifecycle_multiturn_fork_compact_and_provider_targeting() {
        let base = std::env::temp_dir().join(format!("jeo-sess-{}", random_hex(5).unwrap()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home);
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Alpha".into(),
            slug: Some("alpha".into()),
            description: Some("test".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws.clone(),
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

        // Start session with pinned invariant rule (H2: dry-run never fabricates native_session_id)
        let started = orch
            .session_start(&SessionStartRequest {
                bot_slug: "alpha".into(),
                provider: Some("codex".into()),
                model: Some("gpt-5-codex".into()),
                account_id: None,
                worktree_path: Some(ws.to_string_lossy().to_string()),
                native_session_id: None,
                initial_prompt: Some("first message".into()),
                pinned_rule: Some("INVARIANT: never delete prod".into()),
                confirm_owner: false,
                dry_run: true,
            })
            .unwrap();
        let sid = started.session.id.clone();
        assert_eq!(started.session.native_session_id, None);
        assert_eq!(started.session.provider, "codex");
        assert_eq!(started.session.turn_count, 3); // pinned + user + assistant

        // Explicit real native_session_id is preserved verbatim across multi-turn sends
        let real_nat_sess = orch
            .session_start(&SessionStartRequest {
                bot_slug: "alpha".into(),
                provider: Some("claude".into()),
                model: None,
                account_id: None,
                worktree_path: Some(ws.to_string_lossy().to_string()),
                native_session_id: Some("real-thread-42".into()),
                initial_prompt: Some("hello".into()),
                pinned_rule: None,
                confirm_owner: false,
                dry_run: true,
            })
            .unwrap();
        assert_eq!(
            real_nat_sess.session.native_session_id.as_deref(),
            Some("real-thread-42")
        );
        let rnat_t2 = orch
            .session_send(&SessionSendRequest {
                session_id: real_nat_sess.session.id.clone(),
                prompt: "follow up".into(),
                pinned: false,
                dispatch_id: None,
                confirm_owner: false,
                dry_run: true,
            })
            .unwrap();
        assert_eq!(
            rnat_t2.session.native_session_id.as_deref(),
            Some("real-thread-42")
        );
        assert_ne!(
            rnat_t2.user_turn.native_turn_ref,
            rnat_t2.assistant_turn.native_turn_ref
        );

        // R2-H2: Fork and fork-of-fork of a session with a real native_session_id MUST NOT inherit
        // `real-thread-42` or derive `real-thread-42:t0`.
        let rnat_fork = orch
            .session_fork(&real_nat_sess.session.id, Some("child turn"), true)
            .unwrap();
        assert_eq!(rnat_fork.session.native_session_id, None);
        assert!(rnat_fork
            .session
            .capabilities_json
            .contains("\"fork\":\"copy\""));
        let rnat_fork2 = orch
            .session_fork(&rnat_fork.session.id, None, true)
            .unwrap();
        assert_eq!(rnat_fork2.session.native_session_id, None);

        // R2-M9: Compaction clears native_session_id so the next turn starts a fresh provider thread.
        let rnat_comp = orch.session_compact(&real_nat_sess.session.id, 1).unwrap();
        assert_eq!(rnat_comp.session.native_session_id, None);

        // R2-M4: Concurrent stop is preserved when an in-flight turn commits.
        let race_sess = orch
            .session_start(&SessionStartRequest {
                bot_slug: "alpha".into(),
                provider: Some("codex".into()),
                model: None,
                account_id: None,
                worktree_path: Some(ws.to_string_lossy().to_string()),
                native_session_id: None,
                initial_prompt: None,
                pinned_rule: None,
                confirm_owner: false,
                dry_run: true,
            })
            .unwrap();
        let stopped_race = orch.session_stop(&race_sess.session.id).unwrap();
        let db_race = orch.home.open_db().unwrap();
        let _ = db_race
            .append_provider_session_turn_pair(
                &race_sess.session.id,
                "in-flight u",
                false,
                "in-flight a",
                None,
                Some("new-tid"),
                false,
                None,
                false,
            )
            .unwrap();
        let after_race = db_race
            .get_provider_session(&race_sess.session.id)
            .unwrap()
            .unwrap();
        assert_eq!(after_race.state, ProviderSessionState::Stopped);
        assert_eq!(after_race.stopped_at, stopped_race.stopped_at);
        drop(db_race);

        // L8: invalid worktree fails cleanly without leaving an orphan session
        let count_before_fail = orch.session_list(Some("alpha"), None, 50).unwrap().len();
        assert!(orch
            .session_start(&SessionStartRequest {
                bot_slug: "alpha".into(),
                provider: Some("codex".into()),
                model: None,
                account_id: None,
                worktree_path: Some(base.join("does-not-exist").to_string_lossy().to_string()),
                native_session_id: None,
                initial_prompt: None,
                pinned_rule: None,
                confirm_owner: false,
                dry_run: true,
            })
            .is_err());
        assert_eq!(
            orch.session_list(Some("alpha"), None, 50).unwrap().len(),
            count_before_fail
        );

        // Multi-turn send reuses SAME session ID without fabricating native_session_id
        let t2 = orch
            .session_send(&SessionSendRequest {
                session_id: sid.clone(),
                prompt: "second message".into(),
                pinned: false,
                dispatch_id: None,
                confirm_owner: false,
                dry_run: true,
            })
            .unwrap();
        assert_eq!(t2.session.id, sid);
        assert_eq!(t2.session.native_session_id, None);
        assert_eq!(t2.session.turn_count, 5);

        let t3 = orch
            .session_send(&SessionSendRequest {
                session_id: sid.clone(),
                prompt: "third message".into(),
                pinned: false,
                dispatch_id: None,
                confirm_owner: false,
                dry_run: true,
            })
            .unwrap();
        assert_eq!(t3.session.turn_count, 7);

        // Fork preserves parent_session_id and history
        let forked = orch
            .session_fork(&sid, Some("forked follow-up"), true)
            .unwrap();
        assert_eq!(
            forked.session.parent_session_id.as_deref(),
            Some(sid.as_str())
        );
        assert_eq!(forked.session.turn_count, 9);

        // Compact preserves pinned invariant turn verbatim
        let comp = orch.session_compact(&sid, 2).unwrap();
        assert_eq!(comp.pinned_preserved, 1);
        assert!(comp.compacted_turns >= 2);
        let detail_after = orch.session_show(&sid).unwrap();
        assert!(detail_after
            .turns
            .iter()
            .any(|t| t.pinned && !t.compacted && t.content.contains("INVARIANT")));

        // Stop blocks send and orch mail (M11) until resumed; resume clears stopped_at (L3)
        let stopped = orch.session_stop(&sid).unwrap();
        assert_eq!(stopped.state, ProviderSessionState::Stopped);
        assert!(stopped.stopped_at.is_some());
        assert!(orch
            .session_send(&SessionSendRequest {
                session_id: sid.clone(),
                prompt: "after stop".into(),
                pinned: false,
                dispatch_id: None,
                confirm_owner: false,
                dry_run: true,
            })
            .is_err());
        assert!(orch
            .orch_mail_send(&crate::MailSendRequest {
                run_id: None,
                task_id: None,
                dispatch_id: None,
                item_id: None,
                thread_id: None,
                reply_to_id: None,
                from_addr: "coordinator".into(),
                to_addr: format!("session:{sid}"),
                kind: jeo_bot_types::AgentMailKind::Handoff,
                priority: jeo_bot_types::MailPriority::Normal,
                subject: "Blocked".into(),
                body: "should fail".into(),
                payload_json: Some(r#"{"dry_run":true}"#.into()),
                chat: None,
            })
            .is_err());
        let resumed = orch.session_resume(&sid).unwrap();
        assert_eq!(resumed.state, ProviderSessionState::Active);
        assert_eq!(resumed.stopped_at, None);

        // Multi-provider canonicalization & per-bot independent targeting (M10 clears stale model)
        for p in [
            "agy", "claude", "codex", "jeo", "kimi", "openai", "ollama", "lmstudio", "vllm",
            "router",
        ] {
            assert!(canonicalize_session_provider(p).is_ok(), "{p}");
        }
        assert!(canonicalize_session_provider("totally-bogus-provider").is_err());

        let switched = orch
            .bot_set_provider("alpha", "agy", Some("gemini-2.5-pro"), None)
            .unwrap();
        assert_eq!(switched.agent, Some(CliAgentKind::Agy));
        assert_eq!(switched.model.as_deref(), Some("gemini-2.5-pro"));
        let switched_reset = orch.bot_set_provider("alpha", "codex", None, None).unwrap();
        assert_eq!(switched_reset.agent, Some(CliAgentKind::Codex));
        assert_eq!(switched_reset.model, None);
        assert_eq!(switched_reset.managed_account, None);
        let switched_api = orch
            .bot_set_provider("alpha", "ollama", Some("qwen3:8b"), None)
            .unwrap();
        assert_eq!(switched_api.agent, None);
        assert_eq!(switched_api.provider.as_deref(), Some("ollama"));

        // Orchestrator dispatch directly into existing persistent session
        let wrk = orch
            .orch_worker_start(&crate::WorkerStartRequest {
                bot_slug: "alpha".into(),
                command: "echo unused".into(),
                worktree_path: ws.to_string_lossy().to_string(),
                prompt: Some("orch task turn".into()),
                session_id: Some(sid.clone()),
                dry_run: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(wrk.state, jeo_bot_types::WorkerDispatchState::Succeeded);
        assert_eq!(orch.session_show(&sid).unwrap().session.turn_count, 9);

        // Orchestrator mail directly to session:<id>
        let mail = orch
            .orch_mail_send(&crate::MailSendRequest {
                run_id: None,
                task_id: None,
                dispatch_id: Some(wrk.id),
                item_id: None,
                thread_id: None,
                reply_to_id: None,
                from_addr: "coordinator".into(),
                to_addr: format!("session:{sid}"),
                kind: jeo_bot_types::AgentMailKind::Handoff,
                priority: jeo_bot_types::MailPriority::High,
                subject: "Continue".into(),
                body: "orchestrated follow-up".into(),
                payload_json: Some(r#"{"dry_run":true}"#.into()),
                chat: None,
            })
            .unwrap();
        assert_eq!(mail.resolved_targets, vec![format!("session:{sid}")]);
        assert_eq!(orch.session_show(&sid).unwrap().session.turn_count, 11);

        // R3-L2: Compacting a session while a turn is in flight preserves native_session_id = None
        // and state = Compacted even when the slow turn returns the old native ID.
        let cmp_race = orch
            .session_start(&SessionStartRequest {
                bot_slug: "alpha".into(),
                provider: Some("codex".into()),
                model: None,
                account_id: None,
                worktree_path: Some(ws.to_string_lossy().to_string()),
                native_session_id: Some("old-native-tid".into()),
                initial_prompt: Some("seed turn".into()),
                pinned_rule: Some("KEEP_ME".into()),
                confirm_owner: false,
                dry_run: true,
            })
            .unwrap();
        let cmp_db = orch.home.open_db().unwrap();
        let wm = jeo_bot_store::SessionCompactionWatermark {
            compacted_turn_count: cmp_db
                .count_compacted_provider_session_turns(&cmp_race.session.id)
                .unwrap(),
            compacted_summary: cmp_race.session.compacted_summary.clone(),
            was_compacted_state: cmp_race.session.state == ProviderSessionState::Compacted,
            had_native_session_id: true,
        };
        drop(cmp_db);
        let _ = orch.session_compact(&cmp_race.session.id, 0).unwrap();
        let cmp_db = orch.home.open_db().unwrap();
        let _ = cmp_db
            .append_provider_session_turn_pair(
                &cmp_race.session.id,
                "slow u",
                false,
                "slow a",
                None,
                Some("old-native-tid"),
                false,
                Some(&wm),
                false,
            )
            .unwrap();
        let after_cmp_race = cmp_db
            .get_provider_session(&cmp_race.session.id)
            .unwrap()
            .unwrap();
        assert_eq!(after_cmp_race.native_session_id, None);
        assert_eq!(after_cmp_race.state, ProviderSessionState::Compacted);
        drop(cmp_db);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r4_l2_dry_run_turn1_does_not_suppress_pinned_rule_on_first_live_turn() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-r4l2-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        let bin_dir = base.join("bin");
        let cap_file = base.join("captures.log");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&bin_dir).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let stub = bin_dir.join("claude");
            let script = format!(
                r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.354"; exit 0; fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then printf '{{"loggedIn":true,"authMethod":"claude.ai"}}\n'; exit 0; fi
INPUT=$(cat)
printf '%s\n---TURN---\n' "$INPUT" >> "{}"
printf '{{"is_error":false,"result":"OK","session_id":"ext-sess-1"}}\n'
"#,
                cap_file.display()
            );
            fs::write(&stub, script).unwrap();
            let mut perms = fs::metadata(&stub).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&stub, perms).unwrap();

            let bins = jeo_bot_ai::AgentBinaryOverrides::default()
                .with_bin(CliAgentKind::Claude, stub.to_string_lossy().to_string());
            let orch =
                BotOrchestrator::new(BotHome::new(base.join("home"))).with_binary_overrides(bins);
            orch.create_bot(crate::CreateBotParams {
                name: "r4bot".into(),
                slug: Some("r4bot".into()),
                description: Some("r4".into()),
                access_mode: jeo_bot_types::AccessMode::Readonly,
                workspace: ws.clone(),
                model: None,
                provider: Some("claude-cli".into()),
                agent: Some(CliAgentKind::Claude),
                role: Some(jeo_bot_types::AgentRole::Chat),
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

            let started = orch
                .session_start(&SessionStartRequest {
                    bot_slug: "r4bot".into(),
                    provider: Some("claude".into()),
                    model: None,
                    account_id: None,
                    worktree_path: Some(ws.to_string_lossy().to_string()),
                    native_session_id: Some("ext-sess-1".into()),
                    initial_prompt: None,
                    pinned_rule: Some("PINNED_R4L2_SENTINEL".into()),
                    confirm_owner: false,
                    dry_run: true,
                })
                .unwrap();

            // Dry-run Turn 1 must NOT mark live_preamble_delivered.
            let dr = orch
                .session_send(&SessionSendRequest {
                    session_id: started.session.id.clone(),
                    prompt: "dry check".into(),
                    pinned: false,
                    dispatch_id: None,
                    confirm_owner: false,
                    dry_run: true,
                })
                .unwrap();
            assert!(!dr.session.live_preamble_delivered);
            assert!(dr.user_turn.is_dry_run);

            // First LIVE turn MUST still carry PINNED_R4L2_SENTINEL!
            let live1 = orch
                .session_send(&SessionSendRequest {
                    session_id: started.session.id.clone(),
                    prompt: "first live".into(),
                    pinned: false,
                    dispatch_id: None,
                    confirm_owner: false,
                    dry_run: false,
                })
                .unwrap();
            assert!(live1.session.live_preamble_delivered);

            // Second LIVE turn must NOT duplicate PINNED_R4L2_SENTINEL!
            let _live2 = orch
                .session_send(&SessionSendRequest {
                    session_id: started.session.id.clone(),
                    prompt: "second live".into(),
                    pinned: false,
                    dispatch_id: None,
                    confirm_owner: false,
                    dry_run: false,
                })
                .unwrap();

            let captured = fs::read_to_string(&cap_file).unwrap_or_default();
            let turns: Vec<&str> = captured
                .split("---TURN---")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            assert_eq!(
                turns.len(),
                2,
                "expected exactly 2 live turns after dry-run: {captured}"
            );
            assert!(
                turns[0].contains("PINNED_R4L2_SENTINEL") && turns[0].contains("first live"),
                "first live turn missed pinned rule after dry-run: {captured}"
            );
            assert!(
                turns[1].contains("second live") && !turns[1].contains("PINNED_R4L2_SENTINEL"),
                "second live turn duplicated pinned rule: {captured}"
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r3_m1_stale_session_matching_handles_real_codex_and_uuid_status_digits() {
        let codex_err = BotsError::InvalidArg(
            "Error: thread/resume: thread/resume failed: no rollout found for thread id 0199a401-1234-4567-89ab-cdef01234567 (code -32600)".into(),
        );
        assert!(is_stale_native_session_error(
            &codex_err,
            Some("0199a401-1234-4567-89ab-cdef01234567")
        ));
        let claude_401 = BotsError::InvalidArg(
            "No conversation found with session ID: 0199a401-1234-4567-89ab-cdef01234567".into(),
        );
        assert!(is_stale_native_session_error(
            &claude_401,
            Some("0199a401-1234-4567-89ab-cdef01234567")
        ));
        for hex_code in ["403", "429"] {
            let sid = format!("0199a{hex_code}-1234-4567-89ab-cdef01234567");
            let e = BotsError::InvalidArg(format!("No conversation found with session ID: {sid}"));
            assert!(is_stale_native_session_error(&e, Some(&sid)), "{sid}");
        }
        for fatal in [
            "HTTP 401 Unauthorized",
            "403 Forbidden: no session found",
            "429 Too Many Requests: thread not found",
            "insufficient quota for model",
            "request cancelled by user",
        ] {
            let e = BotsError::InvalidArg(fatal.into());
            assert!(
                !is_stale_native_session_error(&e, Some("0199a401-1234-4567-89ab-cdef01234567")),
                "must not fall back on: {fatal}"
            );
        }
    }
}
