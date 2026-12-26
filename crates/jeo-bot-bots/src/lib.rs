#![forbid(unsafe_code)]

use chrono::{DateTime, TimeZone, Utc};
use jeo_bot_agent::{assemble_secretary_prompt, AgentError};
use jeo_bot_ai::{AiError, AiRouter, ChatRequest, ChatResponse, ProviderKind};
use jeo_bot_mcp::{list_bot_mcp_summaries, McpError, McpServerSummary};
use jeo_bot_policy::{
    build_bot_child_env, effective_due_timestamp, extract_room_mentions, hash_normalized_output,
    is_exact_loopback_host, is_minute_bucket_fresh, is_never_read_import_path, is_quiet_reply,
    parse_http_url_host, plan_tick_batch, redact_secrets, scan_risk_findings, should_deliver,
    slugify_bot_name, transition_after_failure, CandidateJob, CronExpr, RiskFinding,
    CATCHUP_WINDOW_SECS, DEFAULT_MAX_CONSECUTIVE_FAILURES, DEFAULT_SCHEDULER_MAX_CONCURRENT,
    MIN_INTERVAL_MS,
};
use jeo_bot_store::{now_iso, BotHome, StopRoomResult, StoreError};
use jeo_bot_types::{
    AccessMode, BotConfig, DeliveryMode, HandoffStatus, MemoryEntry, RoomHandoff, RoomMessage,
    RoomState, ScheduleKind, ScheduleRule, ScheduleRun, ThinkingLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

pub const ROOM_LEASE_TTL_MS: i64 = 10 * 60 * 1_000;
pub const IMPORT_READ_MAX_BYTES: u64 = 512 * 1024;

#[derive(Debug, Error)]
pub enum BotsError {
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("agent error: {0}")]
    Agent(#[from] AgentError),
    #[error("ai error: {0}")]
    Ai(#[from] AiError),
    #[error("mcp error: {0}")]
    Mcp(#[from] McpError),
    #[error("cron error: {0}")]
    Cron(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("webhook error: {0}")]
    Webhook(String),
    #[error("bot '{0}' is paused")]
    BotPaused(String),
    #[error("invalid argument: {0}")]
    InvalidArg(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateBotParams {
    pub name: String,
    pub slug: Option<String>,
    pub description: Option<String>,
    pub access_mode: AccessMode,
    pub workspace: PathBuf,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub thinking: Option<ThinkingLevel>,
    pub template_id: Option<String>,
    pub soul: Option<String>,
    pub tools_allow: Option<Vec<String>>,
    pub skills_allow: Option<Vec<String>>,
    pub allow_mcp_in_readonly: bool,
}

#[derive(Debug, Clone, Default)]
pub struct EditBotParams {
    pub name: Option<String>,
    pub description: Option<String>,
    pub access_mode: Option<AccessMode>,
    pub workspace: Option<PathBuf>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub paused: Option<bool>,
    pub allow_mcp_in_readonly: Option<bool>,
    pub tools_allow: Option<Vec<String>>,
    pub skills_allow: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct AskOptions {
    pub dry_run: bool,
    pub provider: Option<ProviderKind>,
    pub model: Option<String>,
    pub mock_replies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomPostOutcome {
    pub human_message: RoomMessage,
    pub bot_messages: Vec<RoomMessage>,
    pub handoffs: Vec<RoomHandoff>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleTickReport {
    pub ran: usize,
    pub skipped_leased: usize,
    pub deferred: usize,
    pub runs: Vec<ScheduleRun>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSourceEntry {
    pub vendor: String,
    pub path: String,
    pub bot_slug: String,
    pub redacted_lines: usize,
    pub dropped_key_blocks: usize,
    pub scrubbed_urls: usize,
    pub skipped_files: Vec<String>,
    pub risk_findings: Vec<String>,
    pub imported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportReport {
    pub dry_run: bool,
    pub sources: Vec<ImportSourceEntry>,
    pub imported: Vec<String>,
}

pub fn starter_soul(template_id: &str, name: &str) -> String {
    match template_id {
        "coding-reviewer" => format!(
            "# {name}\nYou are a focused read-only code review secretary. Highlight bugs, security risks, and missing tests concisely.\n"
        ),
        "release-ops" => format!(
            "# {name}\nYou are a release operations secretary. Track release checklists, changelogs, CI checks, and rollback readiness.\n"
        ),
        "research-analyst" => format!(
            "# {name}\nYou are a research analyst secretary. Synthesize cited facts, trade-offs, and concise decision briefs.\n"
        ),
        "triage-assistant" => format!(
            "# {name}\nYou are a triage secretary. Classify incoming tasks by priority, owner, and concrete next action.\n"
        ),
        _ => format!(
            "# {name}\nYou are a helpful, disciplined SuperAgent secretary. Be concise, accurate, and protect user secrets.\n"
        ),
    }
}

pub struct BotOrchestrator {
    pub home: BotHome,
    ai: AiRouter,
}

impl BotOrchestrator {
    pub fn new(home: BotHome) -> Self {
        Self {
            home,
            ai: AiRouter::new(),
        }
    }

    pub fn init(&self) -> Result<(), BotsError> {
        Ok(self.home.init()?)
    }

    pub fn create_bot(&self, params: CreateBotParams) -> Result<BotConfig, BotsError> {
        let slug = params
            .slug
            .unwrap_or_else(|| slugify_bot_name(&params.name));
        let template_id = params
            .template_id
            .unwrap_or_else(|| "secretary".to_string());
        let soul = params
            .soul
            .unwrap_or_else(|| starter_soul(&template_id, &params.name));
        let ts = now_iso();
        let cfg = BotConfig {
            version: 1,
            slug,
            name: params.name,
            description: params.description.unwrap_or_default(),
            access_mode: params.access_mode,
            workspace: params.workspace.to_string_lossy().to_string(),
            model: params.model,
            provider: params.provider,
            thinking: params.thinking,
            tools_allow: params.tools_allow,
            skills_allow: params.skills_allow,
            allow_mcp_in_readonly: params.allow_mcp_in_readonly,
            paused: false,
            template_id: Some(template_id),
            imported_from: None,
            created_at: ts.clone(),
            updated_at: ts,
        };
        Ok(self.home.create_bot(&cfg, &soul)?)
    }

    pub fn list_bots(&self) -> Result<Vec<BotConfig>, BotsError> {
        Ok(self.home.list_bots()?)
    }

    pub fn show_bot(&self, slug: &str) -> Result<BotConfig, BotsError> {
        Ok(self.home.load_bot(slug)?)
    }

    pub fn edit_bot(&self, slug: &str, params: EditBotParams) -> Result<BotConfig, BotsError> {
        let mut bot = self.home.load_bot(slug)?;
        if let Some(v) = params.name {
            bot.name = v;
        }
        if let Some(v) = params.description {
            bot.description = v;
        }
        if let Some(v) = params.access_mode {
            bot.access_mode = v;
        }
        if let Some(v) = params.workspace {
            bot.workspace = v.to_string_lossy().to_string();
        }
        if let Some(v) = params.model {
            bot.model = Some(v);
        }
        if let Some(v) = params.provider {
            bot.provider = Some(v);
        }
        if let Some(v) = params.paused {
            bot.paused = v;
        }
        if let Some(v) = params.allow_mcp_in_readonly {
            bot.allow_mcp_in_readonly = v;
        }
        if let Some(v) = params.tools_allow {
            bot.tools_allow = Some(v);
        }
        if let Some(v) = params.skills_allow {
            bot.skills_allow = Some(v);
        }
        Ok(self.home.save_bot(&bot)?)
    }

    pub fn remove_bot(&self, slug: &str) -> Result<(), BotsError> {
        Ok(self.home.remove_bot(slug)?)
    }

    pub fn prepare_child_env(&self, slug: &str) -> BTreeMap<String, String> {
        let base: BTreeMap<String, String> = std::env::vars().collect();
        let mut extra = BTreeMap::new();
        extra.insert(
            "JEO_BOT_HOME".to_string(),
            Some(self.home.root.to_string_lossy().to_string()),
        );
        extra.insert(
            "JEO_BOTS_HOME".to_string(),
            Some(self.home.bots_dir().to_string_lossy().to_string()),
        );
        extra.insert("JEO_BOT_TURN_SLUG".to_string(), Some(slug.to_string()));
        build_bot_child_env(&base, &extra)
    }

    pub fn ask(
        &self,
        slug: &str,
        prompt: &str,
        opts: &AskOptions,
    ) -> Result<ChatResponse, BotsError> {
        let bot = self.home.load_bot(slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(slug.to_string()));
        }
        let system_prompt = assemble_secretary_prompt(&self.home, &bot, None)?;
        let provider = opts.provider.or_else(|| {
            bot.provider
                .as_deref()
                .and_then(|p| ProviderKind::from_str(p).ok())
        });
        let req = ChatRequest {
            bot_slug: bot.slug.clone(),
            system_prompt,
            user_prompt: prompt.to_string(),
            model: opts.model.clone().or_else(|| bot.model.clone()),
            provider,
            dry_run: opts.dry_run,
            mock_replies: opts.mock_replies.clone(),
        };
        let resp = self.ai.complete(&req)?;
        let db = self.home.open_db()?;
        let _ = db.append_audit_event(
            "bot",
            "ask",
            Some(&bot.slug),
            None,
            json!({ "provider": resp.provider.as_str(), "dry_run": resp.dry_run }),
        );
        Ok(resp)
    }

    pub fn room_create(
        &self,
        name: &str,
        members: &[String],
        max_hops: u32,
        max_turns: u32,
    ) -> Result<RoomState, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.create_room(name, members, max_hops, max_turns)?)
    }

    pub fn room_list(&self) -> Result<Vec<RoomState>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_rooms()?)
    }

    pub fn room_history(
        &self,
        room_id: &str,
        limit: usize,
    ) -> Result<(RoomState, Vec<RoomMessage>, Vec<RoomHandoff>), BotsError> {
        let db = self.home.open_db()?;
        let room = db.get_room(room_id)?;
        let messages = db.room_messages(room_id, limit)?;
        let handoffs = db.room_handoffs(room_id)?;
        Ok((room, messages, handoffs))
    }

    pub fn room_stop(&self, room_id: &str) -> Result<StopRoomResult, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.stop_room(room_id)?)
    }

    pub fn room_post(
        &self,
        room_id: &str,
        sender: &str,
        text: &str,
        opts: &AskOptions,
    ) -> Result<RoomPostOutcome, BotsError> {
        let db = self.home.open_db()?;
        let room = db.get_room(room_id)?;
        let mentions = extract_room_mentions(text, &room.members, Some(sender));
        let (human_msg, initial_reserved) =
            db.post_human_message_and_reserve(room_id, sender, text, &mentions)?;
        let root_human_seq = human_msg.sequence;
        let mut bot_messages = Vec::new();
        let mut all_handoffs: Vec<RoomHandoff> =
            initial_reserved.into_iter().map(|r| r.handoff).collect();

        loop {
            let Some(handoff) = db.claim_next_handoff(room_id, root_human_seq)? else {
                break;
            };
            if handoff.status == HandoffStatus::CancelledByStop {
                update_handoff_list(&mut all_handoffs, handoff);
                continue;
            }
            let lease_key = format!("room-bot:{}:{}", room_id, handoff.to_bot);
            if !db.try_acquire_lease(&lease_key, ROOM_LEASE_TTL_MS)? {
                db.fail_handoff(&handoff.id, "bot_busy_lease_held")?;
                let mut failed = handoff;
                failed.status = HandoffStatus::DeadMail;
                failed.error = Some("bot_busy_lease_held".to_string());
                update_handoff_list(&mut all_handoffs, failed);
                continue;
            }

            let bot_res = self.home.load_bot(&handoff.to_bot);
            let outcome = match bot_res {
                Err(e) => Err(e.to_string()),
                Ok(bot) if bot.paused => Err(format!("bot '{}' is paused", bot.slug)),
                Ok(bot) => {
                    let history = db.recent_room_messages(room_id, 64).unwrap_or_default();
                    let trigger_text = db
                        .room_message_text(handoff.source_seq)
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| text.to_string());
                    let sys = assemble_secretary_prompt(
                        &self.home,
                        &bot,
                        Some((&room.id, &room.name, handoff.hop, room.max_hops, &history)),
                    );
                    match sys {
                        Err(e) => Err(e.to_string()),
                        Ok(system_prompt) => {
                            let req = ChatRequest {
                                bot_slug: bot.slug.clone(),
                                system_prompt,
                                user_prompt: trigger_text,
                                model: opts.model.clone().or_else(|| bot.model.clone()),
                                provider: opts.provider.or_else(|| {
                                    bot.provider
                                        .as_deref()
                                        .and_then(|p| ProviderKind::from_str(p).ok())
                                }),
                                dry_run: opts.dry_run,
                                mock_replies: opts.mock_replies.clone(),
                            };
                            self.ai
                                .complete(&req)
                                .map(|r| r.text)
                                .map_err(|e| e.to_string())
                        }
                    }
                }
            };
            let _ = db.release_lease(&lease_key);

            match outcome {
                Err(err_msg) => {
                    db.fail_handoff(&handoff.id, &err_msg)?;
                    let mut failed = handoff;
                    failed.status = HandoffStatus::DeadMail;
                    failed.error = Some(err_msg);
                    update_handoff_list(&mut all_handoffs, failed);
                }
                Ok(reply_text) => {
                    let quiet = is_quiet_reply(&reply_text);
                    let followups = if quiet {
                        Vec::new()
                    } else {
                        extract_room_mentions(&reply_text, &room.members, Some(&handoff.to_bot))
                    };
                    let (final_status, maybe_msg, reserved) = db
                        .append_bot_reply_and_reserve_followups(
                            &handoff,
                            &reply_text,
                            quiet,
                            &followups,
                        )?;
                    let mut updated = handoff.clone();
                    updated.status = final_status;
                    if let Some(reply_msg) = maybe_msg {
                        updated.reply_seq = Some(reply_msg.sequence);
                        for r in reserved {
                            update_handoff_list(&mut all_handoffs, r.handoff);
                        }
                        bot_messages.push(reply_msg);
                    }
                    update_handoff_list(&mut all_handoffs, updated);
                }
            }
        }

        Ok(RoomPostOutcome {
            human_message: human_msg,
            bot_messages,
            handoffs: all_handoffs,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn schedule_add(
        &self,
        slug: &str,
        name: &str,
        kind: ScheduleKind,
        cron_expr: Option<&str>,
        every_ms: Option<u64>,
        once_at: Option<&str>,
        prompt: &str,
        delivery_mode: DeliveryMode,
        delivery_target: Option<&str>,
    ) -> Result<ScheduleRule, BotsError> {
        let _ = self.home.load_bot(slug)?;
        match kind {
            ScheduleKind::Cron => {
                let expr = cron_expr
                    .ok_or_else(|| BotsError::InvalidArg("cron schedule requires --cron".into()))?;
                CronExpr::parse(expr).map_err(|e| BotsError::Cron(e.to_string()))?;
            }
            ScheduleKind::Interval => {
                let ms = every_ms.ok_or_else(|| {
                    BotsError::InvalidArg("interval schedule requires --every-ms".into())
                })?;
                if ms < MIN_INTERVAL_MS {
                    return Err(BotsError::InvalidArg(format!(
                        "interval must be >= {MIN_INTERVAL_MS} ms"
                    )));
                }
            }
            ScheduleKind::Once => {
                let at = once_at.ok_or_else(|| {
                    BotsError::InvalidArg("once schedule requires --once-at".into())
                })?;
                DateTime::parse_from_rfc3339(at).map_err(|e| {
                    BotsError::InvalidArg(format!("invalid RFC3339 timestamp: {e}"))
                })?;
            }
        }
        let db = self.home.open_db()?;
        Ok(db.add_schedule_rule(
            slug,
            name,
            kind,
            cron_expr,
            every_ms,
            once_at,
            prompt,
            delivery_mode,
            delivery_target,
            true,
            None,
            DEFAULT_MAX_CONSECUTIVE_FAILURES,
        )?)
    }

    pub fn schedule_list(&self, slug: Option<&str>) -> Result<Vec<ScheduleRule>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_schedule_rules(slug)?)
    }

    pub fn schedule_remove(&self, id: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.remove_schedule_rule(id)?)
    }

    pub fn schedule_tick(
        &self,
        opts: &AskOptions,
        at: Option<DateTime<Utc>>,
    ) -> Result<ScheduleTickReport, BotsError> {
        let db = self.home.open_db()?;
        let now = at.unwrap_or_else(Utc::now);
        let now_ms_u = now.timestamp_millis().max(0) as u64;
        let rules = db.list_schedule_rules(None)?;

        let mut eligible = Vec::new();
        let mut by_id = BTreeMap::new();
        let mut skipped_leased = 0usize;

        for rule in rules {
            if !rule.enabled {
                continue;
            }
            let pending_ms = rule
                .pending_due_at
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.timestamp_millis().max(0) as u64);
            let matched = match_rule_due(&rule, now, now_ms_u);
            if matched.is_none() && pending_ms.is_none() {
                continue;
            }
            let due_ms = effective_due_timestamp(pending_ms, matched.unwrap_or(now_ms_u));
            let lease_key = format!("auto:{}", rule.id);
            if !db.try_acquire_lease(&lease_key, 10 * 60 * 1_000)? {
                skipped_leased += 1;
                continue;
            }
            let last_run_ms = rule
                .last_run_at
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map_or(0, |d| d.timestamp_millis().max(0) as u64);
            eligible.push(CandidateJob {
                id: rule.id.clone(),
                last_run_ms,
                due_ms,
            });
            by_id.insert(rule.id.clone(), rule);
        }

        let plan = plan_tick_batch(eligible, DEFAULT_SCHEDULER_MAX_CONCURRENT, 0);
        for deferred in &plan.defer {
            let due_iso = Utc
                .timestamp_millis_opt(deferred.due_ms as i64)
                .single()
                .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            let _ = db.set_pending_due_at(&deferred.id, due_iso.as_deref());
            let _ = db.release_lease(&format!("auto:{}", deferred.id));
        }

        let mut runs = Vec::new();
        for job in &plan.run {
            let rule = match by_id.get(&job.id) {
                Some(r) => r,
                None => continue,
            };
            let matched_due_at = Utc
                .timestamp_millis_opt(job.due_ms as i64)
                .single()
                .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                .unwrap_or_else(now_iso);

            let res = self.ask(&rule.slug, &rule.prompt, opts);
            let _ = db.release_lease(&format!("auto:{}", rule.id));
            match res {
                Ok(resp) => {
                    let quiet = is_quiet_reply(&resp.text);
                    let hash = if quiet {
                        rule.last_output_hash.clone().unwrap_or_default()
                    } else {
                        hash_normalized_output(&resp.text)
                    };
                    let (mut delivered, mut delivery_status) = should_deliver(
                        rule.delivery_mode,
                        &resp.text,
                        &hash,
                        rule.last_output_hash.as_deref(),
                        false,
                    );
                    if delivered && rule.delivery_mode == DeliveryMode::Discord {
                        if let Some(target) = &rule.delivery_target {
                            if let Err(err) = dispatch_webhook(target, &resp.text) {
                                delivered = false;
                                delivery_status = "webhook_error";
                                let _ = db.append_audit_event(
                                    "schedule",
                                    "webhook_error",
                                    Some(&rule.slug),
                                    None,
                                    json!({ "rule_id": rule.id, "error": err.to_string() }),
                                );
                            }
                        }
                    }
                    let status = if quiet { "quiet" } else { "ok" };
                    let disable_after = rule.schedule_kind == ScheduleKind::Once;
                    let pause_reason = if disable_after {
                        Some("completed_once")
                    } else {
                        None
                    };
                    runs.push(db.record_schedule_run_success(
                        &rule.id,
                        &rule.slug,
                        status,
                        &resp.text,
                        &hash,
                        delivered,
                        delivery_status,
                        &matched_due_at,
                        disable_after,
                        pause_reason,
                    )?);
                }
                Err(err) => {
                    let trans = transition_after_failure(
                        rule.schedule_kind,
                        rule.consecutive_failures,
                        rule.max_failures,
                        rule.pause_reason.as_deref(),
                    );
                    runs.push(db.record_schedule_run_failure(
                        &rule.id,
                        &rule.slug,
                        &err.to_string(),
                        &matched_due_at,
                        trans.consecutive_failures,
                        trans.enabled,
                        trans.pause_reason.as_deref(),
                    )?);
                }
            }
        }

        Ok(ScheduleTickReport {
            ran: runs.len(),
            skipped_leased,
            deferred: plan.defer.len(),
            runs,
        })
    }

    pub fn memory_add(
        &self,
        slug: &str,
        source: &str,
        content: &str,
        tags: &[String],
        force: bool,
    ) -> Result<MemoryEntry, BotsError> {
        let _ = self.home.load_bot(slug)?;
        let key = jeo_bot_store::normalize_memory_fact(content);
        if !force && self.home.is_recently_forgotten(slug, &key) {
            return Err(StoreError::MemoryForgotten(key).into());
        }
        let db = self.home.open_db()?;
        let entry = db.add_memory(slug, source, content, tags)?;
        self.home.append_memory_md_line(slug, source, content)?;
        Ok(entry)
    }

    pub fn memory_list(
        &self,
        slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryEntry>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_memories(slug, limit)?)
    }

    pub fn memory_search(
        &self,
        query: &str,
        slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryEntry>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.search_memories(query, slug, limit)?)
    }

    pub fn memory_forget(&self, id: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        if let Some((slug, norm_key)) = db.forget_memory(id)? {
            let _ = self.home.record_forgotten_tombstone(&slug, &norm_key);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn mcp_list(&self, slug: &str) -> Result<Vec<McpServerSummary>, BotsError> {
        let bot = self.home.load_bot(slug)?;
        Ok(list_bot_mcp_summaries(&self.home, &bot)?)
    }

    /// Opt-in, secret-redacted import from `~/.jeo/bots` or `~/.orca/bots` (or explicit source).
    /// Returns `{ sources: [], imported: [] }` cleanly when neither directory exists.
    pub fn import_bots(
        &self,
        source_override: Option<&Path>,
        dry_run: bool,
    ) -> Result<ImportReport, BotsError> {
        let mut candidates: Vec<(String, PathBuf)> = Vec::new();
        if let Some(src) = source_override {
            if is_never_read_import_path(src) {
                return Err(BotsError::InvalidArg(format!(
                    "refusing to import from protected path '{}'",
                    src.display()
                )));
            }
            if src.exists()
                && !fs::symlink_metadata(src)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(true)
            {
                candidates.push(("custom".to_string(), src.to_path_buf()));
            }
        } else if let Ok(user_home) =
            std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE"))
        {
            let h = PathBuf::from(user_home);
            for (vendor, rel) in [("jeo", ".jeo/bots"), ("orca", ".orca/bots")] {
                let root = h.join(rel);
                if root.is_dir() {
                    if let Ok(entries) = fs::read_dir(&root) {
                        for entry in entries.flatten() {
                            let name = entry.file_name().to_string_lossy().to_string();
                            if name.starts_with('.') {
                                continue;
                            }
                            let path = entry.path();
                            let Ok(meta) = fs::symlink_metadata(&path) else {
                                continue;
                            };
                            if !meta.file_type().is_symlink()
                                && meta.file_type().is_dir()
                                && !is_never_read_import_path(Path::new(&name))
                            {
                                candidates.push((vendor.to_string(), path));
                            }
                        }
                    }
                }
            }
        }

        let mut sources = Vec::new();
        let mut imported = Vec::new();

        for (vendor, src_dir) in candidates {
            if !src_dir.is_dir() {
                continue;
            }
            let dir_name = src_dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "imported".to_string());
            let slug = slugify_bot_name(&dir_name);
            let mut soul = String::new();
            let mut memory_lines = Vec::new();
            let mut redacted_lines = 0usize;
            let mut dropped_key_blocks = 0usize;
            let mut scrubbed_urls = 0usize;
            let mut skipped_files = Vec::new();
            let mut risk_findings: Vec<String> = Vec::new();

            if let Ok(entries) = fs::read_dir(&src_dir) {
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    let rel = Path::new(&fname);
                    let fpath = entry.path();
                    if fpath.is_dir() || is_never_read_import_path(rel) {
                        skipped_files.push(fname);
                        continue;
                    }
                    let Ok(meta) = fs::symlink_metadata(&fpath) else {
                        skipped_files.push(fname);
                        continue;
                    };
                    if meta.file_type().is_symlink() || meta.len() > IMPORT_READ_MAX_BYTES {
                        skipped_files.push(fname);
                        continue;
                    }
                    let lower = fname.to_ascii_lowercase();
                    if !(lower.ends_with(".md")
                        || lower.ends_with(".txt")
                        || lower.ends_with(".json"))
                    {
                        skipped_files.push(fname);
                        continue;
                    }
                    let Ok(raw) = fs::read_to_string(&fpath) else {
                        skipped_files.push(fname);
                        continue;
                    };
                    let report = redact_secrets(&raw);
                    redacted_lines += report.redacted_lines;
                    dropped_key_blocks += report.dropped_key_blocks;
                    scrubbed_urls += report.scrubbed_urls;
                    for finding in scan_risk_findings(&raw) {
                        let f: RiskFinding = finding;
                        risk_findings.push(format!("{}: {}", f.kind, f.detail));
                    }
                    if lower == "soul.md" || lower == "persona.md" {
                        soul = report.text;
                    } else if lower == "memory.md" {
                        memory_lines.extend(
                            report
                                .text
                                .lines()
                                .filter(|l| !l.trim().is_empty())
                                .take(200)
                                .map(str::to_string),
                        );
                    }
                }
            }

            let mut did_import = false;
            if !dry_run && self.home.load_bot(&slug).is_err() {
                let suffix = jeo_bot_store::random_hex(4)?;
                let ws_target = self
                    .home
                    .root
                    .parent()
                    .map(|p| {
                        p.join("jeo-bot-workspaces")
                            .join(format!("{slug}-{suffix}"))
                    })
                    .unwrap_or_else(|| {
                        std::env::temp_dir().join(format!("jeo-bot-ws-{slug}-{suffix}"))
                    });
                jeo_bot_store::ensure_private_dir(&ws_target)?;
                let final_soul = if soul.trim().is_empty() {
                    starter_soul("secretary", &dir_name)
                } else {
                    soul
                };
                let ts = now_iso();
                let cfg = BotConfig {
                    version: 1,
                    slug: slug.clone(),
                    name: dir_name.clone(),
                    description: format!("Imported from {vendor} (readonly)"),
                    access_mode: AccessMode::Readonly,
                    workspace: ws_target.to_string_lossy().to_string(),
                    model: None,
                    provider: None,
                    thinking: None,
                    tools_allow: None,
                    skills_allow: None,
                    allow_mcp_in_readonly: false,
                    paused: false,
                    template_id: Some("secretary".to_string()),
                    imported_from: Some(vendor.clone()),
                    created_at: ts.clone(),
                    updated_at: ts,
                };
                self.home.create_bot(&cfg, &final_soul)?;
                for line in memory_lines {
                    let _ = self.home.append_memory_md_line(&slug, "import", &line);
                }
                did_import = true;
                imported.push(slug.clone());
            }

            sources.push(ImportSourceEntry {
                vendor,
                path: src_dir.to_string_lossy().to_string(),
                bot_slug: slug,
                redacted_lines,
                dropped_key_blocks,
                scrubbed_urls,
                skipped_files,
                risk_findings,
                imported: did_import,
            });
        }

        Ok(ImportReport {
            dry_run,
            sources,
            imported,
        })
    }
}

fn update_handoff_list(list: &mut Vec<RoomHandoff>, updated: RoomHandoff) {
    if let Some(slot) = list.iter_mut().find(|h| h.id == updated.id) {
        *slot = updated;
    } else {
        list.push(updated);
    }
}

fn match_rule_due(rule: &ScheduleRule, now: DateTime<Utc>, now_ms_u: u64) -> Option<u64> {
    let last_ms = rule
        .last_run_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map_or(0, |d| d.timestamp_millis().max(0) as u64);

    match rule.schedule_kind {
        ScheduleKind::Cron => {
            let expr = CronExpr::parse(rule.cron_expr.as_deref()?).ok()?;
            if expr.matches(now) && is_minute_bucket_fresh(now_ms_u, last_ms) {
                return Some(now_ms_u);
            }
            // Check 5-minute catch-up window
            for back in 1..=(CATCHUP_WINDOW_SECS / 60) {
                let ts_ms = now_ms_u.saturating_sub(back * 60_000);
                if let Some(dt) = Utc.timestamp_millis_opt(ts_ms as i64).single() {
                    if expr.matches(dt) && is_minute_bucket_fresh(ts_ms, last_ms) {
                        return Some(ts_ms);
                    }
                }
            }
            None
        }
        ScheduleKind::Interval => {
            let every = rule.every_ms?;
            if now_ms_u.saturating_sub(last_ms) >= every {
                Some(now_ms_u)
            } else {
                None
            }
        }
        ScheduleKind::Once => {
            let target = DateTime::parse_from_rfc3339(rule.once_at.as_deref()?).ok()?;
            let target_ms = target.timestamp_millis().max(0) as u64;
            if last_ms == 0 && now_ms_u >= target_ms {
                Some(target_ms)
            } else {
                None
            }
        }
    }
}

pub fn dispatch_webhook(url: &str, content: &str) -> Result<(), BotsError> {
    let Some((scheme, host, _)) = parse_http_url_host(url) else {
        return Err(BotsError::Webhook(
            "webhook URL must be a valid https:// (or exact loopback http://) URL without userinfo"
                .to_string(),
        ));
    };
    if scheme != "https" && !is_exact_loopback_host(&host) {
        return Err(BotsError::Webhook(
            "webhook URL must use https:// (or exact loopback http://)".to_string(),
        ));
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .redirects(0)
        .build();
    agent
        .post(url)
        .set("content-type", "application/json")
        .send_json(json!({ "content": content }))
        .map_err(|e| BotsError::Webhook(redact_secrets(&e.to_string()).text))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_policy::has_orca_prefix;

    fn temp_orch() -> (PathBuf, PathBuf, BotOrchestrator) {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-bots-test-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(base.join("home")));
        orch.init().unwrap();
        (base, ws, orch)
    }

    #[test]
    fn room_handoff_caps_quiet_and_stop_fence() {
        let (base, ws, orch) = temp_orch();
        for name in ["alpha", "beta"] {
            orch.create_bot(CreateBotParams {
                name: name.into(),
                slug: Some(name.into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: None,
                provider: None,
                thinking: None,
                template_id: None,
                soul: None,
                tools_allow: None,
                skills_allow: None,
                allow_mcp_in_readonly: false,
            })
            .unwrap();
        }

        // Ping-pong mentions must stop cleanly at max_hops = 2
        let room = orch
            .room_create("debate", &["alpha".into(), "beta".into()], 2, 12)
            .unwrap();
        let mut mock = BTreeMap::new();
        mock.insert("alpha".into(), "over to @beta".into());
        mock.insert("beta".into(), "back to @alpha".into());
        let opts = AskOptions {
            dry_run: true,
            mock_replies: mock,
            ..Default::default()
        };
        let out = orch
            .room_post(&room.id, "human", "start @alpha", &opts)
            .unwrap();
        assert_eq!(out.bot_messages.len(), 2);
        assert!(out
            .handoffs
            .iter()
            .any(|h| h.status == HandoffStatus::Capped));

        // NO_REPLY produces quiet status without appending bot message
        let mut quiet = BTreeMap::new();
        quiet.insert("alpha".into(), "NO_REPLY".into());
        let out_q = orch
            .room_post(
                &room.id,
                "human",
                "quiet check @alpha",
                &AskOptions {
                    dry_run: true,
                    mock_replies: quiet,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(out_q.bot_messages.is_empty());
        assert!(out_q
            .handoffs
            .iter()
            .any(|h| h.status == HandoffStatus::Quiet));

        // Stop fences existing sequence
        let stop = orch.room_stop(&room.id).unwrap();
        assert!(stop.stopped_through_seq >= out_q.human_message.sequence);

        // Child env strips ORCA_*
        let env = orch.prepare_child_env("alpha");
        assert!(!env.keys().any(|k| has_orca_prefix(k)));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn import_returns_empty_sources_when_no_legacy_dirs_exist() {
        let (base, _ws, orch) = temp_orch();
        let non_existent = base.join("missing-legacy");
        let report = orch.import_bots(Some(&non_existent), true).unwrap();
        assert!(report.dry_run);
        assert!(report.sources.is_empty());
        assert!(report.imported.is_empty());
        let _ = fs::remove_dir_all(&base);
    }
}
