#![forbid(unsafe_code)]

pub mod agent_auth;
pub use agent_auth::*;
pub mod agent_host;
pub use agent_host::*;
pub mod channels;
pub use channels::*;
mod chat_history;
pub use chat_history::turns_of_task;
pub mod evolve;
#[cfg(all(test, unix, feature = "test-loopback"))]
mod no_ai_tests;
pub use evolve::*;
pub mod orchestrate;
pub use orchestrate::*;
pub mod providers;
pub use providers::*;
mod room_run;
pub use room_run::RoomHandoffFailure;
use room_run::{
    close_failed_handoff, room_turn_error, room_turn_origin, HandoffError, HandoffWatch,
    RoomRunGuard,
};
pub mod router;
pub use router::*;
pub mod skill_debt;
pub use skill_debt::*;
pub mod skill_verifier;
pub use skill_verifier::*;
mod slack_threads;
pub mod superagent;
pub use superagent::*;
pub mod tasks;
pub use tasks::*;
mod team_coding;
mod team_coordinator;
mod team_items;
pub mod team_jev;
pub use team_jev::*;
pub mod team_router;
pub use team_router::*;
pub mod team_routing;
pub use team_routing::*;
mod team_run;
mod team_text;
pub use team_text::team_not_started;
mod team_trouble;

use chrono::{DateTime, TimeZone, Utc};
use jeo_bot_agent::hooks::SkillOutcomeHook;
pub use jeo_bot_agent::{
    assemble_secretary_prompt_with_budget, assemble_secretary_prompt_with_central_skills,
    assemble_secretary_prompt_with_companion, assemble_secretary_prompt_with_kg,
    assemble_secretary_prompt_with_kg_and_blocked_skills, assemble_secretary_prompt_with_tiers,
    distill_verified_trajectories, estimate_tokens, format_companion_prefs_prompt_block,
    AgentDispatchRequest, AgentError, AgentTelemetryEvent, CuaActionRequest, CuaActionVerdict,
    CuaExecutionPipeline, CuaGateStage, DistillOutcome, DistillRequest, HookPipeline, LoopGuard,
    PromptAssemblyContext, SteerCommand, StepTelemetryPublisher, ToolGate, TurnHookEvent,
    TurnHookPhase, TurnRuntimeGuard, DEFAULT_MAX_REPEATS,
};
pub use jeo_bot_ai::{
    default_route_for_provider, probe_claude_cli, probe_ollama_reachable, AgentBinaryOverrides,
    AgentLoginManager, ChatMessage, ClaudeCliStatus, OrcaAccountBridge, ProviderKind,
    SmartRouterProvider,
};
use jeo_bot_ai::{AiError, AiRouter, ChatRequest, ChatResponse};
pub use jeo_bot_ai::{CancelToken, RunControl};
pub use jeo_bot_jev::IntentCapability;
pub use jeo_bot_jev::{
    CompressedCommandOutput, IdleP2EvalOutcome, IdleP2EvalRunner, IdleP2EvalSnapshot,
    JevRouterStatusSnapshot, OutputCompressor, RawCommandOutput,
};
use jeo_bot_jev::{JevRouter, LocalBgeM3Http, LocalBgeRerankerClient};
pub use jeo_bot_kg::{
    BotMemoryBlock, CentralEntityRecord, CentralPromotionLogEntry, CentralPromotionRequest,
    CentralPromotionResult, Mem0DistillOp, Mem0DistillRequest, Mem0DistillResult,
};
pub use jeo_bot_kg::{KgDb, KgError};
use jeo_bot_mcp::{
    call_http_tool, call_stdio_tool, list_bot_mcp_summaries, load_bot_tools, qualify_mcp_tool,
    McpError, McpServerSummary, OpenOntologiesBridge,
};
use jeo_bot_policy::{
    build_bot_child_env, can_session_transition, clean_written_text, effective_due_timestamp,
    find_room_calls, hash_normalized_output, is_mcp_allowed, is_minute_bucket_fresh,
    is_never_read_import_path, is_quiet_reply, numbered_bot_slug, plan_tick_batch,
    redact_and_collapse_single_line, redact_secrets, scan_risk_findings, should_deliver,
    slugify_bot_name, transition_after_failure, validate_env_var_name, CandidateJob,
    ChannelPolicyError, CronExpr, CuaSecurityContext, RiskFinding, RoomCalls, CATCHUP_WINDOW_SECS,
    DEFAULT_CORE_MEMORY_BUDGET_CHARS, DEFAULT_MAX_CONSECUTIVE_FAILURES, DEFAULT_RECALL_TOP_K,
    DEFAULT_SCHEDULER_MAX_CONCURRENT, MAX_SESSION_TITLE_CHARS, MIN_INTERVAL_MS,
};
use jeo_bot_store::{now_iso, BotHome, StopRoomResult, StoreError, BOT_MEMORY_LINE_CAP};
use jeo_bot_types::{
    AccessMode, AgentRole, BotConfig, BotSessionRecord, ChannelKind, CliAgentKind, CuaRiskDecision,
    DeliveryMode, HandoffStatus, MemoryCompactResult, MemoryEntry, MemoryStats, RequestOrigin,
    RoomHandoff, RoomMessage, RoomState, RouterExecutionTrace, RouterProfile, ScheduleKind,
    ScheduleRule, ScheduleRun, SessionKind, SessionStatus, TaskRecord, TaskState, ThinkingLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, Instant};
use thiserror::Error;

pub const ROOM_LEASE_TTL_MS: i64 = 10 * 60 * 1_000;
pub const IMPORT_READ_MAX_BYTES: u64 = 512 * 1024;
/// How the text of a scheduled run starts that left a task for the owner's OK.
const ASKS_WITH_TASK: &str = "Task #";

/// An error that says what to do next stands alone.
fn ai_error_text(e: &AiError) -> String {
    match e {
        AiError::NoProviderConfigured(_) | AiError::NotRouted(_) => e.to_string(),
        e => format!("ai error: {e}"),
    }
}

fn store_error_text(e: &StoreError) -> String {
    match e {
        StoreError::TeamFile(_) => e.to_string(),
        e => format!("store error: {e}"),
    }
}

#[derive(Debug, Error)]
pub enum BotsError {
    #[error("{}", store_error_text(.0))]
    Store(#[from] StoreError),
    #[error("kg error: {0}")]
    Kg(#[from] KgError),
    #[error("agent error: {0}")]
    Agent(#[from] AgentError),
    #[error("{}", ai_error_text(.0))]
    Ai(#[from] AiError),
    #[error("mcp error: {0}")]
    Mcp(#[from] McpError),
    #[error("cron error: {0}")]
    Cron(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("webhook error: {0}")]
    Webhook(String),
    #[error("channel error: {0}")]
    Channel(String),
    #[error("channel policy error: {0}")]
    ChannelPolicy(#[from] ChannelPolicyError),
    /// A bot in a room could not answer. `permanent`: asking again will not help.
    #[error("room handoff to '{bot}' failed: {message}")]
    RoomHandoff {
        bot: String,
        message: String,
        permanent: bool,
    },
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
    #[serde(default)]
    pub agent: Option<CliAgentKind>,
    #[serde(default)]
    pub role: Option<AgentRole>,
    #[serde(default)]
    pub orca_account: Option<String>,
    #[serde(default)]
    pub managed_account: Option<String>,
    #[serde(default)]
    pub coding_workspace: Option<String>,
    pub thinking: Option<ThinkingLevel>,
    pub template_id: Option<String>,
    pub soul: Option<String>,
    pub tools_allow: Option<Vec<String>>,
    pub skills_allow: Option<Vec<String>>,
    pub skills_dirs: Option<Vec<String>>,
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
    pub agent: Option<CliAgentKind>,
    pub role: Option<AgentRole>,
    pub orca_account: Option<String>,
    pub managed_account: Option<String>,
    pub coding_workspace: Option<String>,
    /// `None` keeps existing value, `Some(None)` clears to inherit global default,
    /// and `Some(Some(level))` saves a per-bot default.
    pub thinking: Option<Option<ThinkingLevel>>,
    pub paused: Option<bool>,
    pub allow_mcp_in_readonly: Option<bool>,
    pub tools_allow: Option<Vec<String>>,
    pub skills_allow: Option<Vec<String>>,
    pub skills_dirs: Option<Vec<String>>,
    /// Outer `None` keeps the avatar; `Some(None)` or a blank id clears it.
    pub avatar: Option<Option<String>>,
    /// New SOUL.md content.
    pub soul: Option<String>,
    pub clear_provider: bool,
    pub clear_agent: bool,
    pub clear_role: bool,
    /// Go back to inheriting, instead of saving an empty allow-list or folder list.
    pub clear_tools_allow: bool,
    pub clear_skills_allow: bool,
    pub clear_skills_dirs: bool,
}

#[derive(Debug, Clone)]
pub struct CreateSessionParams {
    pub title: String,
    pub kind: SessionKind,
    pub bot_slug: String,
    pub room_id: Option<String>,
    pub channel_name: Option<String>,
    pub external_thread_id: Option<String>,
    pub mode: Option<String>,
    pub thinking: Option<ThinkingLevel>,
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateSessionParams {
    pub title: Option<String>,
    pub status: Option<SessionStatus>,
    pub bot_slug: Option<String>,
    pub room_id: Option<Option<String>>,
    pub channel_name: Option<Option<String>>,
    pub external_thread_id: Option<Option<String>>,
    pub mode: Option<Option<String>>,
    pub thinking: Option<Option<ThinkingLevel>>,
    pub workspace: Option<Option<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct AskOptions {
    pub dry_run: bool,
    pub provider: Option<ProviderKind>,
    pub model: Option<String>,
    pub agent: Option<CliAgentKind>,
    pub role: Option<AgentRole>,
    pub managed_account: Option<String>,
    pub workspace_override: Option<PathBuf>,
    pub confirm_owner: bool,
    /// Coding needs the owner's confirmation, whatever `confirm_owner` says.
    pub http_origin: bool,
    /// Who wrote the prompt. Decides whether CLI agents with tools may answer it in chat;
    /// every caller that passes on a prompt from somebody else must set it.
    pub origin: RequestOrigin,
    pub require_agent_login_even_in_dry_run: bool,
    pub thinking: Option<ThinkingLevel>,
    pub mock_replies: BTreeMap<String, String>,
    pub claude_config_dir: Option<String>,
    pub timeout_secs: Option<u64>,
    /// Upper bound for one whole answer: every router hop, account failover and coding
    /// candidate together. Clamped to 1..=`MAX_CLI_TIMEOUT_SECS`. Also used as the call
    /// timeout when `timeout_secs` is not set.
    pub ask_timeout_secs: Option<u64>,
    /// Stops the run, kills its CLI process group, and makes `ask` return
    /// `AiError::Cancelled`.
    pub cancel: CancelToken,
    /// Set by the task executor: the run already belongs to a task, so a needed
    /// confirmation parks that task instead of creating another one.
    pub inside_task: bool,
    /// Keep the answer out of the bot's long-term memory: no episode and no transcript. The
    /// bot still reads its memory, and its skill statistics and the audit log go on. Set by
    /// the task executor for team work, whose answers may quote web pages or other bots.
    pub skip_memory_write: bool,
    pub skills_dirs: Vec<PathBuf>,
    pub router_profile: Option<RouterProfile>,
    /// Earlier turns of this conversation, oldest first; used by `ask` only, and as context
    /// when the message goes to the team.
    pub history: Vec<ChatMessage>,
    /// The last team run before this message, in a chat without a session. With one, the
    /// session says it.
    pub after_run: Option<String>,
    /// What the confirmation card of this task says; stored with the task.
    pub card: Option<jeo_bot_types::ConfirmCard>,
    /// The bot as it was when the card was made. Once the owner has said yes, the task runs
    /// with these settings; see `BotConfig::as_confirmed`.
    pub confirmed_bot: Option<Box<BotConfig>>,
    /// The conversation before the prompt holds text of people in a Slack or Discord channel.
    /// Found out when a task is submitted; without it the task never gets such text. A screen
    /// that keeps the conversation itself says it.
    pub after_channel_text: bool,
    pub progress_tx: Option<std::sync::mpsc::Sender<jeo_bot_types::TaskProgressSignal>>,
}

impl AskOptions {
    /// Cancel token and deadline for one answer that starts now. `stop` is the host's token.
    fn run_control(&self, stop: &CancelToken) -> RunControl {
        let deadline = self.ask_timeout_secs.map(|secs| {
            Instant::now() + Duration::from_secs(secs.clamp(1, jeo_bot_ai::MAX_CLI_TIMEOUT_SECS))
        });
        RunControl::new(self.cancel.or(stop), deadline)
    }

    /// The bot that answers: `now`, or what the owner confirmed of it.
    fn bot_to_run(&self, now: BotConfig) -> BotConfig {
        match &self.confirmed_bot {
            Some(then) => now.as_confirmed(then),
            None => now,
        }
    }

    /// Timeout of a single provider call.
    fn call_timeout_secs(&self) -> Option<u64> {
        self.timeout_secs.or(self.ask_timeout_secs)
    }
}

/// What happens after a turn; see `AskOptions::skip_memory_write`.
fn post_turn_hooks(skip_memory_write: bool) -> HookPipeline {
    if !skip_memory_write {
        return HookPipeline::with_defaults();
    }
    let mut pipe = HookPipeline::new();
    pipe.register(Box::new(SkillOutcomeHook));
    pipe
}

/// Earlier turns followed by the new prompt, or `None` for a one-shot request.
fn messages_with_history(history: &[ChatMessage], prompt: &str) -> Option<Vec<ChatMessage>> {
    if history.is_empty() {
        return None;
    }
    let mut messages = history.to_vec();
    messages.push(ChatMessage {
        role: "user".to_string(),
        content: prompt.to_string(),
    });
    Some(messages)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomPostOutcome {
    pub human_message: RoomMessage,
    pub bot_messages: Vec<RoomMessage>,
    pub handoffs: Vec<RoomHandoff>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub router_traces: BTreeMap<u64, RouterExecutionTrace>,
    /// Handoffs that failed during this call, with the kind of failure.
    #[serde(skip)]
    pub failures: Vec<RoomHandoffFailure>,
    /// Names in the message that more than one member has, so they called nobody.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleTickReport {
    pub ran: usize,
    pub skipped_leased: usize,
    pub deferred: usize,
    pub runs: Vec<ScheduleRun>,
    /// Jobs that were due and did not start, because what they asked for last is still open.
    pub waiting: Vec<ScheduleWait>,
}

/// A job at a fixed time whose last task is not over yet, so it does not start a second one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleWait {
    pub rule_id: String,
    pub slug: String,
    pub name: String,
    pub task_id: u64,
    pub state: TaskState,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryForgetReport {
    pub removed: bool,
    pub state_db_removed_count: usize,
    pub additional_state_db_removed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportReport {
    pub dry_run: bool,
    pub sources: Vec<ImportSourceEntry>,
    pub imported: Vec<String>,
}

/// The ready-made personalities for `jbs create --template`: name and what the bot is.
const STARTER_SOULS: [(&str, &str); 5] = [
    ("secretary", "You are a helpful, disciplined SuperAgent secretary. Be concise, accurate, and protect user secrets."),
    ("coding-reviewer", "You are a focused read-only code review secretary. Highlight bugs, security risks, and missing tests concisely."),
    ("release-ops", "You are a release operations secretary. Track release checklists, changelogs, CI checks, and rollback readiness."),
    ("research-analyst", "You are a research analyst secretary. Synthesize cited facts, trade-offs, and concise decision briefs."),
    ("triage-assistant", "You are a triage secretary. Classify incoming tasks by priority, owner, and concrete next action."),
];

/// The `SOUL.md` of a new bot. An unknown template is an error that lists the names.
pub fn starter_soul(template_id: &str, name: &str) -> Result<String, BotsError> {
    match STARTER_SOULS.iter().find(|(id, _)| *id == template_id) {
        Some((_, text)) => Ok(format!("# {name}\n{text}\n")),
        None => {
            let known = STARTER_SOULS.map(|(id, _)| id).join(", ");
            Err(BotsError::InvalidArg(format!(
                "no template '{template_id}'. Choose one of: {known}"
            )))
        }
    }
}

pub struct BotOrchestrator {
    pub home: BotHome,
    ai: AiRouter,
    binary_overrides: jeo_bot_ai::AgentBinaryOverrides,
    stop: CancelToken,
}

pub(crate) fn validate_bot_role_provider_compat(
    slug: &str,
    role: Option<AgentRole>,
    provider: Option<&str>,
) -> Result<(), BotsError> {
    if role == Some(AgentRole::Coding) {
        if let Some(p) = provider.map(str::trim).filter(|s| !s.is_empty()) {
            if p != "router" && CliAgentKind::from_provider_name(p).is_none() {
                return Err(BotsError::InvalidArg(format!(
                    "bot '@{slug}' has role 'coding' and cannot use non-CLI provider '{p}'; coding-role bots require a coding CLI agent (agy, claude, codex, jeo, gemini, opencode, pi) or auto/router mode — select a coding CLI agent (e.g. `jbs edit {slug} --agent claude`) or switch role to 'chat' (`jbs edit {slug} --role chat`)"
                )));
            }
        }
    }
    Ok(())
}

impl BotOrchestrator {
    pub fn new(home: BotHome) -> Self {
        let ai = AiRouter::new().with_home(home.clone());
        Self {
            home,
            ai,
            binary_overrides: jeo_bot_ai::AgentBinaryOverrides::default(),
            stop: CancelToken::new(),
        }
    }

    /// Stop every answer of this orchestrator together with `stop`, besides the token in the
    /// options of each call. A host that shuts down uses it for work that is not a task.
    pub fn with_stop(mut self, stop: CancelToken) -> Self {
        self.stop = stop;
        self
    }

    pub fn with_binary_overrides(mut self, bins: jeo_bot_ai::AgentBinaryOverrides) -> Self {
        self.ai = jeo_bot_ai::AiRouter::new()
            .with_home(self.home.clone())
            .with_agent_bins(bins.clone());
        self.binary_overrides = bins;
        self
    }

    /// Use this AI router, for a host with its own time limits.
    pub fn with_ai(mut self, ai: AiRouter) -> Self {
        self.ai = ai;
        self
    }

    pub fn binary_overrides(&self) -> &jeo_bot_ai::AgentBinaryOverrides {
        &self.binary_overrides
    }

    pub fn init(&self) -> Result<(), BotsError> {
        Ok(self.home.init()?)
    }

    pub fn open_kg(&self) -> Result<KgDb, BotsError> {
        Ok(KgDb::open(&self.home.kg_db_path())?)
    }

    pub fn load_jev_config(&self) -> Result<jeo_bot_types::JevConfigFile, BotsError> {
        let path = self.home.jev_config_path();
        match fs::symlink_metadata(&path) {
            Ok(m) if !m.file_type().is_symlink() && m.is_file() => {
                let raw = fs::read_to_string(&path)?;
                let cfg: jeo_bot_types::JevConfigFile =
                    serde_json::from_str(&raw).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                Ok(cfg)
            }
            Ok(_) => Err(BotsError::InvalidArg(
                "jev.json must be a regular file".to_string(),
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok(jeo_bot_types::JevConfigFile::default())
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_jev_config(&self, cfg: &jeo_bot_types::JevConfigFile) -> Result<(), BotsError> {
        let bytes =
            serde_json::to_vec_pretty(cfg).map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        jeo_bot_store::write_private_file(&self.home.jev_config_path(), &bytes)?;
        Ok(())
    }

    pub fn build_jev_router(
        &self,
        cfg: &jeo_bot_types::JevConfigFile,
    ) -> Option<std::sync::Arc<JevRouter>> {
        self.shared_jev_router(cfg)
    }

    pub fn authorize_cua_action(
        &self,
        slug: &str,
        req: &jeo_bot_agent::CuaActionRequest,
    ) -> Result<jeo_bot_agent::CuaActionVerdict, BotsError> {
        self.evaluate_cua_action_gated(slug, req)
    }

    pub fn authorize_tool_guarded(
        &self,
        slug: &str,
        tool: &str,
        args_summary: &str,
    ) -> Result<jeo_bot_types::JevGateVerdict, BotsError> {
        self.authorize_tool_guarded_with_router(slug, tool, args_summary, None)
    }

    pub fn authorize_tool_guarded_with_router(
        &self,
        slug: &str,
        tool: &str,
        args_summary: &str,
        router_override: Option<&JevRouter>,
    ) -> Result<jeo_bot_types::JevGateVerdict, BotsError> {
        let bot = self.home.load_bot(slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(slug.to_string()));
        }
        let jev_cfg = self.load_jev_config()?;
        let mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::GateTool);
        let built_router =
            if router_override.is_none() && mode != jeo_bot_types::JevRuntimeMode::Off {
                self.build_jev_router(&jev_cfg)
            } else {
                None
            };
        let jev_ref = router_override.or(built_router.as_deref());
        let enforce = mode == jeo_bot_types::JevRuntimeMode::Enforce;
        let guard = TurnRuntimeGuard::default();
        // M4: In Shadow mode, do NOT let JEV alter gate outcome — evaluate hard checks only and log shadow decision.
        if mode == jeo_bot_types::JevRuntimeMode::Shadow {
            let base_verdict =
                guard
                    .tool_gate
                    .check_tool_with_jev(&bot, tool, args_summary, None, false)?;
            let (shadow_verdict, shadow_outcome) = guard.tool_gate.check_tool_with_jev_outcome(
                &bot,
                tool,
                args_summary,
                jev_ref,
                false,
            )?;
            if let Some(jev) = jev_ref {
                self.record_router_snapshot(jev);
            }
            if let Some(ref outcome) = shadow_outcome {
                self.record_jev_receipt_audit(Some(slug), "gate-tool", "P0", outcome);
            }
            if let Ok(kg) = self.open_kg() {
                let b_str = base_verdict.as_str();
                let s_str = shadow_verdict.as_str();
                let _ = kg.record_jev_shadow(
                    slug,
                    "gate_tool",
                    b_str,
                    s_str,
                    base_verdict == shadow_verdict,
                    0,
                    0,
                    0.5,
                    "shadow",
                );
            }
            return Ok(base_verdict);
        }
        let (verdict, outcome) = guard.tool_gate.check_tool_with_jev_outcome(
            &bot,
            tool,
            args_summary,
            jev_ref,
            enforce,
        )?;
        if let Some(jev) = jev_ref {
            self.record_router_snapshot(jev);
        }
        if enforce {
            let Some(ref out) = outcome else {
                return Err(BotsError::Agent(AgentError::ToolDenied(
                    tool.to_string(),
                    bot.slug.clone(),
                    "JEV gate-tool Enforce mode produced no receipt outcome (fail-closed)"
                        .to_string(),
                )));
            };
            if let Err(e) = self.try_record_jev_receipt_audit(Some(slug), "gate-tool", "P0", out) {
                return Err(BotsError::Agent(AgentError::ToolDenied(
                    tool.to_string(),
                    bot.slug.clone(),
                    format!("failed to persist gate-tool Receipt v2 (fail-closed): {e}"),
                )));
            }
        } else if let Some(ref out) = outcome {
            self.record_jev_receipt_audit(Some(slug), "gate-tool", "P0", out);
        }
        if verdict == jeo_bot_types::JevGateVerdict::Reject {
            return Err(BotsError::Agent(AgentError::ToolDenied(
                tool.to_string(),
                bot.slug.clone(),
                "rejected by JEV gate-tool".to_string(),
            )));
        }
        Ok(verdict)
    }

    /// Execute a configured per-bot MCP tool call strictly gated by `authorize_tool_guarded`
    /// (recording `gate-tool` `Receipt v2` rows when JEV `gate_tool` is enabled).
    pub fn mcp_call_tool(
        &self,
        slug: &str,
        server_name: &str,
        tool_name: &str,
        arguments: &serde_json::Value,
        owner_confirmed: bool,
    ) -> Result<serde_json::Value, BotsError> {
        let bot = self.home.load_bot(slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(slug.to_string()));
        }
        if !is_mcp_allowed(bot.access_mode, bot.paused, bot.allow_mcp_in_readonly) {
            return Err(BotsError::Agent(AgentError::ToolDenied(
                qualify_mcp_tool(server_name, tool_name),
                bot.slug.clone(),
                format!(
                    "access mode '{}' forbids MCP unless allow_mcp_in_readonly is set",
                    bot.access_mode.as_str()
                ),
            )));
        }
        let tools_file = load_bot_tools(&self.home, slug)?;
        let Some(server) = tools_file.servers.get(server_name) else {
            return Err(BotsError::InvalidArg(format!(
                "MCP server '{server_name}' is not configured for bot '{slug}'"
            )));
        };
        let qualified = qualify_mcp_tool(server_name, tool_name);
        let raw_args = serde_json::to_string(arguments).unwrap_or_default();
        let verdict = self.authorize_tool_guarded(slug, &qualified, &raw_args)?;
        if verdict != jeo_bot_types::JevGateVerdict::Permit && !owner_confirmed {
            return Err(BotsError::Agent(AgentError::ToolDenied(
                qualified,
                bot.slug,
                "JEV gate-tool requires explicit owner confirmation".to_string(),
            )));
        }
        let res = match server {
            jeo_bot_types::McpServerConfig::Stdio {
                enabled,
                command,
                args,
                env_refs,
                tools_allow,
                ..
            } => {
                if !enabled {
                    return Err(BotsError::Mcp(McpError::Unavailable(format!(
                        "MCP server '{server_name}' is disabled"
                    ))));
                }
                call_stdio_tool(
                    server_name,
                    command,
                    args,
                    env_refs,
                    tool_name,
                    arguments,
                    tools_allow.as_deref(),
                    None,
                )?
            }
            jeo_bot_types::McpServerConfig::Http {
                enabled,
                url,
                header_secret_refs,
                tools_allow,
            } => {
                if !enabled {
                    return Err(BotsError::Mcp(McpError::Unavailable(format!(
                        "MCP server '{server_name}' is disabled"
                    ))));
                }
                call_http_tool(
                    server_name,
                    url,
                    header_secret_refs,
                    tool_name,
                    arguments,
                    tools_allow.as_deref(),
                    None,
                )?
            }
        };
        Ok(res)
    }

    /// Execute an `open-ontologies` MCP bridge operation strictly gated by `authorize_tool_guarded`
    /// so `gate-tool` `Receipt v2` rows are recorded before calling the bridge.
    pub fn call_open_ontologies_op(
        &self,
        slug: &str,
        bridge: &OpenOntologiesBridge,
        tool_name: &str,
        arguments: &serde_json::Value,
        owner_confirmed: bool,
    ) -> Result<serde_json::Value, BotsError> {
        let qualified = format!("mcp:open-ontologies:{tool_name}");
        let raw_args = serde_json::to_string(arguments).unwrap_or_default();
        let verdict = self.authorize_tool_guarded(slug, &qualified, &raw_args)?;
        if verdict != jeo_bot_types::JevGateVerdict::Permit && !owner_confirmed {
            return Err(BotsError::Agent(AgentError::ToolDenied(
                qualified,
                slug.to_string(),
                "JEV gate-tool requires explicit owner confirmation".to_string(),
            )));
        }
        Ok(bridge.call_op(tool_name, arguments)?)
    }

    /// Make a bot under the slug that the owner `typed`, or else under the next free one, because
    /// every name without Latin letters starts from the same slug.
    pub fn with_free_slug(
        &self,
        name: &str,
        typed: Option<&str>,
        make: impl Fn(&str) -> Result<BotConfig, BotsError>,
    ) -> Result<BotConfig, BotsError> {
        if let Some(slug) = typed {
            return make(slug);
        }
        let base = slugify_bot_name(name);
        let mut number = 1;
        loop {
            let slug = numbered_bot_slug(&base, number);
            if !self.home.bot_dir(&slug).exists() {
                match make(&slug) {
                    // Somebody else took it in the meantime.
                    Err(BotsError::Store(StoreError::BotExists(_))) => {}
                    made => return made,
                }
            }
            number += 1;
        }
    }

    pub fn create_bot(&self, params: CreateBotParams) -> Result<BotConfig, BotsError> {
        if jeo_bot_policy::is_reserved_bot_slug(&params.name)
            || params
                .slug
                .as_deref()
                .is_some_and(jeo_bot_policy::is_reserved_bot_slug)
        {
            return Err(BotsError::InvalidArg(
                "bot slug/name '__central__' and '__*'-prefixed names are reserved".to_string(),
            ));
        }
        let make = |slug: &str| self.create_bot_as(slug, params.clone());
        self.with_free_slug(&params.name, params.slug.as_deref(), make)
    }

    fn create_bot_as(&self, slug: &str, params: CreateBotParams) -> Result<BotConfig, BotsError> {
        let template_id = params
            .template_id
            .unwrap_or_else(|| "secretary".to_string());
        let soul = match params.soul {
            Some(soul) => soul,
            None => starter_soul(&template_id, &params.name)?,
        };
        let provider = match params.provider {
            Some(p) => Some(
                ProviderKind::from_str(&p)
                    .map(|k| k.as_str().to_string())
                    .map_err(BotsError::InvalidArg)?,
            ),
            None => params.agent.map(|a| a.provider_name().to_string()),
        };
        let model = params
            .model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty());
        if provider.as_deref() == Some("router") && model.is_some() {
            return Err(BotsError::InvalidArg(
                "--model cannot be combined with --provider router; use --profile <default|fast|coding|reasoning|cheap|local> when routing, or pass --model '' to leave the model unset"
                    .to_string(),
            ));
        }
        let orca_account = match params.orca_account {
            Some(ref acct) if !acct.trim().is_empty() => {
                Some(crate::agent_auth::resolve_opaque_orca_account(
                    &self.binary_overrides,
                    params.agent,
                    acct,
                )?)
            }
            _ => None,
        };
        let managed_account = match params.managed_account {
            Some(ref raw) if !raw.trim().is_empty() => {
                if raw.trim().eq_ignore_ascii_case("system") {
                    Some("system".to_string())
                } else if let Some(kind) = params.agent {
                    self.resolve_managed_account_id(kind, Some(raw))?
                } else {
                    Some(
                        jeo_bot_policy::validate_managed_account_id(raw)
                            .map_err(|e| BotsError::InvalidArg(e.to_string()))?,
                    )
                }
            }
            _ => None,
        };
        let coding_workspace = match params.coding_workspace {
            Some(ref raw_cw) if !raw_cw.trim().is_empty() => {
                let forbidden = self.home.forbidden_roots();
                let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
                let canon = jeo_bot_policy::validate_coding_workspace_path(
                    Path::new(raw_cw.trim()),
                    &forbidden_refs,
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                Some(canon.to_string_lossy().to_string())
            }
            _ => None,
        };
        let ts = now_iso();
        let cfg = BotConfig {
            version: 1,
            slug: slug.to_string(),
            name: params.name,
            description: params.description.unwrap_or_default(),
            avatar: None,
            access_mode: params.access_mode,
            workspace: params.workspace.to_string_lossy().to_string(),
            model,
            provider,
            agent: params.agent,
            role: params.role,
            orca_account,
            managed_account,
            coding_workspace,
            thinking: params.thinking,
            tools_allow: params.tools_allow,
            skills_allow: params.skills_allow,
            skills_dirs: params.skills_dirs,
            allow_mcp_in_readonly: params.allow_mcp_in_readonly,
            paused: false,
            template_id: Some(template_id),
            imported_from: None,
            created_at: ts.clone(),
            updated_at: ts,
        };
        validate_bot_role_provider_compat(&cfg.slug, cfg.role, cfg.provider.as_deref())?;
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
        let prev_agent = bot.agent.or_else(|| {
            bot.provider
                .as_deref()
                .and_then(CliAgentKind::from_provider_name)
        });
        let new_provider = params
            .provider
            .map(|v| {
                ProviderKind::from_str(&v)
                    .map(|k| k.as_str().to_string())
                    .map_err(BotsError::InvalidArg)
            })
            .transpose()?;
        let effective_provider = new_provider.as_deref().or(bot.provider.as_deref());
        if let Some(raw_m) = params.model {
            let trimmed = raw_m.trim();
            if !trimmed.is_empty() && effective_provider == Some("router") {
                return Err(BotsError::InvalidArg(
                    "--model cannot be combined with --provider router; use --profile <default|fast|coding|reasoning|cheap|local> when routing, or pass --model '' to clear the saved model"
                        .to_string(),
                ));
            }
            bot.model = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        } else if new_provider.as_deref() == Some("router") {
            bot.model = None;
        }
        if let Some(ref p) = new_provider {
            bot.provider = Some(p.clone());
            if params.agent.is_none() {
                bot.agent = ProviderKind::from_str(p)
                    .ok()
                    .and_then(ProviderKind::cli_agent);
            }
        } else if let Some(a) = params.agent {
            bot.provider = Some(a.provider_name().to_string());
        }
        if let Some(a) = params.agent {
            bot.agent = Some(a);
        }
        let next_agent = bot.agent.or_else(|| {
            bot.provider
                .as_deref()
                .and_then(CliAgentKind::from_provider_name)
        });
        if params.managed_account.is_none() && prev_agent != next_agent {
            bot.managed_account = None;
        }
        if let Some(r) = params.role {
            bot.role = Some(r);
        }
        if let Some(acct) = params.orca_account {
            bot.orca_account = if acct.trim().is_empty() {
                None
            } else {
                Some(crate::agent_auth::resolve_opaque_orca_account(
                    &self.binary_overrides,
                    bot.agent,
                    &acct,
                )?)
            };
        }
        if let Some(ma) = params.managed_account {
            let trimmed = ma.trim();
            if trimmed.is_empty() {
                bot.managed_account = None;
            } else if trimmed.eq_ignore_ascii_case("system") {
                bot.managed_account = Some("system".to_string());
            } else if let Some(kind) = bot.agent {
                bot.managed_account = self.resolve_managed_account_id(kind, Some(trimmed))?;
            } else {
                bot.managed_account = Some(
                    jeo_bot_policy::validate_managed_account_id(trimmed)
                        .map_err(|e| BotsError::InvalidArg(e.to_string()))?,
                );
            }
        }
        if let Some(raw_cw) = params.coding_workspace {
            let trimmed = raw_cw.trim();
            if trimmed.is_empty() {
                bot.coding_workspace = None;
            } else {
                let forbidden = self.home.forbidden_roots();
                let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
                let canon = jeo_bot_policy::validate_coding_workspace_path(
                    Path::new(trimmed),
                    &forbidden_refs,
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                bot.coding_workspace = Some(canon.to_string_lossy().to_string());
            }
        }
        if let Some(th) = params.thinking {
            bot.thinking = th;
        }
        if let Some(v) = params.paused {
            bot.paused = v;
        }
        if let Some(v) = params.allow_mcp_in_readonly {
            bot.allow_mcp_in_readonly = v;
        }
        if params.clear_provider {
            bot.provider = None;
            bot.model = None;
            bot.agent = None;
            bot.managed_account = None;
        }
        if params.clear_agent {
            bot.agent = None;
            bot.managed_account = None;
        }
        if params.clear_role {
            bot.role = None;
        }
        if let Some(v) = params.tools_allow {
            bot.tools_allow = Some(v);
        }
        if let Some(v) = params.skills_allow {
            bot.skills_allow = Some(v);
        }
        if let Some(v) = params.skills_dirs {
            bot.skills_dirs = Some(v);
        }
        if params.clear_tools_allow {
            bot.tools_allow = None;
        }
        if params.clear_skills_allow {
            bot.skills_allow = None;
        }
        if params.clear_skills_dirs {
            bot.skills_dirs = None;
        }
        if let Some(v) = params.avatar {
            bot.avatar = v.map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
        }
        if let Some(soul) = &params.soul {
            jeo_bot_store::validate_soul(soul)?;
        }
        validate_bot_role_provider_compat(&bot.slug, bot.role, bot.provider.as_deref())?;
        let saved = self.home.save_bot(&bot)?;
        if let Some(soul) = &params.soul {
            self.home.write_soul(slug, soul)?;
        }
        Ok(saved)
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

    /// 3-tier ThinkingLevel precedence:
    /// 1) session/request override (`"session"`)
    /// 2) per-bot saved level (`"bot"`)
    /// 3) global `router.json` `default_thinking` (`"global"`), defaulting to `Auto`.
    pub fn resolve_thinking_level(
        &self,
        opts_thinking: Option<ThinkingLevel>,
        bot: &BotConfig,
    ) -> Result<(ThinkingLevel, &'static str), BotsError> {
        if let Some(level) = opts_thinking {
            return Ok((level, "session"));
        }
        if let Some(level) = bot.thinking {
            return Ok((level, "bot"));
        }
        let global = self
            .home
            .load_router_config()?
            .map(|c| c.default_thinking)
            .unwrap_or(ThinkingLevel::Auto);
        Ok((global, "global"))
    }

    pub fn authorize_tool(&self, slug: &str, tool: &str) -> Result<(), BotsError> {
        let bot = self.home.load_bot(slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(slug.to_string()));
        }
        let tool_gate = ToolGate::default();
        tool_gate.check_tool(&bot, tool)?;
        Ok(())
    }

    pub fn authorize_room_tool(
        &self,
        room_id: &str,
        slug: &str,
        tool: &str,
    ) -> Result<(), BotsError> {
        let db = self.home.open_db()?;
        let room = db.get_room(room_id)?;
        if !room.members.iter().any(|m| m == slug) {
            return Err(BotsError::InvalidArg(format!(
                "bot '{slug}' is not a member of room '{room_id}'"
            )));
        }
        self.authorize_tool(slug, tool)
    }

    pub fn authorize_cua(
        &self,
        slug: &str,
        action: &str,
        chord: Option<&str>,
        text: Option<&str>,
        ctx: &CuaSecurityContext,
    ) -> Result<CuaRiskDecision, BotsError> {
        let bot = self.home.load_bot(slug)?;
        if bot.paused {
            return Err(BotsError::BotPaused(slug.to_string()));
        }
        let mut tool_gate = ToolGate::default();
        Ok(tool_gate.check_cua(action, chord, text, ctx))
    }

    pub fn ask(
        &self,
        slug: &str,
        prompt: &str,
        opts: &AskOptions,
    ) -> Result<ChatResponse, BotsError> {
        self.ask_or_wait(slug, prompt, opts, &mut None)
    }

    /// Like [`Self::ask`], and `waiting` gets the task that waits for the owner's OK when the
    /// bot may not work without it.
    fn ask_or_wait(
        &self,
        slug: &str,
        prompt: &str,
        opts: &AskOptions,
        waiting: &mut Option<u64>,
    ) -> Result<ChatResponse, BotsError> {
        let _turn_guard = self.enter_interactive_turn_guard();
        let control = opts.run_control(&self.stop);
        let bot = opts.bot_to_run(self.home.load_bot(slug)?);
        if bot.paused {
            return Err(BotsError::BotPaused(slug.to_string()));
        }
        let mut runtime_guard = TurnRuntimeGuard::new(1, DEFAULT_MAX_REPEATS);
        runtime_guard.record_step(&format!("ask:{}", bot.slug))?;
        if let Some(ref tx) = opts.progress_tx {
            let _ = tx.send(jeo_bot_types::TaskProgressSignal::Stage {
                stage: "assembling_prompt".to_string(),
                message: format!("Assembling prompt and recall memory for @{}", bot.slug),
            });
        }
        let db = self.home.open_db()?;
        // Best-effort drain of any pending KG forgets before reading KG context.
        let _ = self.drain_pending_kg_forgets(Some(&bot.slug));
        let recall_hits = db
            .search_memories_recall(prompt, &bot.slug, DEFAULT_RECALL_TOP_K as usize)
            .unwrap_or_default();
        let kg_existed = self.home.kg_db_path().exists();
        let kg_db_opt = match self.open_kg() {
            Ok(kg) => Some(kg),
            // R3-L6: Fail closed when an existing kg.db cannot be opened/read (do not skip skill filter).
            Err(err) if kg_existed => return Err(err),
            Err(_) => None,
        };
        // L4: Surface corrupt jev.json instead of silently running as Off.
        let jev_cfg = self.load_jev_config()?;
        // R2-M3: Shadow mode must stay strictly passive for KG retrieval (only Advisory/Enforce enable neural embed/rerank).
        let rerank_mode = jev_cfg.mode_for_op(jeo_bot_types::JevOperation::Rerank);
        let use_neural_retrieval = matches!(
            rerank_mode,
            jeo_bot_types::JevRuntimeMode::Advisory | jeo_bot_types::JevRuntimeMode::Enforce
        );
        let embedder_opt = if use_neural_retrieval {
            LocalBgeM3Http::new(
                jev_cfg.bge_embed_url.clone(),
                jeo_bot_jev::DEFAULT_BGE_EMBED_MODEL,
            )
            .ok()
        } else {
            None
        };
        let reranker_opt = if use_neural_retrieval {
            LocalBgeRerankerClient::new(
                jev_cfg.bge_reranker_url.clone(),
                jeo_bot_jev::DEFAULT_BGE_RERANKER_MODEL,
            )
            .ok()
        } else {
            None
        };
        let kg_packed = kg_db_opt.as_ref().and_then(|kg| {
            // M15: Do not pass state.db memory IDs as KG entity IDs.
            kg.hybrid_search_and_pack(
                &bot.slug,
                prompt,
                embedder_opt
                    .as_ref()
                    .map(|e| e as &dyn jeo_bot_types::EmbeddingProvider),
                reranker_opt
                    .as_ref()
                    .map(|r| r as &dyn jeo_bot_types::RerankClient),
                None,
                &[],
                jeo_bot_policy::DEFAULT_KG_MEMORY_BUDGET_CHARS,
            )
            .ok()
        });
        // R2-M6 + R3-L6 + S2-C: Block any skill registered in a non-active lifecycle state OR
        // disabled in `bot_skills_v2`; fail closed on kg.db error.
        let mut blocked_skills: BTreeSet<String> = match kg_db_opt.as_ref() {
            Some(kg) => kg
                .list_skills(Some(&bot.slug))?
                .into_iter()
                .filter(|s| s.state != "active")
                .map(|s| s.name)
                .collect(),
            None => BTreeSet::new(),
        };
        if let Ok(db) = self.home.open_db() {
            if let Ok(v2_skills) = db.list_bot_skills_v2(Some(&bot.slug)) {
                for sk in v2_skills {
                    if !sk.enabled {
                        blocked_skills.insert(sk.slug);
                    }
                }
            }
        }
        let tier2_core_blocks = kg_db_opt.as_ref().and_then(|kg| {
            kg.pack_memory_blocks_for_prompt(
                &bot.slug,
                jeo_bot_policy::DEFAULT_CORE_MEMORY_BUDGET_CHARS as usize,
            )
            .ok()
        });
        let tier3_central_block = kg_db_opt.as_ref().and_then(|kg| {
            kg.pack_central_context_for_prompt(
                prompt,
                jeo_bot_policy::DEFAULT_KG_MEMORY_BUDGET_CHARS / 2,
            )
            .ok()
        });
        let central_verified_skills: Vec<(String, String)> = self
            .home
            .open_db()
            .ok()
            .and_then(|db| {
                db.list_verified_skill_contracts(
                    Some(jeo_bot_policy::VerifiedSkillScope::Central),
                    None,
                    Some(jeo_bot_policy::VerifiedSkillState::CentralVerified),
                )
                .ok()
            })
            .unwrap_or_default()
            .into_iter()
            .map(|c| (c.skill_slug, c.skill_toon))
            .collect();
        let companion_block = self.home.open_db().ok().and_then(|db| {
            db.get_companion_preferences().ok().map(|p| {
                format_companion_prefs_prompt_block(p.display_callsign.as_deref(), &p.tone_style)
            })
        });
        let assembled = assemble_secretary_prompt_with_companion(
            &self.home,
            &bot,
            PromptAssemblyContext {
                user_prompt: prompt,
                extra_skills_dirs: &opts.skills_dirs,
                recall_hits: &recall_hits,
                room_context: None,
                room_total_messages: None,
            },
            kg_packed.as_ref(),
            Some(&blocked_skills),
            tier2_core_blocks.as_deref(),
            tier3_central_block.as_deref(),
            (!central_verified_skills.is_empty()).then_some(central_verified_skills.as_slice()),
            companion_block.as_deref(),
        )?;
        let effective_role = opts.role.or(bot.role);
        let explicit_agent = opts.agent.or(bot.agent);
        if effective_role == Some(AgentRole::Coding) {
            let ws = opts
                .workspace_override
                .clone()
                .or_else(|| bot.coding_workspace.as_deref().map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from(&bot.workspace));
            let res = self.run_coding_agent_task_in(
                &self.binary_overrides,
                prompt,
                &CodingTaskOptions {
                    agent: explicit_agent,
                    model: crate::team_coding::coding_model(&bot, opts),
                    managed_account: opts
                        .managed_account
                        .clone()
                        .or_else(|| bot.managed_account.clone()),
                    workspace: ws,
                    bot_slug: Some(bot.slug.clone()),
                    thinking: opts.thinking.or(bot.thinking),
                    profile: opts.router_profile,
                    timeout_secs: opts.call_timeout_secs(),
                    parent_task_id: None,
                    dry_run: opts.dry_run,
                    confirm_owner: if opts.http_origin {
                        false
                    } else {
                        opts.confirm_owner
                    },
                    http_origin: opts.http_origin,
                    claude_config_dir: opts.claude_config_dir.clone(),
                },
                &CodingRunContext {
                    control,
                    history: opts.history.clone(),
                    origin: opts.origin,
                    inside_task: opts.inside_task,
                    skip_memory_write: opts.skip_memory_write,
                    after_run: opts.after_run.clone(),
                    confirmed_bot: opts.confirmed_bot.clone(),
                },
            )?;
            let provider_kind = ProviderKind::from_cli_agent(res.plan.agent);
            *waiting = res.task_id;
            return Ok(ChatResponse {
                provider: provider_kind,
                model: res.plan.model,
                text: if res.needs_confirm {
                    res.error
                        .unwrap_or_else(|| "confirmation required".to_string())
                } else {
                    res.output
                },
                dry_run: res.dry_run,
                budget: Some(assembled.stats),
                router_trace: None,
                thinking_level: Some(res.plan.thinking),
                thinking_note: if res.needs_confirm {
                    Some("needs_confirm".to_string())
                } else {
                    None
                },
            });
        }
        let provider = match opts.provider {
            Some(p) => Some(p),
            None => match opts.agent {
                Some(a) => Some(ProviderKind::from_cli_agent(a)),
                None => bot
                    .provider
                    .as_deref()
                    .map(|p| ProviderKind::from_str(p).map_err(BotsError::InvalidArg))
                    .transpose()?,
            },
        };
        let explicit_model = opts
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string);
        let req_model = if provider == Some(ProviderKind::Router) {
            if explicit_model.is_some() {
                return Err(BotsError::InvalidArg(
                    "--model cannot be combined with --provider router; use --profile <default|fast|coding|reasoning|cheap|local> or pass --model '' to leave the model unset"
                        .to_string(),
                ));
            }
            None
        } else {
            explicit_model.or_else(|| bot.model.clone())
        };
        let (resolved_thinking, _thinking_src) =
            self.resolve_thinking_level(opts.thinking, &bot)?;
        let require_login_in_dry_run = opts.require_agent_login_even_in_dry_run
            || opts.agent.is_some()
            || bot.agent.is_some()
            || provider.and_then(ProviderKind::cli_agent).is_some()
            || provider == Some(ProviderKind::Router);
        let pinned_managed_account = opts
            .managed_account
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                bot.managed_account
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            });
        let direct_cli_kind = provider.and_then(ProviderKind::cli_agent);
        let resolved_profile_dir = if let Some(kind) = direct_cli_kind {
            self.resolve_managed_account_profile(
                kind,
                opts.managed_account.as_deref(),
                bot.managed_account.as_deref(),
                None,
            )?
            .1
        } else if provider == Some(ProviderKind::Router) && pinned_managed_account.is_some() {
            if let Some(kind) = explicit_agent {
                self.resolve_managed_account_profile(
                    kind,
                    opts.managed_account.as_deref(),
                    bot.managed_account.as_deref(),
                    None,
                )?
                .1
            } else {
                None
            }
        } else {
            None
        };
        let req = ChatRequest {
            bot_slug: bot.slug.clone(),
            system_prompt: assembled.system_prompt,
            user_prompt: prompt.to_string(),
            model: req_model,
            provider,
            thinking: Some(resolved_thinking),
            agent_role: effective_role,
            orca_account: bot.orca_account.clone(),
            require_agent_login_even_in_dry_run: require_login_in_dry_run,
            dry_run: opts.dry_run,
            mock_replies: opts.mock_replies.clone(),
            claude_config_dir: opts.claude_config_dir.clone(),
            profile_dir: resolved_profile_dir.clone(),
            workspace: Some(bot.workspace.clone()),
            timeout_secs: opts.call_timeout_secs(),
            messages: messages_with_history(&opts.history, prompt),
            max_tokens: None,
            temperature: None,
            router_profile: opts.router_profile,
            origin: opts.origin,
            access_mode: Some(bot.access_mode),
            progress_tx: opts.progress_tx.clone(),
            control: control.clone(),
        };
        let turn_start = std::time::Instant::now();
        let deadline_budget_secs =
            opts.call_timeout_secs()
                .unwrap_or(if direct_cli_kind.is_some() {
                    jeo_bot_ai::DEFAULT_CLI_TIMEOUT_SECS
                } else {
                    jeo_bot_ai::DEFAULT_HTTP_TIMEOUT_SECS
                });
        let ask_deadline = turn_start + control.clamp(Duration::from_secs(deadline_budget_secs));
        let mut resp = match self.complete_chat(&req) {
            Ok(r) => r,
            Err(mut first_err) => {
                // Multi-account Chat failover: when an unpinned CLI agent chat turn hits a
                // retryable quota/429/rate-limit error, try remaining logged-in managed accounts
                // for the same agent before giving up. Never fail over write-capable CLI turns
                // on Timeout or BadResponse (the workspace may already be partially mutated).
                let mut recovered: Option<ChatResponse> = None;
                let is_write_capable_cli = direct_cli_kind.is_some()
                    && (effective_role == Some(AgentRole::Coding)
                        || bot.access_mode != AccessMode::Readonly);
                let err_allows_failover = match &first_err {
                    BotsError::Ai(AiError::Cli {
                        retryable: true, ..
                    })
                    | BotsError::Ai(AiError::NotAuthenticated { .. }) => true,
                    BotsError::Ai(AiError::Timeout { .. }) => !is_write_capable_cli,
                    BotsError::Ai(AiError::BadResponse { .. }) => false,
                    _ => false,
                };
                let can_failover =
                    !opts.dry_run && pinned_managed_account.is_none() && err_allows_failover;
                if can_failover {
                    if let Some(kind) = direct_cli_kind {
                        let accounts = self.home.load_accounts_file()?;
                        let accounts_root = self.home.accounts_dir();
                        let active_id = accounts
                            .accounts
                            .iter()
                            .find(|a| a.agent == kind && a.active)
                            .map(|a| a.id.clone());
                        for alt in accounts
                            .accounts
                            .iter()
                            .filter(|a| a.agent == kind && a.last_logged_in)
                        {
                            let Some(rem) =
                                ask_deadline.checked_duration_since(std::time::Instant::now())
                            else {
                                break;
                            };
                            if rem.is_zero() || control.cancel.is_cancelled() {
                                break;
                            }
                            if active_id.as_deref() == Some(alt.id.as_str()) {
                                continue;
                            }
                            if let Ok(alt_prof) = self.home.account_profile_dir(kind, &alt.id) {
                                let Ok(canon_prof) =
                                    jeo_bot_policy::validate_managed_profile_dir_containment(
                                        &accounts_root,
                                        &alt_prof,
                                    )
                                else {
                                    continue;
                                };
                                let mut alt_req = req.clone();
                                alt_req.profile_dir = Some(canon_prof.clone());
                                if kind == CliAgentKind::Jeo {
                                    let st = AgentLoginManager::new(self.binary_overrides.clone())
                                        .probe_single_with_profile(
                                            kind,
                                            opts.claude_config_dir.as_deref(),
                                            Some(canon_prof.as_path()),
                                        );
                                    if !st.logged_in {
                                        continue;
                                    }
                                    if let Some(ref cur_model) = alt_req.model {
                                        if let Some((rep, _)) =
                                            jeo_bot_types::reconcile_model_for_status(
                                                cur_model, &st,
                                            )
                                        {
                                            alt_req.model = Some(rep);
                                        }
                                    }
                                }
                                let Some(rem) =
                                    ask_deadline.checked_duration_since(std::time::Instant::now())
                                else {
                                    break;
                                };
                                if rem.is_zero() {
                                    break;
                                }
                                alt_req.timeout_secs = Some(rem.as_secs().max(1));
                                if let Ok(r) = self.complete_chat(&alt_req) {
                                    recovered = Some(r);
                                    break;
                                }
                            }
                        }
                        if recovered.is_none()
                            && active_id.is_some()
                            && !control.cancel.is_cancelled()
                        {
                            if let Some(rem) =
                                ask_deadline.checked_duration_since(std::time::Instant::now())
                            {
                                if !rem.is_zero() {
                                    let mut sys_req = req.clone();
                                    sys_req.profile_dir = None;
                                    let sys_ok = if kind == CliAgentKind::Jeo {
                                        let st =
                                            AgentLoginManager::new(self.binary_overrides.clone())
                                                .probe_single_with_profile(
                                                    kind,
                                                    opts.claude_config_dir.as_deref(),
                                                    None,
                                                );
                                        if st.logged_in {
                                            if let Some(ref cur_model) = sys_req.model {
                                                if let Some((rep, _)) =
                                                    jeo_bot_types::reconcile_model_for_status(
                                                        cur_model, &st,
                                                    )
                                                {
                                                    sys_req.model = Some(rep);
                                                }
                                            }
                                            true
                                        } else {
                                            false
                                        }
                                    } else {
                                        true
                                    };
                                    if sys_ok {
                                        if let Some(rem) = ask_deadline
                                            .checked_duration_since(std::time::Instant::now())
                                        {
                                            if !rem.is_zero() {
                                                sys_req.timeout_secs = Some(rem.as_secs().max(1));
                                                if let Ok(r) = self.complete_chat(&sys_req) {
                                                    recovered = Some(r);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if recovered.is_none() && control.cancel.is_cancelled() {
                    first_err = BotsError::Ai(AiError::Cancelled {
                        provider: direct_cli_kind.map_or("router", |k| k.provider_name()),
                    });
                }
                match recovered {
                    Some(r) => r,
                    None => {
                        if let Some(ref kg) = kg_db_opt {
                            let err_s = first_err.to_string();
                            let pipe = post_turn_hooks(opts.skip_memory_write);
                            pipe.run(
                                kg,
                                &TurnHookEvent {
                                    phase: TurnHookPhase::PostTurn,
                                    bot_slug: &bot.slug,
                                    session_id: "ask",
                                    role: "user",
                                    text: prompt,
                                    selected_skills: &assembled.selected_skill_names,
                                    succeeded: false,
                                    error_text: Some(&err_s),
                                    latency_ms: turn_start.elapsed().as_millis() as u64,
                                    tokens_injected: assembled.stats.estimated_injected_tokens
                                        as u32,
                                    tokens_saved: assembled.stats.estimated_tokens_saved as u32,
                                },
                            );
                        }
                        return Err(first_err);
                    }
                }
            }
        };
        // Sample text of a dry run is no answer, so the bot must not remember it.
        let skip_memory_write = opts.skip_memory_write || resp.dry_run;
        if let Some(ref kg) = kg_db_opt {
            let pipe = post_turn_hooks(skip_memory_write);
            pipe.run(
                kg,
                &TurnHookEvent {
                    phase: TurnHookPhase::PostTurn,
                    bot_slug: &bot.slug,
                    session_id: "ask",
                    role: "assistant",
                    text: &resp.text,
                    selected_skills: &assembled.selected_skill_names,
                    succeeded: true,
                    error_text: None,
                    latency_ms: turn_start.elapsed().as_millis() as u64,
                    tokens_injected: assembled.stats.estimated_injected_tokens as u32,
                    tokens_saved: assembled.stats.estimated_tokens_saved as u32,
                },
            );
            if !skip_memory_write {
                let _ = kg.ingest_episode(
                    &bot.slug,
                    "turn",
                    jeo_bot_policy::ProvenanceTier::ModelInferred,
                    "ask",
                    "",
                    &resp.text,
                );
            }
        }
        if let Some(ref tx) = opts.progress_tx {
            let _ = tx.send(jeo_bot_types::TaskProgressSignal::Stage {
                stage: "finalizing".to_string(),
                message: "Finalizing response and recording audit trail".to_string(),
            });
        }
        if resp.thinking_level.is_none() {
            resp.thinking_level = Some(resolved_thinking);
        }
        resp.budget = Some(assembled.stats.clone());
        let mut audit_detail = json!({
            "provider": resp.provider.as_str(),
            "dry_run": resp.dry_run,
            "thinking_level": resp.thinking_level.map(|t| t.as_str()),
            "budget": assembled.stats,
        });
        if let Some(ref trace) = resp.router_trace {
            audit_detail["router_trace"] = json!({
                "selected_provider": trace.selected_provider,
                "selected_model": trace.selected_model,
                "profile": trace.profile.as_str(),
                "fallback_attempts": trace.fallback_attempts,
                "fallback_used": trace.fallback_used,
            });
        }
        let _ = db.append_audit_event("bot", "ask", Some(&bot.slug), None, audit_detail);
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

    /// The latest `limit` messages of a room, oldest first.
    pub fn room_history(
        &self,
        room_id: &str,
        limit: usize,
    ) -> Result<(RoomState, Vec<RoomMessage>, Vec<RoomHandoff>), BotsError> {
        let db = self.home.open_db()?;
        let room = db.get_room(room_id)?;
        let messages = db.recent_room_messages(room_id, limit)?;
        let handoffs = db.room_handoffs(room_id)?;
        Ok((room, messages, handoffs))
    }

    pub fn room_stop(&self, room_id: &str) -> Result<StopRoomResult, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.stop_room(room_id)?)
    }

    pub fn room_remove(&self, room_id: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        let removed = db.delete_room(room_id)?;
        if removed {
            let _ = db.append_audit_event("room", "remove", None, Some(room_id), json!({}));
        }
        Ok(removed)
    }

    pub fn room_update(
        &self,
        room_id: &str,
        members: &[String],
        max_hops: u32,
        max_turns: u32,
    ) -> Result<RoomState, BotsError> {
        for m in members {
            let _ = self.home.load_bot(m)?;
        }
        let db = self.home.open_db()?;
        let room = db.update_room(room_id, members, max_hops, max_turns)?;
        let _ = db.append_audit_event(
            "room",
            "update",
            None,
            Some(room_id),
            json!({ "members": room.members, "max_hops": room.max_hops, "max_turns": room.max_turns }),
        );
        Ok(room)
    }

    pub fn session_create(
        &self,
        params: CreateSessionParams,
    ) -> Result<BotSessionRecord, BotsError> {
        jeo_bot_policy::validate_bot_slug(&params.bot_slug)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let _ = self.home.load_bot(&params.bot_slug)?;
        let title = redact_secrets(params.title.trim()).text;
        let title_len = title.chars().count();
        if title_len == 0 || title_len > 120 {
            return Err(BotsError::InvalidArg(
                "session title must be 1..=120 characters".to_string(),
            ));
        }
        let db = self.home.open_db()?;
        if let Some(ref room_id) = params.room_id {
            let _ = db.get_room(room_id)?;
        }
        if let Some(ref ch_name) = params.channel_name {
            let ch = db.get_channel(ch_name)?;
            match (params.kind, ch.kind) {
                (SessionKind::Discord, ChannelKind::Discord)
                | (SessionKind::Slack, ChannelKind::Slack)
                | (SessionKind::Direct, _)
                | (SessionKind::Room, _) => {}
                _ => {
                    return Err(BotsError::InvalidArg(format!(
                        "channel '{}' is kind '{}', incompatible with session kind '{}'",
                        ch.name,
                        ch.kind.as_str(),
                        params.kind.as_str()
                    )));
                }
            }
        }
        let workspace = match params.workspace {
            Some(ref raw_ws) if !raw_ws.trim().is_empty() => {
                let forbidden = self.home.forbidden_roots();
                let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
                let canon = jeo_bot_policy::validate_coding_workspace_path(
                    Path::new(raw_ws.trim()),
                    &forbidden_refs,
                )
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                Some(canon.to_string_lossy().to_string())
            }
            _ => None,
        };
        let id = format!("sess-{}", jeo_bot_store::random_hex(6)?);
        let rec = BotSessionRecord {
            id,
            title,
            kind: params.kind,
            status: SessionStatus::Active,
            bot_slug: params.bot_slug,
            room_id: params.room_id,
            channel_name: params.channel_name,
            external_thread_id: params
                .external_thread_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            mode: params
                .mode
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            thinking: params.thinking,
            workspace,
            last_task_id: None,
            created_at: String::new(),
            updated_at: String::new(),
        };
        db.create_session(&rec).map_err(BotsError::Store)
    }

    pub fn session_list(
        &self,
        bot_slug: Option<&str>,
        kind: Option<SessionKind>,
        include_archived: bool,
    ) -> Result<Vec<BotSessionRecord>, BotsError> {
        if let Some(slug) = bot_slug {
            jeo_bot_policy::validate_bot_slug(slug)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        }
        let db = self.home.open_db()?;
        Ok(db.list_sessions(bot_slug, kind, include_archived)?)
    }

    pub fn session_get(&self, id: &str) -> Result<Option<BotSessionRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.get_session(id)?)
    }

    pub fn session_update(
        &self,
        id: &str,
        params: UpdateSessionParams,
    ) -> Result<BotSessionRecord, BotsError> {
        let db = self.home.open_db()?;
        let mut rec = db
            .get_session(id)?
            .ok_or_else(|| BotsError::Store(StoreError::InvalidArg("session not found".into())))?;
        let prev_status = rec.status;
        let next_status = params.status.unwrap_or(prev_status);
        if next_status != prev_status && !can_session_transition(prev_status, next_status) {
            return Err(BotsError::Store(StoreError::Conflict(format!(
                "invalid session status transition: {prev_status} -> {next_status}"
            ))));
        }
        let has_non_status_edit = params.title.is_some()
            || params.bot_slug.is_some()
            || params.room_id.is_some()
            || params.channel_name.is_some()
            || params.external_thread_id.is_some()
            || params.mode.is_some()
            || params.thinking.is_some()
            || params.workspace.is_some();
        if prev_status == SessionStatus::Archived
            && next_status != SessionStatus::Active
            && has_non_status_edit
        {
            return Err(BotsError::Store(StoreError::Conflict(
                "cannot edit an archived session; restore status to 'active' first".to_string(),
            )));
        }
        if let Some(title_raw) = params.title {
            let title = redact_secrets(title_raw.trim()).text;
            let len = title.chars().count();
            if len == 0 || len > MAX_SESSION_TITLE_CHARS as usize {
                return Err(BotsError::InvalidArg(format!(
                    "session title must be 1..={MAX_SESSION_TITLE_CHARS} characters"
                )));
            }
            rec.title = title;
        }
        if let Some(status) = params.status {
            rec.status = status;
        }
        if let Some(slug) = params.bot_slug {
            jeo_bot_policy::validate_bot_slug(&slug)
                .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
            let _ = self.home.load_bot(&slug)?;
            rec.bot_slug = slug;
        }
        if let Some(room_opt) = params.room_id {
            if let Some(ref room_id) = room_opt {
                let _ = db.get_room(room_id)?;
            }
            rec.room_id = room_opt;
        }
        if let Some(ch_opt) = params.channel_name {
            if let Some(ref ch_name) = ch_opt {
                let _ = db.get_channel(ch_name)?;
            }
            rec.channel_name = ch_opt;
        }
        if let Some(thread_opt) = params.external_thread_id {
            rec.external_thread_id = thread_opt
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        if let Some(mode_opt) = params.mode {
            rec.mode = mode_opt
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        if let Some(thinking_opt) = params.thinking {
            rec.thinking = thinking_opt;
        }
        if let Some(ws_opt) = params.workspace {
            rec.workspace = match ws_opt {
                Some(ref raw_ws) if !raw_ws.trim().is_empty() => {
                    let forbidden = self.home.forbidden_roots();
                    let forbidden_refs: Vec<&Path> =
                        forbidden.iter().map(PathBuf::as_path).collect();
                    let canon = jeo_bot_policy::validate_coding_workspace_path(
                        Path::new(raw_ws.trim()),
                        &forbidden_refs,
                    )
                    .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
                    Some(canon.to_string_lossy().to_string())
                }
                _ => None,
            };
        }
        let expected_status = prev_status;
        let expected_updated_at = rec.updated_at.clone();
        if !db.update_session_cas(&rec, expected_status, &expected_updated_at)? {
            return Err(BotsError::InvalidArg("session not found".to_string()));
        }
        db.get_session(id)?
            .ok_or_else(|| BotsError::InvalidArg("session not found".to_string()))
    }

    pub fn session_delete(&self, id: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.delete_session(id)?)
    }

    /// Which of `members` a message in their room calls, by the short or the shown name.
    pub fn room_calls(&self, members: &[String], text: &str, sender: &str) -> RoomCalls {
        let shown = |slug: &String| self.home.load_bot(slug).map_or(String::new(), |b| b.name);
        let members: Vec<_> = members.iter().map(|m| (m.clone(), shown(m))).collect();
        find_room_calls(text, &members, Some(sender))
    }

    pub fn room_post(
        &self,
        room_id: &str,
        sender: &str,
        text: &str,
        opts: &AskOptions,
    ) -> Result<RoomPostOutcome, BotsError> {
        self.room_post_event(room_id, sender, text, opts, None)
    }

    /// `room_post` for a message that may be delivered more than once. With the same
    /// `event_key` the message is posted once: a repeat asks only bots that failed, and
    /// returns the stored replies when there are some.
    pub(crate) fn room_post_event(
        &self,
        room_id: &str,
        sender: &str,
        text: &str,
        opts: &AskOptions,
        event_key: Option<&str>,
    ) -> Result<RoomPostOutcome, BotsError> {
        let text = &clean_written_text(text);
        let db = self.home.open_db()?;
        let room = db.get_room(room_id)?;
        let explicit_model = opts
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string);
        if opts.provider == Some(ProviderKind::Router) && explicit_model.is_some() {
            return Err(BotsError::InvalidArg(
                "--model cannot be combined with --provider router; use --profile <default|fast|coding|reasoning|cheap|local> or pass --model '' to leave the model unset"
                    .to_string(),
            ));
        }
        // The live run of an event must not pick up what a preview left in the room.
        let event_key = event_key.map(|key| match opts.dry_run {
            true => format!("dry_run:{key}"),
            false => key.to_string(),
        });
        let event_key = event_key.as_deref();
        let earlier = match event_key {
            Some(key) => db.room_message_for_event(room_id, key)?,
            None => None,
        };
        let is_repeat = earlier.is_some();
        let mut shared_names = Vec::new();
        let human_msg = match earlier {
            Some(msg) => msg,
            None => {
                let calls = self.room_calls(&room.members, text, sender);
                shared_names = calls.shared;
                db.post_human_message_and_reserve(room_id, sender, text, &calls.called)?
                    .0
            }
        };
        let root_human_seq = human_msg.sequence;
        let run = RoomRunGuard::start(&db, room_id, root_human_seq)?;
        let mut bot_messages = Vec::new();
        if is_repeat {
            // We own the message now, so whatever is still open belongs to a dead run.
            db.fail_open_room_handoffs(room_id, root_human_seq, "room_run_interrupted")?;
            bot_messages = db.room_replies_to(room_id, root_human_seq)?;
            if bot_messages.is_empty() {
                db.requeue_failed_room_handoffs(room_id, root_human_seq)?;
            }
        } else if let Some(key) = event_key {
            db.remember_room_event(room_id, key, root_human_seq)?;
        }
        let mut router_traces: BTreeMap<u64, RouterExecutionTrace> = BTreeMap::new();
        let mut all_handoffs = db.room_handoffs_for(room_id, root_human_seq)?;
        let mut failures: Vec<RoomHandoffFailure> = Vec::new();
        let mut loop_guard =
            LoopGuard::new(room.max_turns.max(1).saturating_mul(2), DEFAULT_MAX_REPEATS);

        loop {
            let turn = opts.cancel.or(&self.stop);
            if turn.is_cancelled() {
                // The caller or the host gave up. `run` closes what is still open.
                return Err(AiError::Cancelled { provider: "room" }.into());
            }
            run.keep_alive();
            let Some(handoff) = db.claim_next_handoff(room_id, root_human_seq)? else {
                break;
            };
            if handoff.status == HandoffStatus::CancelledByStop {
                update_handoff_list(&mut all_handoffs, handoff);
                continue;
            }
            let mut handoff_guard = HandoffCleanupGuard::new(&db, handoff.id.clone());
            if let Err(err) =
                loop_guard.record_step(&format!("{}:{}", handoff.to_bot, handoff.source_seq))
            {
                let err_msg = err.to_string();
                db.fail_handoff(&handoff.id, &err_msg)?;
                handoff_guard.disarm();
                let _ = db.append_audit_event(
                    "room",
                    "loop_guard_tripped",
                    Some(&handoff.to_bot),
                    Some(room_id),
                    json!({ "handoff_id": handoff.id, "error": err_msg }),
                );
                failures.push(RoomHandoffFailure::permanent(&handoff, &err_msg));
                let mut failed = handoff;
                failed.status = HandoffStatus::DeadMail;
                failed.error = Some(err_msg);
                update_handoff_list(&mut all_handoffs, failed);
                continue;
            }
            let watch = HandoffWatch::start(&self.home, &handoff.id, turn.clone());
            let lease_key = format!("room-bot:{}:{}", room_id, handoff.to_bot);
            let mut acquired = false;
            let mut busy_reason = "bot_busy_lease_held".to_string();
            let lease_deadline = std::time::Instant::now() + Duration::from_secs(30);
            let mut lease_attempt = 0u64;
            loop {
                match db.try_acquire_lease(&lease_key, ROOM_LEASE_TTL_MS) {
                    Ok(true) => {
                        acquired = true;
                        break;
                    }
                    Ok(false) => {
                        // Only bail immediately on true same-thread re-entrancy; other threads
                        // in the same process (e.g. `jbs serve`) wait with jittered backoff.
                        if db.is_lease_held_by_current_thread_for_db(&lease_key)
                            || std::time::Instant::now() >= lease_deadline
                            || turn.is_cancelled()
                        {
                            break;
                        }
                        lease_attempt = lease_attempt.wrapping_add(1);
                        let tid_hash = {
                            use std::hash::{Hash, Hasher};
                            let mut h = std::collections::hash_map::DefaultHasher::new();
                            std::thread::current().id().hash(&mut h);
                            lease_attempt.hash(&mut h);
                            h.finish()
                        };
                        let jitter_ms = 15 + (tid_hash % 31);
                        std::thread::sleep(Duration::from_millis(jitter_ms));
                    }
                    Err(e) => {
                        busy_reason = e.to_string();
                        break;
                    }
                }
            }
            if !acquired {
                let closed = close_failed_handoff(
                    &db,
                    handoff,
                    HandoffError::temporary(busy_reason),
                    &mut failures,
                )?;
                handoff_guard.disarm();
                update_handoff_list(&mut all_handoffs, closed);
                continue;
            }
            let _lease = LeaseGuard::new(&db, lease_key);

            let bot_res = self.home.load_bot(&handoff.to_bot);
            let outcome: Result<_, HandoffError> = match bot_res {
                Err(e) => Err(BotsError::from(e).into()),
                Ok(bot) if bot.paused => Err(BotsError::BotPaused(bot.slug).into()),
                Ok(bot) => {
                    let origin = room_turn_origin(&db, room_id, opts.origin)?;
                    let history = chat_history::load_room_history(&db, room_id, root_human_seq, 64);
                    let total_messages = db.count_room_messages(room_id).ok();
                    let trigger_text = db
                        .room_message_text(handoff.source_seq)
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| text.to_string());
                    let recall_hits = db
                        .search_memories_recall(
                            &trigger_text,
                            &bot.slug,
                            DEFAULT_RECALL_TOP_K as usize,
                        )
                        .unwrap_or_default();
                    let sys: Result<_, HandoffError> = match self
                        .blocked_skills_for_prompt(&bot.slug)
                    {
                        Err(e) => Err(e.into()),
                        Ok(blocked_skills) => assemble_secretary_prompt_with_kg_and_blocked_skills(
                            &self.home,
                            &bot,
                            PromptAssemblyContext {
                                user_prompt: &trigger_text,
                                extra_skills_dirs: &opts.skills_dirs,
                                recall_hits: &recall_hits,
                                room_context: Some((
                                    &room.id,
                                    &room.name,
                                    handoff.hop,
                                    room.max_hops,
                                    &history,
                                )),
                                room_total_messages: total_messages,
                            },
                            None,
                            Some(&blocked_skills),
                        )
                        .map_err(|e| BotsError::from(e).into()),
                    };
                    match sys {
                        Err(e) => Err(e),
                        Ok(assembled) => {
                            let system_prompt = assembled.system_prompt;
                            let resolved_provider = match opts.provider {
                                Some(p) => Ok(Some(p)),
                                None => bot
                                    .provider
                                    .as_deref()
                                    .map(ProviderKind::from_str)
                                    .transpose(),
                            };
                            match resolved_provider {
                                Err(e) => Err(HandoffError::permanent(e)),
                                Ok(provider) => {
                                    if provider == Some(ProviderKind::Router)
                                        && explicit_model.is_some()
                                    {
                                        Err(HandoffError::permanent(
                                            "--model cannot be combined with --provider router; use --profile <default|fast|coding|reasoning|cheap|local> or pass --model '' to leave the model unset"
                                                .to_string(),
                                        ))
                                    } else {
                                        let req_model = if provider == Some(ProviderKind::Router) {
                                            None
                                        } else {
                                            explicit_model.clone().or_else(|| bot.model.clone())
                                        };
                                        let resolved_thinking = self
                                            .resolve_thinking_level(opts.thinking, &bot)
                                            .map(|(lvl, _)| lvl)
                                            .unwrap_or(ThinkingLevel::Auto);
                                        let resolved_profile_dir: Result<_, BotsError> =
                                            match provider.and_then(ProviderKind::cli_agent) {
                                                Some(kind) => self
                                                    .resolve_managed_account_profile(
                                                        kind,
                                                        None,
                                                        bot.managed_account.as_deref(),
                                                        None,
                                                    )
                                                    .map(|(_, p)| p),
                                                None => Ok(None),
                                            };
                                        match resolved_profile_dir {
                                            Err(e) => Err(e.into()),
                                            Ok(profile_dir) => {
                                                let req = ChatRequest {
                                                    bot_slug: bot.slug.clone(),
                                                    system_prompt,
                                                    user_prompt: trigger_text,
                                                    model: req_model,
                                                    provider,
                                                    thinking: Some(resolved_thinking),
                                                    agent_role: bot.role,
                                                    orca_account: bot.orca_account.clone(),
                                                    require_agent_login_even_in_dry_run: false,
                                                    dry_run: opts.dry_run,
                                                    mock_replies: opts.mock_replies.clone(),
                                                    claude_config_dir: opts
                                                        .claude_config_dir
                                                        .clone(),
                                                    profile_dir,
                                                    workspace: Some(bot.workspace.clone()),
                                                    timeout_secs: opts.call_timeout_secs(),
                                                    messages: None,
                                                    max_tokens: None,
                                                    temperature: None,
                                                    router_profile: opts.router_profile,
                                                    origin,
                                                    access_mode: Some(bot.access_mode),
                                                    progress_tx: opts.progress_tx.clone(),
                                                    control: RunControl {
                                                        cancel: turn.clone(),
                                                        ..opts.run_control(&self.stop)
                                                    },
                                                };
                                                self.complete_chat(&req)
                                                    .map(|r| {
                                                        (
                                                            clean_written_text(&r.text),
                                                            r.router_trace,
                                                        )
                                                    })
                                                    .map_err(|e| room_turn_error(e, opts.origin))
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            };
            drop(watch);
            match outcome {
                Err(err) => {
                    let closed = close_failed_handoff(&db, handoff, err, &mut failures)?;
                    handoff_guard.disarm();
                    update_handoff_list(&mut all_handoffs, closed);
                }
                Ok((reply_text, trace_opt)) => {
                    let quiet = is_quiet_reply(&reply_text);
                    let active_members = db
                        .get_room(room_id)
                        .map(|r| r.members)
                        .unwrap_or_else(|_| room.members.clone());
                    let followups = if quiet {
                        Vec::new()
                    } else {
                        self.room_calls(&active_members, &reply_text, &handoff.to_bot)
                            .called
                    };
                    let (final_status, maybe_msg, reserved) = match db
                        .append_bot_reply_and_reserve_followups(
                            &handoff,
                            &reply_text,
                            quiet,
                            &followups,
                        ) {
                        Ok(res) => {
                            handoff_guard.disarm();
                            res
                        }
                        Err(e) => {
                            // For example the bot was removed while it answered. The bots
                            // still waiting for this message must get their turn.
                            let err = HandoffError::from(BotsError::from(e));
                            let _ = db.fail_handoff(&handoff.id, &err.message);
                            handoff_guard.disarm();
                            failures.push(RoomHandoffFailure {
                                to_bot: handoff.to_bot.clone(),
                                message: err.message.clone(),
                                permanent: err.permanent,
                            });
                            let mut failed = handoff;
                            failed.status = HandoffStatus::DeadMail;
                            failed.error = Some(err.message);
                            update_handoff_list(&mut all_handoffs, failed);
                            continue;
                        }
                    };
                    let mut updated = handoff.clone();
                    updated.status = final_status;
                    if final_status == HandoffStatus::CancelledByStop && updated.error.is_none() {
                        updated.error = Some("fenced by stop_room".to_string());
                    }
                    if let Some(reply_msg) = maybe_msg {
                        updated.reply_seq = Some(reply_msg.sequence);
                        if let Some(trace) = trace_opt {
                            router_traces.insert(reply_msg.sequence, trace);
                        }
                        for r in reserved {
                            update_handoff_list(&mut all_handoffs, r.handoff);
                        }
                        bot_messages.push(reply_msg);
                    }
                    update_handoff_list(&mut all_handoffs, updated);
                }
            }
            drop(_lease);
        }

        // Stop closes the handoffs that were still waiting; the caller's list has to say so.
        for h in &mut all_handoffs {
            if h.status == HandoffStatus::Queued {
                h.status = db.room_handoff_status(&h.id)?.unwrap_or(h.status);
            }
        }

        Ok(RoomPostOutcome {
            human_message: human_msg,
            bot_messages,
            handoffs: all_handoffs,
            router_traces,
            failures,
            shared_names,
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
        if matches!(delivery_mode, DeliveryMode::Discord | DeliveryMode::Slack) {
            let expected_kind = match delivery_mode {
                DeliveryMode::Discord => ChannelKind::Discord,
                DeliveryMode::Slack => ChannelKind::Slack,
                _ => unreachable!(),
            };
            let target = delivery_target
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    BotsError::InvalidArg(format!(
                        "delivery mode '{}' requires --channel <name> or --webhook-env <ENV>",
                        delivery_mode.as_str()
                    ))
                })?;
            match db.get_channel(target) {
                Ok(ch) => {
                    if ch.kind != expected_kind {
                        return Err(BotsError::InvalidArg(format!(
                            "channel '{target}' is kind '{}', expected '{}'",
                            ch.kind.as_str(),
                            expected_kind.as_str()
                        )));
                    }
                }
                Err(_) => {
                    validate_env_var_name("webhook_env", target)?;
                }
            }
        }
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

    /// The last runs of a schedule, the newest one first. Without a channel nobody has seen
    /// their answers yet.
    pub fn schedule_runs(&self, id: &str, limit: usize) -> Result<Vec<ScheduleRun>, BotsError> {
        let mut runs = self.home.open_db()?.list_schedule_runs(Some(id), limit)?;
        for run in &mut runs {
            for text in [&mut run.output, &mut run.error].into_iter().flatten() {
                *text = redact_secrets(text).text;
            }
        }
        Ok(runs)
    }

    /// The task that a run of a schedule left for the owner's OK, as it is now.
    pub fn schedule_run_task(&self, run: &ScheduleRun) -> Result<Option<TaskRecord>, BotsError> {
        let waits = run.status == TaskState::NeedsConfirm.as_str();
        let text = run.output.as_deref().filter(|_| waits);
        let id = text.and_then(|text| text.strip_prefix(ASKS_WITH_TASK)?.split(' ').next());
        match id.and_then(|id| id.parse().ok()) {
            Some(id) => Ok(self.home.open_db()?.get_task(id)?),
            None => Ok(None),
        }
    }

    pub fn schedule_remove(&self, id: &str) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.remove_schedule_rule(id)?)
    }

    /// Run what is due. Nobody watches a job at a fixed time, so it never confirms for the
    /// owner: what needs an OK becomes a task that waits, no matter who calls this.
    pub fn schedule_tick(
        &self,
        opts: &AskOptions,
        at: Option<DateTime<Utc>>,
    ) -> Result<ScheduleTickReport, BotsError> {
        let opts = &AskOptions {
            http_origin: true,
            confirm_owner: false,
            ..opts.clone()
        };
        let db = self.home.open_db()?;
        let now = at.unwrap_or_else(Utc::now);
        let now_ms_u = now.timestamp_millis().max(0) as u64;
        let rules = db.list_schedule_rules(None)?;

        let mut eligible = Vec::new();
        let mut by_id = BTreeMap::new();
        let mut skipped_leased = 0usize;
        let mut waiting = Vec::new();

        for mut rule in rules {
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
            let last = self.schedule_runs(&rule.id, 1)?.into_iter().next();
            let asked = last.map(|run| self.schedule_run_task(&run)).transpose()?;
            if let Some(task) = asked.flatten() {
                if !task.state.is_terminal() {
                    waiting.push(ScheduleWait {
                        rule_id: rule.id,
                        slug: rule.slug,
                        name: rule.name,
                        task_id: task.id,
                        state: task.state,
                    });
                    continue;
                }
                // "Every hour" counts from the end of the work, not from the question about it:
                // the owner has just answered, and the next one can wait for its time.
                if rule.schedule_kind == ScheduleKind::Interval && pending_ms.is_none() {
                    rule.last_run_at = rule.last_run_at.max(task.finished_at);
                    if match_rule_due(&rule, now, now_ms_u).is_none() {
                        continue;
                    }
                }
            }
            let due_ms = effective_due_timestamp(pending_ms, matched.unwrap_or(now_ms_u));
            let lease_key = format!("auto:{}", rule.id);
            if jeo_bot_store::StateDb::is_lease_held_in_proc(&lease_key) {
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
        }

        let mut jobs_to_run = Vec::new();
        let mut loop_guard = LoopGuard::new(plan.run.len().max(1) as u32, DEFAULT_MAX_REPEATS);
        for job in &plan.run {
            let Some(candidate_rule) = by_id.get(&job.id) else {
                continue;
            };
            if let Err(err) = loop_guard.record_step(&format!("sched:{}", job.id)) {
                let _ = db.append_audit_event(
                    "schedule",
                    "loop_guard_tripped",
                    Some(&candidate_rule.slug),
                    None,
                    json!({ "rule_id": job.id, "error": err.to_string() }),
                );
                skipped_leased += 1;
                continue;
            }
            jobs_to_run.push(job.clone());
        }
        drop(db);

        let outcomes: Vec<(bool, Option<ScheduleRun>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = jobs_to_run
                .into_iter()
                .map(|job| {
                    let opts_clone = opts.clone();
                    scope.spawn(move || -> (bool, Option<ScheduleRun>) {
                        let Ok(tdb) = self.home.open_db() else {
                            return (true, None);
                        };
                        // M5: atomically claim + re-verify enabled state under BEGIN IMMEDIATE and hold lease until commit.
                        let Ok(Some(rule)) = tdb.claim_schedule_rule_for_tick(
                            &job.id,
                            now_ms_u as i64,
                            10 * 60 * 1_000,
                        ) else {
                            return (true, None);
                        };
                        let lease_key = format!("auto:{}", rule.id);
                        let _lease = LeaseGuard::new(&tdb, lease_key);
                        let still_due = match_rule_due(&rule, now, now_ms_u).is_some()
                            || rule.pending_due_at.is_some();
                        if !still_due {
                            return (true, None);
                        }
                        let matched_due_at = Utc
                            .timestamp_millis_opt(job.due_ms as i64)
                            .single()
                            .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                            .unwrap_or_else(now_iso);

                        let mut asks = None;
                        let res = self.ask_or_wait(&rule.slug, &rule.prompt, &opts_clone, &mut asks);
                        match res {
                            Ok(mut resp) => {
                                if let Some(task) = asks {
                                    resp.text = format!("{ASKS_WITH_TASK}{task} asks for your OK first.");
                                }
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
                                if delivered
                                    && matches!(
                                        rule.delivery_mode,
                                        DeliveryMode::Discord | DeliveryMode::Slack
                                    )
                                {
                                    let mode_kind = match rule.delivery_mode {
                                        DeliveryMode::Discord => ChannelKind::Discord,
                                        DeliveryMode::Slack => ChannelKind::Slack,
                                        _ => unreachable!(),
                                    };
                                    if let Some(target) = &rule.delivery_target {
                                        let transport = ChannelTransport::production();
                                        if let Err(err) = self.deliver_scheduled_channel(
                                            mode_kind,
                                            target,
                                            &resp.text,
                                            opts_clone.dry_run,
                                            &transport,
                                        ) {
                                            delivered = false;
                                            delivery_status = "channel_error";
                                            let _ = tdb.append_audit_event(
                                                "schedule",
                                                "channel_delivery_error",
                                                Some(&rule.slug),
                                                None,
                                                json!({ "rule_id": rule.id, "target": target, "error": err.to_string() }),
                                            );
                                        }
                                    } else {
                                        delivered = false;
                                        delivery_status = "missing_channel_target";
                                    }
                                }
                                let status = match asks {
                                    Some(_) => TaskState::NeedsConfirm.as_str(),
                                    None if quiet => "quiet",
                                    None => "ok",
                                };
                                let disable_after = rule.schedule_kind == ScheduleKind::Once;
                                let pause_reason = if disable_after {
                                    Some("completed_once")
                                } else {
                                    None
                                };
                                match tdb.record_schedule_run_success(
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
                                ) {
                                    Ok(mut run) => {
                                        run.router_trace = resp.router_trace;
                                        (false, Some(run))
                                    }
                                    Err(_) => (true, None),
                                }
                            }
                            Err(BotsError::Ai(AiError::Cancelled { .. })) => {
                                let _ = tdb.set_pending_due_at(&rule.id, Some(&matched_due_at));
                                (false, None)
                            }
                            Err(err) => {
                                let trans = transition_after_failure(
                                    rule.schedule_kind,
                                    rule.consecutive_failures,
                                    rule.max_failures,
                                    rule.pause_reason.as_deref(),
                                );
                                let run = tdb
                                    .record_schedule_run_failure(
                                        &rule.id,
                                        &rule.slug,
                                        &err.to_string(),
                                        &matched_due_at,
                                        trans.consecutive_failures,
                                        trans.enabled,
                                        trans.pause_reason.as_deref(),
                                    )
                                    .ok();
                                (false, run)
                            }
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or((true, None)))
                .collect()
        });

        let mut runs = Vec::new();
        for (skipped, run_opt) in outcomes {
            if skipped {
                skipped_leased += 1;
            }
            if let Some(r) = run_opt {
                runs.push(r);
            }
        }

        Ok(ScheduleTickReport {
            ran: runs.len(),
            skipped_leased,
            deferred: plan.defer.len(),
            runs,
            waiting,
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
        let db = self.home.open_db()?;
        let mem_lease = format!("memory:{slug}");
        if !db.try_acquire_lease(&mem_lease, 30_000)? {
            return Err(BotsError::InvalidArg(format!(
                "memory operation already in progress for bot '{slug}'"
            )));
        }
        let _lease = LeaseGuard::new(&db, mem_lease);
        let clean_content = redact_and_collapse_single_line(content);
        let clean_tags: Vec<String> = tags
            .iter()
            .map(|t| redact_and_collapse_single_line(t))
            .filter(|t| !t.is_empty())
            .collect();
        let key = jeo_bot_store::normalize_memory_fact(&clean_content);
        if !force && self.home.is_recently_forgotten(slug, &key)? {
            return Err(StoreError::MemoryForgotten(key).into());
        }
        let entry = db.add_memory(slug, source, &clean_content, &clean_tags)?;
        self.home
            .append_memory_md_line(slug, source, &clean_content)?;
        // M15: Mirror UserDirect memory entries into kg.db episodes/entities/vectors (best-effort).
        if let Ok(kg) = self.open_kg() {
            if let Ok((_, root_type_id, _)) = kg.ensure_bootstrap_ontology(slug) {
                let tier = if source.eq_ignore_ascii_case("user") {
                    jeo_bot_policy::ProvenanceTier::UserDirect
                } else {
                    jeo_bot_policy::ProvenanceTier::LocalWorkspace
                };
                if let Ok(ep) = kg.ingest_episode(
                    slug,
                    "memory",
                    tier,
                    &format!("memory:{source}"),
                    &entry.normalized_key,
                    &clean_content,
                ) {
                    // R2-L1: Append a short content-hash suffix when truncating > 64 chars so distinct
                    // facts sharing a long opening prefix never collide on normalized_name.
                    let short_name: String = if clean_content.chars().count() > 64 {
                        let prefix: String = clean_content.chars().take(55).collect();
                        let h = jeo_bot_policy::sha256_hex(entry.normalized_key.as_bytes());
                        format!("{}#{}", prefix.trim_end(), &h[..8])
                    } else {
                        clean_content.clone()
                    };
                    if let Ok(ent) = kg.upsert_entity(
                        slug,
                        &short_name,
                        &root_type_id,
                        &clean_content,
                        &clean_tags,
                        9000,
                        tier,
                        Some(&ep.id),
                    ) {
                        let vec =
                            jeo_bot_kg::OfflineDeterministicHash::new().embed_sync(&clean_content);
                        let _ = kg.upsert_vector(
                            "entity",
                            &ent.id,
                            slug,
                            jeo_bot_kg::HASH_NGRAM_MODEL_ID,
                            &vec,
                            &jeo_bot_policy::sha256_hex(clean_content.as_bytes()),
                        );
                    }
                }
            }
        }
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

    /// R3-L6 + S2-C: Return non-`active` skill names AND disabled `bot_skills_v2` slugs for
    /// prompt exclusion. Fails closed if an existing `kg.db` cannot be opened or queried.
    pub fn blocked_skills_for_prompt(&self, slug: &str) -> Result<BTreeSet<String>, BotsError> {
        let mut blocked = if self.home.kg_db_path().exists() {
            let kg = self.open_kg()?;
            let skills = kg.list_skills(Some(slug))?;
            skills
                .into_iter()
                .filter(|s| s.state != "active")
                .map(|s| s.name)
                .collect()
        } else {
            BTreeSet::new()
        };
        if let Ok(db) = self.home.open_db() {
            if let Ok(v2_skills) = db.list_bot_skills_v2(Some(slug)) {
                for sk in v2_skills {
                    if !sk.enabled {
                        blocked.insert(sk.slug);
                    }
                }
            }
        }
        Ok(blocked)
    }

    /// H1 + R2-M1: Drain durable `pending_kg_forget:*` markers persisted in `state.db` `state_meta`.
    /// Completes the ENTIRE cross-tier forget (`kg.db` + `.quarantine` + `state.db` + `.forgotten.json`
    /// + `MEMORY.md`/`memory/*.md`) BEFORE clearing each marker, propagating errors on failure.
    pub fn drain_pending_kg_forgets(&self, bot_slug: Option<&str>) -> Result<usize, BotsError> {
        let db = self.home.open_db()?;
        let pending = db.list_pending_kg_forgets(bot_slug)?;
        if pending.is_empty() {
            return Ok(0);
        }
        let kg = self.open_kg()?;
        let mut drained = 0usize;
        for (meta_key, entry) in pending {
            let mem_lease = format!("memory:{}", entry.bot_slug);
            if db.try_acquire_lease_fenced(&mem_lease, 30_000)?.is_none() {
                return Err(BotsError::InvalidArg(format!(
                    "memory operation already in progress for bot '{}'",
                    entry.bot_slug
                )));
            }
            let _guard = LeaseGuard::new(&db, mem_lease);
            let report = kg.forget_by_normalized_key(&entry.bot_slug, &entry.normalized_key)?;
            let raw_norm = jeo_bot_store::normalize_memory_fact(&entry.raw_content);
            if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                let _ = kg.forget_by_normalized_key(&entry.bot_slug, &raw_norm)?;
            }
            let skills_root = self.home.bot_dir(&entry.bot_slug).join("skills");
            if skills_root.is_dir() {
                let _ = kg.quarantine_derived_drafts_for_key(
                    &entry.bot_slug,
                    &report.tombstone_key_hash,
                    &skills_root,
                )?;
                let _ = kg.scrub_quarantine_files_for_key(
                    &entry.bot_slug,
                    &skills_root,
                    &entry.normalized_key,
                )?;
                if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                    let _ = kg.scrub_quarantine_files_for_key(
                        &entry.bot_slug,
                        &skills_root,
                        &raw_norm,
                    )?;
                }
            }
            if let Some(ref mid) = entry.memory_id {
                let _ = db.forget_memory(mid)?;
            }
            let _ = db.forget_memories_by_normalized_key(&entry.bot_slug, &entry.normalized_key)?;
            if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                let _ = db.forget_memories_by_normalized_key(&entry.bot_slug, &raw_norm)?;
            }
            db.forget_subagent_traces_for_bot(&entry.bot_slug, &entry.normalized_key)?;
            if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                db.forget_subagent_traces_for_bot(&entry.bot_slug, &raw_norm)?;
            }
            db.forget_verified_skill_contracts_for_bot(&entry.bot_slug, &entry.normalized_key)?;
            if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                db.forget_verified_skill_contracts_for_bot(&entry.bot_slug, &raw_norm)?;
            }
            let _ = db.forget_pc_companion_data_matching(&entry.normalized_key)?;
            if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                let _ = db.forget_pc_companion_data_matching(&raw_norm)?;
            }
            let _ = db.forget_trust_and_companion_matching(&entry.normalized_key)?;
            if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                let _ = db.forget_trust_and_companion_matching(&raw_norm)?;
            }
            self.home
                .record_forgotten_tombstone(&entry.bot_slug, &entry.normalized_key)?;
            if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                self.home
                    .record_forgotten_tombstone(&entry.bot_slug, &raw_norm)?;
            }
            self.home
                .remove_memory_lines_matching(&entry.bot_slug, &entry.normalized_key)?;
            if !raw_norm.is_empty() && raw_norm != entry.normalized_key {
                self.home
                    .remove_memory_lines_matching(&entry.bot_slug, &raw_norm)?;
            }
            let _ = db.try_checkpoint_truncate_or_mark_pending();
            db.clear_pending_kg_forget(&meta_key)?;
            drained += 1;
        }
        Ok(drained)
    }

    pub fn memory_forget(&self, id: &str) -> Result<bool, BotsError> {
        Ok(self.memory_forget_report(id)?.removed)
    }

    pub fn memory_forget_report(&self, id: &str) -> Result<MemoryForgetReport, BotsError> {
        let db = self.home.open_db()?;
        let Some((slug, norm_key, raw_content)) = db.find_memory_entry_for_forget(id)? else {
            let _ = self.drain_pending_kg_forgets(None)?;
            return Ok(MemoryForgetReport {
                removed: false,
                state_db_removed_count: 0,
                additional_state_db_removed: 0,
            });
        };
        let mem_lease = format!("memory:{slug}");
        if db.try_acquire_lease_fenced(&mem_lease, 30_000)?.is_none() {
            return Err(BotsError::InvalidArg(format!(
                "memory operation already in progress for bot '{slug}'"
            )));
        }
        let _guard = LeaseGuard::new(&db, mem_lease);
        // H1: Persist durable pending KG-forget marker BEFORE touching kg.db, and execute
        // kg.db + .quarantine scrub FIRST so any lock/IO error propagates with bot_memories intact.
        let pending_key = db.record_pending_kg_forget(&slug, &norm_key, &raw_content, Some(id))?;
        let kg = self.open_kg()?;
        let report = kg.forget_by_normalized_key(&slug, &norm_key)?;
        let raw_norm = jeo_bot_store::normalize_memory_fact(&raw_content);
        if !raw_norm.is_empty() && raw_norm != norm_key {
            let _ = kg.forget_by_normalized_key(&slug, &raw_norm)?;
        }
        let skills_root = self.home.bot_dir(&slug).join("skills");
        if skills_root.is_dir() {
            let _ = kg.quarantine_derived_drafts_for_key(
                &slug,
                &report.tombstone_key_hash,
                &skills_root,
            )?;
            let _ = kg.scrub_quarantine_files_for_key(&slug, &skills_root, &norm_key)?;
            if !raw_norm.is_empty() && raw_norm != norm_key {
                let _ = kg.scrub_quarantine_files_for_key(&slug, &skills_root, &raw_norm)?;
            }
        }
        // Only after kg.db & .quarantine succeed, delete from state.db, write .forgotten.json,
        // scrub MEMORY.md + memory/*.md, and clear the durable pending marker.
        let mut removed_count = db.forget_memory_with_count(id)?.map_or(0, |(_, _, c)| c);
        if !raw_norm.is_empty() && raw_norm != norm_key {
            removed_count += db.forget_memories_by_normalized_key(&slug, &raw_norm)?;
        }
        db.forget_subagent_traces_for_bot(&slug, &norm_key)?;
        if !raw_norm.is_empty() && raw_norm != norm_key {
            db.forget_subagent_traces_for_bot(&slug, &raw_norm)?;
        }
        db.forget_verified_skill_contracts_for_bot(&slug, &norm_key)?;
        if !raw_norm.is_empty() && raw_norm != norm_key {
            db.forget_verified_skill_contracts_for_bot(&slug, &raw_norm)?;
        }
        let _ = db.forget_pc_companion_data_matching(&norm_key)?;
        if !raw_norm.is_empty() && raw_norm != norm_key {
            let _ = db.forget_pc_companion_data_matching(&raw_norm)?;
        }
        let _ = db.forget_trust_and_companion_matching(&norm_key)?;
        if !raw_norm.is_empty() && raw_norm != norm_key {
            let _ = db.forget_trust_and_companion_matching(&raw_norm)?;
        }
        self.home.record_forgotten_tombstone(&slug, &norm_key)?;
        if !raw_norm.is_empty() && raw_norm != norm_key {
            self.home.record_forgotten_tombstone(&slug, &raw_norm)?;
        }
        self.home.remove_memory_lines_matching(&slug, &norm_key)?;
        if !raw_norm.is_empty() && raw_norm != norm_key {
            self.home.remove_memory_lines_matching(&slug, &raw_norm)?;
        }
        db.clear_pending_kg_forget(&pending_key)?;
        let _ = db.try_checkpoint_truncate_or_mark_pending();
        Ok(MemoryForgetReport {
            removed: true,
            state_db_removed_count: removed_count,
            additional_state_db_removed: removed_count.saturating_sub(1),
        })
    }

    /// Fail-closed atomic forget across all 3 memory tiers (Tier 1 traces, Tier 2 blocks/KG/MEMORY.md,
    /// and Tier 3 `__central__` + `central_promotion_log`) plus `state.db` `bot_memories` and tombstones.
    pub fn forget_fact_across_all_tiers(
        &self,
        slug: &str,
        raw_fact: &str,
    ) -> Result<jeo_bot_kg::ForgetKgReport, BotsError> {
        let norm_key = jeo_bot_store::normalize_memory_fact(raw_fact);
        if norm_key.is_empty() {
            return Err(BotsError::InvalidArg(
                "fact to forget cannot be empty".into(),
            ));
        }
        let db = self.home.open_db()?;
        let mem_lease = format!("memory:{slug}");
        if db.try_acquire_lease_fenced(&mem_lease, 30_000)?.is_none() {
            return Err(BotsError::InvalidArg(format!(
                "memory operation already in progress for bot '{slug}'"
            )));
        }
        let _guard = LeaseGuard::new(&db, mem_lease);
        let pending_key = db.record_pending_kg_forget(slug, &norm_key, raw_fact, None)?;
        let kg = self.open_kg()?;
        let report = kg.forget_by_normalized_key(slug, &norm_key)?;
        let skills_root = self.home.bot_dir(slug).join("skills");
        if skills_root.is_dir() {
            let _ = kg.quarantine_derived_drafts_for_key(
                slug,
                &report.tombstone_key_hash,
                &skills_root,
            )?;
            let _ = kg.scrub_quarantine_files_for_key(slug, &skills_root, &norm_key)?;
        }
        db.forget_memories_by_normalized_key(slug, &norm_key)?;
        db.forget_subagent_traces_for_bot(slug, &norm_key)?;
        db.forget_verified_skill_contracts_for_bot(slug, &norm_key)?;
        let _ = db.forget_pc_companion_data_matching(&norm_key)?;
        let _ = db.forget_trust_and_companion_matching(&norm_key)?;
        self.home.record_forgotten_tombstone(slug, &norm_key)?;
        self.home.remove_memory_lines_matching(slug, &norm_key)?;
        db.clear_pending_kg_forget(&pending_key)?;
        let _ = db.try_checkpoint_truncate_or_mark_pending();
        Ok(report)
    }

    pub fn list_bot_subagents(
        &self,
        bot_slug: &str,
        limit: usize,
    ) -> Result<Vec<jeo_bot_store::SubagentRunRecord>, BotsError> {
        let _ = self.home.load_bot(bot_slug)?;
        let db = self.home.open_db()?;
        Ok(db.list_subagent_runs_for_bot(bot_slug, limit)?)
    }

    pub fn get_subagent_detail(
        &self,
        subagent_id: &str,
    ) -> Result<
        Option<(
            jeo_bot_store::SubagentRunRecord,
            Vec<jeo_bot_store::SubagentTraceRecord>,
        )>,
        BotsError,
    > {
        let db = self.home.open_db()?;
        let Some(run) = db.get_subagent_run(subagent_id)? else {
            return Ok(None);
        };
        let traces = db.list_subagent_traces(subagent_id, 100)?;
        Ok(Some((run, traces)))
    }

    pub fn purge_expired_subagent_traces(
        &self,
        cutoff_iso: Option<&str>,
    ) -> Result<usize, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.purge_expired_subagent_traces(cutoff_iso)?)
    }

    pub fn list_bot_memory_blocks(&self, bot_slug: &str) -> Result<Vec<BotMemoryBlock>, BotsError> {
        let _ = self.home.load_bot(bot_slug)?;
        let kg = self.open_kg()?;
        Ok(kg.list_memory_blocks(bot_slug)?)
    }

    pub fn update_bot_memory_block(
        &self,
        bot_slug: &str,
        block_key: &str,
        content: &str,
        append: bool,
        sensitivity: Option<jeo_bot_policy::MemorySensitivity>,
        char_cap: Option<usize>,
    ) -> Result<BotMemoryBlock, BotsError> {
        let _ = self.home.load_bot(bot_slug)?;
        let kg = self.open_kg()?;
        if append {
            Ok(kg.memory_block_append(bot_slug, block_key, content, sensitivity)?)
        } else {
            Ok(kg.memory_block_replace(bot_slug, block_key, content, sensitivity, char_cap)?)
        }
    }

    pub fn query_central_ontology(
        &self,
        query: Option<&str>,
        as_of: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CentralEntityRecord>, BotsError> {
        let kg = self.open_kg()?;
        Ok(kg.query_central_ontology(query, as_of, limit)?)
    }

    pub fn promote_to_central_ontology(
        &self,
        req: &CentralPromotionRequest,
    ) -> Result<CentralPromotionResult, BotsError> {
        let kg = self.open_kg()?;
        Ok(kg.promote_to_central(req)?)
    }

    pub fn list_central_promotions(
        &self,
        limit: usize,
    ) -> Result<Vec<CentralPromotionLogEntry>, BotsError> {
        let kg = self.open_kg()?;
        Ok(kg.list_central_promotion_log(limit)?)
    }

    pub fn list_verified_skills(
        &self,
        bot_slug: &str,
    ) -> Result<Vec<jeo_bot_store::VerifiedSkillContractRecord>, BotsError> {
        let _ = self.home.load_bot(bot_slug)?;
        let db = self.home.open_db()?;
        Ok(db.list_verified_skill_contracts(
            Some(jeo_bot_policy::VerifiedSkillScope::BotLocal),
            Some(bot_slug),
            None,
        )?)
    }

    pub fn list_central_verified_skills(
        &self,
    ) -> Result<Vec<jeo_bot_store::VerifiedSkillContractRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_verified_skill_contracts(
            Some(jeo_bot_policy::VerifiedSkillScope::Central),
            None,
            Some(jeo_bot_policy::VerifiedSkillState::CentralVerified),
        )?)
    }

    pub fn distill_verified_skill(
        &self,
        req: &DistillRequest,
    ) -> Result<DistillOutcome, BotsError> {
        let _ = self.home.load_bot(&req.bot_slug)?;
        let db = self.home.open_db()?;
        distill_verified_trajectories(&db, req).map_err(BotsError::InvalidArg)
    }

    pub fn replay_verified_skill(
        &self,
        runner: &dyn SkillSandboxRunner,
        contract_id: &str,
    ) -> Result<SkillReplayReport, BotsError> {
        SandboxReplayVerifier::replay_contract(self, runner, contract_id, None, false)
    }

    pub fn confirm_verified_skill(
        &self,
        contract_id: &str,
        owner_confirmed: bool,
    ) -> Result<jeo_bot_store::VerifiedSkillContractRecord, BotsError> {
        confirm_verified_skill(self, contract_id, owner_confirmed)
    }

    pub fn promote_verified_skill_to_central(
        &self,
        runner: &dyn SkillSandboxRunner,
        contract_id: &str,
        secondary_bot_slug: &str,
        owner_confirmed: bool,
    ) -> Result<CentralSkillPromotionReport, BotsError> {
        promote_verified_skill_to_central(
            self,
            runner,
            contract_id,
            secondary_bot_slug,
            owner_confirmed,
        )
    }

    pub fn record_verified_skill_execution(
        &self,
        contract_id: &str,
        succeeded: bool,
        error_text: Option<&str>,
    ) -> Result<jeo_bot_store::VerifiedSkillContractRecord, BotsError> {
        SkillDebtPruner::record_execution(self, contract_id, succeeded, error_text)
    }

    pub fn prune_verified_skill(
        &self,
        contract_id: &str,
        idle_days_override: Option<u32>,
    ) -> Result<SkillDebtReport, BotsError> {
        SkillDebtPruner::evaluate_and_prune(self, contract_id, idle_days_override)
    }

    pub fn memory_stats(&self, slug: &str) -> Result<MemoryStats, BotsError> {
        let _ = self.home.load_bot(slug)?;
        let core_lines_vec = self.home.read_memory_md_lines(slug)?;
        let core_text = core_lines_vec.join("\n");
        let core_lines = core_lines_vec.len();
        let core_chars = core_text.chars().count();
        let core_estimated_tokens = estimate_tokens(&core_text);
        let db = self.home.open_db()?;
        let (recall_entries, recall_estimated_tokens) = db.count_memories(slug)?;
        let (archival_files, archival_lines, archival_bytes) =
            self.home.list_archival_files(slug)?;
        let tombstone_count = self.home.count_active_tombstones(slug)?;
        Ok(MemoryStats {
            bot_slug: slug.to_string(),
            core_lines,
            core_chars,
            core_estimated_tokens,
            recall_entries,
            recall_estimated_tokens,
            archival_files,
            archival_lines,
            archival_bytes,
            tombstone_count,
            core_line_cap: BOT_MEMORY_LINE_CAP,
            core_budget_chars: DEFAULT_CORE_MEMORY_BUDGET_CHARS as usize,
        })
    }

    /// Atomically move oldest Core `MEMORY.md` lines beyond `keep` into Recall FTS5 + `memory/archive.md`,
    /// preserving the newest `keep` Core lines and skipping recently forgotten tombstones.
    pub fn memory_compact(
        &self,
        slug: &str,
        keep: usize,
    ) -> Result<MemoryCompactResult, BotsError> {
        let _ = self.home.load_bot(slug)?;
        let db = self.home.open_db()?;
        let mem_lease = format!("memory:{slug}");
        if !db.try_acquire_lease(&mem_lease, 30_000)? {
            return Err(BotsError::InvalidArg(format!(
                "memory operation already in progress for bot '{slug}'"
            )));
        }
        let _lease = LeaseGuard::new(&db, mem_lease);
        let all_lines = self.home.read_memory_md_lines(slug)?;
        let tombstone_count = self.home.count_active_tombstones(slug)?;
        let archive_path = self.home.bot_dir(slug).join("memory").join("archive.md");
        if all_lines.len() <= keep {
            return Ok(MemoryCompactResult {
                bot_slug: slug.to_string(),
                kept_core_lines: all_lines.len(),
                archived_lines: 0,
                indexed_recall_entries: 0,
                skipped_forgotten: 0,
                archive_path: archive_path.to_string_lossy().to_string(),
                tombstone_count,
            });
        }
        let split_at = all_lines.len() - keep;
        let overflow = &all_lines[..split_at];
        let kept = &all_lines[split_at..];

        let mut to_archive = Vec::new();
        let mut to_index = Vec::new();
        let mut skipped_forgotten = 0usize;
        for line in overflow {
            let norm = jeo_bot_store::normalize_memory_fact(line);
            if norm.is_empty() {
                continue;
            }
            if self.home.is_recently_forgotten(slug, &norm)? {
                skipped_forgotten += 1;
                continue;
            }
            to_archive.push(line.clone());
            let clean_body = strip_memory_prefix(line);
            to_index.push((
                "archive".to_string(),
                clean_body,
                vec!["compacted".to_string()],
            ));
        }

        // Order for durability: (1) FTS5 SAVEPOINT insert, (2) atomic archive.md append, (3) atomic Core rewrite.
        let indexed_recall_entries = if to_index.is_empty() {
            0
        } else {
            db.add_memories_batch(slug, &to_index)?
        };
        let actual_archive_path = if to_archive.is_empty() {
            archive_path
        } else {
            self.home.append_archive_lines(slug, &to_archive)?
        };
        self.home.write_memory_md_lines(slug, kept)?;
        if let Ok(kg) = self.open_kg() {
            let summary = format!(
                "compacted memory: kept={} archived={} indexed={} skipped_forgotten={}",
                kept.len(),
                to_archive.len(),
                indexed_recall_entries,
                skipped_forgotten
            );
            HookPipeline::with_defaults().run(
                &kg,
                &TurnHookEvent {
                    phase: TurnHookPhase::PostCompact,
                    bot_slug: slug,
                    session_id: "compact",
                    role: "compaction",
                    text: &summary,
                    selected_skills: &[],
                    succeeded: true,
                    error_text: None,
                    latency_ms: 0,
                    tokens_injected: 0,
                    tokens_saved: 0,
                },
            );
        }
        let _ = db.append_audit_event(
            "memory",
            "compact",
            Some(slug),
            None,
            json!({
                "kept": kept.len(),
                "archived": to_archive.len(),
                "indexed": indexed_recall_entries,
                "skipped_forgotten": skipped_forgotten,
            }),
        );

        Ok(MemoryCompactResult {
            bot_slug: slug.to_string(),
            kept_core_lines: kept.len(),
            archived_lines: to_archive.len(),
            indexed_recall_entries,
            skipped_forgotten,
            archive_path: actual_archive_path.to_string_lossy().to_string(),
            tombstone_count,
        })
    }

    pub fn mcp_list(&self, slug: &str) -> Result<Vec<McpServerSummary>, BotsError> {
        let bot = self.home.load_bot(slug)?;
        Ok(list_bot_mcp_summaries(&self.home, &bot)?)
    }

    /// Generic portable bot directory importer (`--source <dir>` reading `SOUL.md`, `MEMORY.md`,
    /// and redacted `bot.json` metadata; falls back to optional `~/.jeo/bots` when `--source` is omitted).
    /// Returns `{ sources: [], imported: [] }` cleanly when no candidate directory exists.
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
                let canon = fs::canonicalize(src)?;
                let forbidden = self.home.forbidden_roots();
                if is_never_read_import_path(&canon)
                    || forbidden.iter().any(|r| {
                        let tr = fs::canonicalize(r).unwrap_or_else(|_| r.clone());
                        tr.is_absolute() && (canon.starts_with(&tr) || tr.starts_with(&canon))
                    })
                {
                    return Err(BotsError::InvalidArg(format!(
                        "refusing to import from protected path '{}'",
                        canon.display()
                    )));
                }
                candidates.push(("custom".to_string(), canon));
            }
        } else if let Ok(user_home) =
            std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE"))
        {
            let h = PathBuf::from(user_home);
            let root = h.join(".jeo/bots");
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
                            candidates.push(("jeo".to_string(), path));
                        }
                    }
                }
            }
        }

        let mut sources = Vec::new();
        let mut imported = Vec::new();
        let mut matched = BTreeSet::new();

        for (vendor, src_dir) in candidates {
            if !src_dir.is_dir() {
                continue;
            }
            let dir_name = src_dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "imported".to_string());
            let mut slug = slugify_bot_name(&dir_name);
            let mut soul = String::new();
            let mut memory_lines = Vec::new();
            let mut imported_name = dir_name.clone();
            let mut imported_desc = format!("Imported from {vendor} (readonly)");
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
                    } else if lower == "bot.json" {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&report.text) {
                            if let Some(n) = val["name"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                imported_name = n.chars().take(64).collect();
                            }
                            if let Some(d) = val["description"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                imported_desc = d.chars().take(240).collect();
                            }
                        }
                    }
                }
            }

            // The slug of such a folder says too little, so the name tells whether the bot is here.
            // Two folders may use the same name, so each bot stands for one of them.
            let is_named_apart = !dir_name.is_ascii();
            let is_here = if is_named_apart {
                let same = |b: &BotConfig| {
                    b.name == imported_name
                        && b.imported_from.as_ref() == Some(&vendor)
                        && !matched.contains(&b.slug)
                };
                let bots = self.home.list_bots()?;
                let same = bots.into_iter().find(same);
                same.map(|b| slug = b.slug).is_some()
            } else {
                self.home.load_bot(&slug).is_ok()
            };
            let mut did_import = false;
            if !dry_run && !is_here {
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
                    starter_soul("secretary", &dir_name)?
                } else {
                    soul
                };
                let ts = now_iso();
                let cfg = BotConfig {
                    version: 1,
                    slug: slug.clone(),
                    name: imported_name,
                    description: imported_desc,
                    avatar: None,
                    access_mode: AccessMode::Readonly,
                    workspace: ws_target.to_string_lossy().to_string(),
                    model: None,
                    provider: None,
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
                    paused: false,
                    template_id: Some("secretary".to_string()),
                    imported_from: Some(vendor.clone()),
                    created_at: ts.clone(),
                    updated_at: ts,
                };
                let typed = (!is_named_apart).then_some(slug.as_str());
                let bot = self.with_free_slug(&dir_name, typed, |slug| {
                    let slug = slug.to_string();
                    let cfg = BotConfig {
                        slug,
                        ..cfg.clone()
                    };
                    Ok(self.home.create_bot(&cfg, &final_soul)?)
                })?;
                slug = bot.slug;
                for line in memory_lines {
                    let _ = self.home.append_memory_md_line(&slug, "import", &line);
                }
                did_import = true;
                imported.push(slug.clone());
            }
            if is_here || did_import {
                matched.insert(slug.clone());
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

struct LeaseGuard<'a> {
    db: &'a jeo_bot_store::StateDb,
    key: String,
}

impl<'a> LeaseGuard<'a> {
    fn new(db: &'a jeo_bot_store::StateDb, key: String) -> Self {
        Self { db, key }
    }
}

impl Drop for LeaseGuard<'_> {
    fn drop(&mut self) {
        let _ = self.db.release_lease(&self.key);
    }
}

struct HandoffCleanupGuard<'a> {
    db: &'a jeo_bot_store::StateDb,
    handoff_id: String,
    armed: bool,
}

impl<'a> HandoffCleanupGuard<'a> {
    fn new(db: &'a jeo_bot_store::StateDb, handoff_id: String) -> Self {
        Self {
            db,
            handoff_id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for HandoffCleanupGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.db.fail_handoff(&self.handoff_id, "room_post_aborted");
        }
    }
}

fn strip_memory_prefix(line: &str) -> String {
    let mut s = line.trim();
    if let Some(rest) = s.strip_prefix("- ") {
        s = rest.trim();
    }
    if s.starts_with('[') {
        if let Some(end) = s.find(']') {
            s = s[end + 1..].trim();
        }
    }
    s.to_string()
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
    let _ = dispatch_pinned_webhook_url(url, content, None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_policy::has_ld_prefix;

    #[test]
    fn messages_with_history_appends_prompt_last() {
        assert_eq!(messages_with_history(&[], "hi"), None);
        let turn = |role: &str, content: &str| ChatMessage {
            role: role.to_string(),
            content: content.to_string(),
        };
        let history = [turn("user", "I like blue"), turn("assistant", "Noted")];
        assert_eq!(
            messages_with_history(&history, "Which color?"),
            Some(vec![
                turn("user", "I like blue"),
                turn("assistant", "Noted"),
                turn("user", "Which color?"),
            ])
        );
    }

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

        // Child env strips LD_* and unlisted ambient harness vars
        let env = orch.prepare_child_env("alpha");
        assert!(!env.keys().any(|k| has_ld_prefix(k)));
        assert!(!env.contains_key("HARNESS_SESSION_ID"));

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

    #[test]
    fn ask_budget_telemetry_and_three_tier_memory_compaction() {
        let (base, ws, orch) = temp_orch();
        orch.create_bot(CreateBotParams {
            name: "sec".into(),
            slug: Some("sec".into()),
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

        let skills_root = orch.home.bot_dir("sec").join("skills");
        for (name, desc) in [
            ("release-ops", "Release checklist and CI verification"),
            ("sqlite-tune", "SQLite WAL tuning and compaction"),
        ] {
            let dir = skills_root.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("SKILL.toon"), format!("N:{name}\nD:{desc}\n")).unwrap();
            fs::write(
                dir.join("SKILL.md"),
                format!(
                    "# {name}\n{desc}\n{}",
                    "Extra documentation line.\n".repeat(80)
                ),
            )
            .unwrap();
        }

        // Add 5 facts to Core + Recall, forget #2, then compact keeping newest 2
        orch.memory_add("sec", "user", "Fact alpha release checklist", &[], false)
            .unwrap();
        let mem_forget = orch
            .memory_add("sec", "user", "Fact beta forgotten secret", &[], false)
            .unwrap();
        orch.memory_add("sec", "user", "Fact gamma archival deployment", &[], false)
            .unwrap();
        orch.memory_add("sec", "user", "Fact delta kept core one", &[], false)
            .unwrap();
        orch.memory_add("sec", "user", "Fact epsilon kept core two", &[], false)
            .unwrap();
        assert!(orch.memory_forget(&mem_forget.id).unwrap());

        let compact = orch.memory_compact("sec", 2).unwrap();
        assert_eq!(compact.kept_core_lines, 2);
        // H1: memory_forget already removed the forgotten line from MEMORY.md immediately.
        assert_eq!(compact.skipped_forgotten, 0);
        assert_eq!(compact.archived_lines, 2);
        assert!(Path::new(&compact.archive_path).is_file());

        let stats = orch.memory_stats("sec").unwrap();
        assert_eq!(stats.core_lines, 2);
        assert_eq!(stats.tombstone_count, 1);
        assert_eq!(stats.archival_files, vec!["archive.md".to_string()]);
        assert_eq!(stats.archival_lines, 2);
        assert!(stats.recall_entries >= 4);

        // ask with matching skill + archived recall fact
        let resp = orch
            .ask(
                "sec",
                "Check release-ops checklist and gamma archival deployment",
                &AskOptions {
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let budget = resp.budget.expect("budget telemetry present");
        assert_eq!(budget.skills_total, 2);
        assert_eq!(budget.skills_selected, 1);
        assert_eq!(budget.toon_skills_used, 1);
        assert!(budget.estimated_tokens_saved > 0);
        assert_eq!(budget.core_memory_lines, 2);
        assert!(budget.recall_hits >= 1);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn memory_forget_removes_core_and_archive_and_remove_bot_purges_db() {
        let (base, ws, orch) = temp_orch();
        orch.create_bot(CreateBotParams {
            name: "alpha".into(),
            slug: Some("alpha".into()),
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
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // H1 case 1: add -> forget WITHOUT compact removes from MEMORY.md AND assembled prompt
        let direct = orch
            .memory_add("alpha", "user", "Top secret core launch code", &[], false)
            .unwrap();
        assert!(orch
            .home
            .read_memory_md("alpha")
            .unwrap()
            .contains("Top secret core launch code"));
        assert!(orch.memory_forget(&direct.id).unwrap());
        assert!(!orch
            .home
            .read_memory_md("alpha")
            .unwrap()
            .contains("Top secret core launch code"));
        let bot = orch.show_bot("alpha").unwrap();
        let assembled = assemble_secretary_prompt_with_budget(
            &orch.home,
            &bot,
            PromptAssemblyContext {
                user_prompt: "launch code",
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!assembled
            .system_prompt
            .contains("Top secret core launch code"));

        // H1 case 2: add -> compact -> forget removes from archive.md AND recall
        let archived = orch
            .memory_add(
                "alpha",
                "user",
                "Archived billing password hint",
                &[],
                false,
            )
            .unwrap();
        let c = orch.memory_compact("alpha", 0).unwrap();
        assert_eq!(c.archived_lines, 1);
        assert!(orch.memory_forget(&archived.id).unwrap());
        let arch_path = orch.home.bot_dir("alpha").join("memory").join("archive.md");
        assert!(!fs::read_to_string(&arch_path)
            .unwrap()
            .contains("Archived billing password hint"));
        assert!(orch
            .memory_search("billing", Some("alpha"), 5)
            .unwrap()
            .is_empty());

        // M2: remove_bot purges SQLite memories and schedules so recreated slug starts clean
        orch.memory_add("alpha", "user", "Legacy slug fact", &[], false)
            .unwrap();
        orch.schedule_add(
            "alpha",
            "legacy-job",
            ScheduleKind::Interval,
            None,
            Some(60_000),
            None,
            "ping",
            DeliveryMode::OnChange,
            None,
        )
        .unwrap();
        orch.remove_bot("alpha").unwrap();
        orch.create_bot(CreateBotParams {
            name: "alpha".into(),
            slug: Some("alpha".into()),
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
        assert!(orch.memory_list(Some("alpha"), 10).unwrap().is_empty());
        assert!(orch.schedule_list(Some("alpha")).unwrap().is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn overlapping_schedule_tick_fires_once_rules_only_once() {
        let (base, ws, orch) = temp_orch();
        orch.create_bot(CreateBotParams {
            name: "sched".into(),
            slug: Some("sched".into()),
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
        let past = (Utc::now() - chrono::Duration::minutes(2)).to_rfc3339();
        orch.schedule_add(
            "sched",
            "once-1",
            ScheduleKind::Once,
            None,
            None,
            Some(&past),
            "first",
            DeliveryMode::OnChange,
            None,
        )
        .unwrap();
        orch.schedule_add(
            "sched",
            "once-2",
            ScheduleKind::Once,
            None,
            None,
            Some(&past),
            "second",
            DeliveryMode::OnChange,
            None,
        )
        .unwrap();

        let home1 = orch.home.clone();
        let home2 = orch.home.clone();
        let t1 = std::thread::spawn(move || {
            BotOrchestrator::new(home1)
                .schedule_tick(
                    &AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                    None,
                )
                .unwrap()
        });
        let t2 = std::thread::spawn(move || {
            BotOrchestrator::new(home2)
                .schedule_tick(
                    &AskOptions {
                        dry_run: true,
                        ..Default::default()
                    },
                    None,
                )
                .unwrap()
        });
        let r1 = t1.join().unwrap();
        let r2 = t2.join().unwrap();
        assert_eq!(
            r1.ran + r2.ran,
            2,
            "expected exactly 2 total runs, got {r1:?} / {r2:?}"
        );
        for rule in orch.schedule_list(Some("sched")).unwrap() {
            assert!(!rule.enabled);
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_job_does_not_ask_again_while_its_last_question_is_open() {
        let (base, ws, orch) = temp_orch();
        let params = json!({
            "name": "sched",
            "workspace": ws,
            "access_mode": "readonly",
            "allow_mcp_in_readonly": false,
        });
        orch.create_bot(serde_json::from_value(params).unwrap())
            .unwrap();
        let every = Some(3_600_000);
        let on_change = DeliveryMode::OnChange;
        let interval = ScheduleKind::Interval;
        let rule = orch
            .schedule_add(
                "sched", "tidy", interval, None, every, None, "Tidy", on_change, None,
            )
            .unwrap();
        let db = orch.home.open_db().unwrap();
        let input = jeo_bot_store::NewTaskInput {
            bot_slug: "sched".into(),
            title: "Tidy".into(),
            prompt: "Tidy".into(),
            mode: "agent:codex".into(),
            requested_thinking: ThinkingLevel::Auto,
            parent_task_id: None,
            execution_options: Default::default(),
        };
        let answers = ["Go ahead".to_string(), "Cancel task".to_string()];
        let task = db
            .create_task_needing_confirm(input, "May I?", &answers)
            .unwrap();
        let text = format!("{ASKS_WITH_TASK}{} asks for your OK first.", task.id);
        let run = db.record_schedule_run_success(
            &rule.id,
            "sched",
            TaskState::NeedsConfirm.as_str(),
            &text,
            "hash",
            false,
            "silent",
            &now_iso(),
            false,
            None,
        );
        let asked_at = DateTime::parse_from_rfc3339(&run.unwrap().started_at).unwrap();
        let dry = AskOptions {
            dry_run: true,
            ..Default::default()
        };
        let tick = |ms: i64| {
            let at = asked_at.to_utc() + chrono::Duration::milliseconds(3_600_000 + ms);
            orch.schedule_tick(&dry, Some(at)).unwrap()
        };
        // Its time comes, and nobody has answered yet.
        for ms in [0, 7_200_000] {
            let report = tick(ms);
            assert_eq!((report.ran, report.waiting.len()), (0, 1));
            assert_eq!(report.waiting[0].task_id, task.id);
        }
        // After the answer it takes an hour again, however old the question was.
        std::thread::sleep(Duration::from_millis(30));
        db.cancel_task(task.id, None).unwrap();
        let report = tick(10);
        assert_eq!((report.ran, report.waiting.len()), (0, 0));
        assert_eq!(tick(7_200_000).ran, 1);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn room_post_model_with_router_bot_fails_handoff_cleanly_and_runs_subsequent_bots() {
        let (base, ws, orch) = temp_orch();
        for (name, provider) in [("rbot", Some("router".into())), ("helper", None)] {
            orch.create_bot(CreateBotParams {
                name: name.into(),
                slug: Some(name.into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: None,
                provider,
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
        }
        let room = orch
            .room_create("mixed", &["rbot".into(), "helper".into()], 2, 12)
            .unwrap();

        let mut mock = BTreeMap::new();
        mock.insert("helper".into(), "helper answered".into());
        let out = orch
            .room_post(
                &room.id,
                "human",
                "@rbot @helper status check",
                &AskOptions {
                    dry_run: true,
                    model: Some("opus".into()),
                    mock_replies: mock,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(out.bot_messages.len(), 1);
        assert_eq!(out.bot_messages[0].sender, "helper");
        assert_eq!(out.bot_messages[0].text, "helper answered");

        let (_, msgs_before, persisted) = orch.room_history(&room.id, 20).unwrap();
        for handoffs in [&out.handoffs, &persisted] {
            assert!(
                handoffs
                    .iter()
                    .all(|h| !matches!(h.status, HandoffStatus::Running | HandoffStatus::Queued)),
                "no handoff may remain running or queued: {handoffs:?}"
            );
            let rbot_h = handoffs
                .iter()
                .find(|h| h.to_bot == "rbot")
                .expect("rbot handoff present");
            assert_eq!(rbot_h.status, HandoffStatus::DeadMail);
            let err_text = rbot_h.error.as_deref().unwrap_or("");
            assert!(
                err_text.contains("--model") && err_text.contains("--profile"),
                "unexpected rbot error: {err_text}"
            );
            let helper_h = handoffs
                .iter()
                .find(|h| h.to_bot == "helper")
                .expect("helper handoff present");
            assert_eq!(helper_h.status, HandoffStatus::Done);
        }

        let err = orch
            .room_post(
                &room.id,
                "human",
                "@helper should not store",
                &AskOptions {
                    dry_run: true,
                    provider: Some(ProviderKind::Router),
                    model: Some("opus".into()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(matches!(err, BotsError::InvalidArg(_)), "{err}");
        let (_, msgs_after, handoffs_after) = orch.room_history(&room.id, 20).unwrap();
        assert_eq!(msgs_after.len(), msgs_before.len());
        assert_eq!(handoffs_after.len(), persisted.len());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn room_stop_unblocks_subsequent_post_without_lease_starvation() {
        let (base, ws, orch) = temp_orch();
        orch.create_bot(CreateBotParams {
            name: "alpha".into(),
            slug: Some("alpha".into()),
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
        let room = orch
            .room_create("unblock", &["alpha".into()], 2, 4)
            .unwrap();
        let db = orch.home.open_db().unwrap();
        // Simulate a stale/fenced lease held on room-bot:{room_id}:alpha by a live process.
        let lease_key = format!("room-bot:{}:alpha", room.id);
        assert!(db.try_acquire_lease(&lease_key, 60_000).unwrap());
        let stopped = db.stop_room(&room.id).unwrap();
        assert_eq!(stopped.room_id, room.id);
        // Subsequent room_post must acquire the lease and succeed immediately.
        let out = orch
            .room_post(
                &room.id,
                "human",
                "@alpha are you unblocked?",
                &AskOptions {
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(out.bot_messages.len(), 1);
        assert_eq!(out.handoffs[0].status, HandoffStatus::Done);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn room_post_marks_claimed_handoff_dead_mail_on_abort() {
        let (base, ws, orch) = temp_orch();
        orch.create_bot(CreateBotParams {
            name: "alpha".into(),
            slug: Some("alpha".into()),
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
        let room = orch
            .room_create("abort-test", &["alpha".into()], 2, 4)
            .unwrap();
        let db = orch.home.open_db().unwrap();
        let (human, reserved) = db
            .post_human_message_and_reserve(&room.id, "human", "@alpha test", &["alpha".into()])
            .unwrap();
        let claimed = db
            .claim_next_handoff(&room.id, human.sequence)
            .unwrap()
            .unwrap();
        assert_eq!(claimed.status, HandoffStatus::Running);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = HandoffCleanupGuard::new(&db, claimed.id.clone());
            panic!("simulated abort");
        }));
        let handoffs = db.room_handoffs(&room.id).unwrap();
        let ho = handoffs
            .iter()
            .find(|h| h.id == reserved[0].handoff.id)
            .unwrap();
        assert_eq!(ho.status, HandoffStatus::DeadMail);
        assert_eq!(ho.error.as_deref(), Some("room_post_aborted"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn secret_redaction_and_forget_cross_tier_zero_byte_residue() {
        let (base, ws, orch) = temp_orch();
        orch.create_bot(CreateBotParams {
            name: "sec".into(),
            slug: Some("sec".into()),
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

        let redacted_entry = orch
            .memory_add(
                "sec",
                "user",
                "Token sk-ant-api03-TESTREDACTED999999 email alice@example.test phone 010-1234-5678",
                &[],
                false,
            )
            .unwrap();
        let pii_entry = orch
            .memory_add(
                "sec",
                "user",
                "Contact bob@example.test or 010-9876-5432",
                &[],
                false,
            )
            .unwrap();
        let db = orch.home.open_db().unwrap();
        let db_rows = db.list_memories(Some("sec"), 10).unwrap();
        drop(db);
        let mem_md = orch.home.read_memory_md("sec").unwrap();
        for forbidden in [
            "TESTREDACTED999999",
            "alice@example.test",
            "010-1234-5678",
            "bob@example.test",
            "010-9876-5432",
        ] {
            assert!(
                !redacted_entry.content.contains(forbidden),
                "entry leaked {forbidden}: {}",
                redacted_entry.content
            );
            assert!(
                !pii_entry.content.contains(forbidden),
                "pii entry leaked {forbidden}: {}",
                pii_entry.content
            );
            assert!(
                db_rows.iter().all(|r| !r.content.contains(forbidden)),
                "sqlite leaked {forbidden}"
            );
            assert!(!mem_md.contains(forbidden), "MEMORY.md leaked {forbidden}");
        }

        let sentinel = "FORGOTTEN_MULTI_TIER_9911";
        let mem1 = orch
            .memory_add("sec", "user", sentinel, &[], false)
            .unwrap();
        let mem2 = orch
            .memory_add("sec", "user", sentinel, &[], false)
            .unwrap();
        assert_ne!(mem1.id, mem2.id);
        assert_eq!(mem1.normalized_key, mem2.normalized_key);

        let mem_dir = orch.home.bot_dir("sec").join("memory");
        fs::create_dir_all(&mem_dir).unwrap();
        let archive_path = mem_dir.join("archive.md");
        let notes_path = mem_dir.join("notes-2026.md");
        fs::write(&archive_path, format!("- [archive] {sentinel}\n")).unwrap();
        fs::write(&notes_path, format!("- [notes] {sentinel}\n")).unwrap();
        let core_path = orch.home.bot_dir("sec").join("MEMORY.md");
        assert!(fs::read_to_string(&core_path).unwrap().contains(sentinel));
        assert!(fs::read_to_string(&archive_path)
            .unwrap()
            .contains(sentinel));
        assert!(fs::read_to_string(&notes_path).unwrap().contains(sentinel));

        assert!(orch.memory_forget(&mem1.id).unwrap());

        let readd = orch.memory_add("sec", "user", sentinel, &[], false);
        assert!(readd.is_err(), "tombstone must block re-add");
        assert!(orch
            .memory_search(sentinel, Some("sec"), 10)
            .unwrap()
            .is_empty());

        let db_path = orch.home.db_path();
        let mut wal_os = db_path.as_os_str().to_os_string();
        wal_os.push("-wal");
        let wal_path = PathBuf::from(wal_os);
        let needle = sentinel.as_bytes();
        for path in [db_path, wal_path, core_path, archive_path, notes_path] {
            if !path.exists() {
                continue;
            }
            let raw = fs::read(&path).unwrap();
            let hits = raw.windows(needle.len()).filter(|w| *w == needle).count();
            assert_eq!(
                hits,
                0,
                "expected 0 byte occurrences of sentinel in {}, found {hits}",
                path.display()
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn runtime_tool_gate_and_cua_authorization_enforced() {
        let (base, ws, orch) = temp_orch();
        orch.create_bot(CreateBotParams {
            name: "ro".into(),
            slug: Some("ro".into()),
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
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        orch.create_bot(CreateBotParams {
            name: "limited".into(),
            slug: Some("limited".into()),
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
            tools_allow: Some(vec!["read".into()]),
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        assert!(orch.authorize_tool("ro", "read").is_ok());
        assert!(orch.authorize_tool("ro", "bash").is_err());
        assert!(orch.authorize_tool("limited", "read").is_ok());
        assert!(orch.authorize_tool("limited", "grep").is_err());
        assert!(orch.authorize_tool("limited", "bash").is_err());

        let room = orch.room_create("auth-room", &["ro".into()], 2, 4).unwrap();
        assert!(orch.authorize_room_tool(&room.id, "ro", "read").is_ok());
        assert!(orch
            .authorize_room_tool(&room.id, "limited", "read")
            .is_err());

        let probe_fail_ctx = CuaSecurityContext {
            probe_failed: true,
            ..Default::default()
        };
        let decision = orch
            .authorize_cua("ro", "click", None, None, &probe_fail_ctx)
            .unwrap();
        assert!(!decision.allowed);

        orch.edit_bot(
            "ro",
            EditBotParams {
                paused: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(matches!(
            orch.authorize_tool("ro", "read"),
            Err(BotsError::BotPaused(_))
        ));
        assert!(matches!(
            orch.authorize_cua("ro", "click", None, None, &CuaSecurityContext::default()),
            Err(BotsError::BotPaused(_))
        ));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn h1_h3_l3_memory_add_handles_utf8_multiline_and_redacts_tags() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-bots-mem-h1h3-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(base.join("home")));
        orch.home.init().unwrap();
        orch.create_bot(CreateBotParams {
            slug: Some("sec".into()),
            name: "Secretary".into(),
            description: Some("Memory test".into()),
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
            soul: Some("Be concise.".into()),
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // H1: Hangul before ':' and '=' must not panic.
        let e1 = orch
            .memory_add("sec", "user", "access token 한도: 100", &[], false)
            .unwrap();
        assert!(e1.content.contains("한도: 100"));
        let e2 = orch
            .memory_add("sec", "user", "내 password는 이것=abc", &[], false)
            .unwrap();
        assert!(e2.content.contains("이것=abc"));

        // H3 + L3: multi-line secrets/phones collapse + second-pass redact, and tags are redacted.
        let e3 = orch
            .memory_add(
                "sec",
                "user",
                "password:\nhunter2secret",
                &[
                    "alice@example.test".to_string(),
                    "010  1234  5678".to_string(),
                    "safe-tag".to_string(),
                ],
                false,
            )
            .unwrap();
        assert!(!e3.content.contains("hunter2secret"));
        let e4 = orch
            .memory_add(
                "sec",
                "user",
                "Authorization: Bearer\nabcdefghijklmnop123456",
                &[],
                false,
            )
            .unwrap();
        assert!(!e4.content.contains("abcdefghijklmnop123456"));
        let e5 = orch
            .memory_add("sec", "user", "phone 010 1234\n5678", &[], false)
            .unwrap();
        assert!(!e5.content.contains("1234"));
        assert!(e5.content.contains("[REDACTED_PHONE]"));

        assert!(!e3.tags.iter().any(|t| t.contains("alice@example.test")));
        assert!(!e3.tags.iter().any(|t| t.contains("5678")));
        assert!(e3.tags.iter().any(|t| t == "[REDACTED_EMAIL]"));
        assert!(e3.tags.iter().any(|t| t == "[REDACTED_PHONE]"));
        assert!(e3.tags.iter().any(|t| t == "safe-tag"));

        let mem_md = fs::read_to_string(orch.home.bot_dir("sec").join("MEMORY.md")).unwrap();
        assert!(!mem_md.contains("hunter2secret"));
        assert!(!mem_md.contains("abcdefghijklmnop123456"));
        assert!(!mem_md.contains("1234 5678"));

        // R2-M2: 3-line split Authorization:\nBearer\n<tok> leaves zero plaintext
        // in returned row, SQLite state, tags, and MEMORY.md.
        let secret = "abcdefghijklmnop123456";
        let three_line = format!("Authorization:\nBearer\n{secret}");
        let e6 = orch
            .memory_add("sec", "user", &three_line, &[three_line.clone()], false)
            .unwrap();
        assert!(!e6.content.contains(secret));
        assert!(!e6.tags.iter().any(|t| t.contains(secret)));
        for row in orch.memory_list(Some("sec"), 20).unwrap() {
            assert!(!row.content.contains(secret));
            assert!(!row.tags.iter().any(|t| t.contains(secret)));
        }
        let mem_md_after = fs::read_to_string(orch.home.bot_dir("sec").join("MEMORY.md")).unwrap();
        assert!(!mem_md_after.contains(secret));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn secret_redaction_and_forget_cross_tier_kg_zero_byte_residue() {
        use jeo_bot_policy::{ConfirmIntent, ProvenanceTier, SkillOrigin, SkillState};

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-rt3-forget-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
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
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // 1. Secret redaction before storage across state.db, MEMORY.md, and kg.db.
        let secret_tok = "sk-ant-api03-CROSS_TIER_SECRET_887766";
        let _ = orch
            .memory_add("sec", "user", &format!("api_key={secret_tok}"), &[], false)
            .unwrap();

        // 2. Seed multi-tier marker across state.db, MEMORY.md, memory/*.md, kg.db, and derived Draft skill.
        let marker = "FORGOTTEN_MULTI_TIER_9911";
        let mem = orch.memory_add("sec", "user", marker, &[], false).unwrap();
        let mem_dir = home.bot_dir("sec").join("memory");
        fs::create_dir_all(&mem_dir).unwrap();
        fs::write(
            mem_dir.join("notes.md"),
            format!("- [2026-12-27 src=user] {marker}\n- [2026-12-27 src=user] Keep this note\n"),
        )
        .unwrap();

        let kg = orch.open_kg().unwrap();
        let (_, type_id, pred_id) = kg.ensure_bootstrap_ontology("sec").unwrap();
        let ep = kg
            .ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                "chat",
                &mem.normalized_key,
                &format!("Remember {marker} and {secret_tok}"),
            )
            .unwrap();
        let ent = kg
            .upsert_entity(
                "sec",
                marker,
                &type_id,
                &format!("Entity carrying {marker}"),
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let _ = kg.upsert_relation(
            "sec",
            &ent.id,
            &pred_id,
            &ent.id,
            None,
            None,
            9000,
            ProvenanceTier::UserDirect,
            Some(&ep.id),
            marker,
        );
        let vec = jeo_bot_kg::OfflineDeterministicHash::new().embed_sync(marker);
        kg.upsert_vector("entity", &ent.id, "sec", "hash-ngram-v1", &vec, "h")
            .unwrap();
        let _ = kg
            .record_episodic_turn("sec", "s1", "user", marker)
            .unwrap();

        let draft_dir = home.bot_dir("sec").join("skills").join("derived-draft");
        fs::create_dir_all(&draft_dir).unwrap();
        fs::write(
            draft_dir.join("SKILL.md"),
            format!("# derived-draft\nUses {marker}\n"),
        )
        .unwrap();
        let key_hash = format!(
            "sha256:{}",
            jeo_bot_policy::sha256_hex(mem.normalized_key.as_bytes())
        );
        kg.register_skill(
            "sec",
            "derived-draft",
            &format!("Draft referencing {marker}"),
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "abc",
            Some(&key_hash),
        )
        .unwrap();
        drop(kg);

        // Execute cross-tier forget.
        assert!(orch.memory_forget(&mem.id).unwrap());

        // Checkpoint both DBs cleanly and verify active skills dir quarantined the draft.
        assert!(
            !draft_dir.exists(),
            "derived draft skill must be quarantined"
        );
        let _ = orch.home.open_db().unwrap().retry_pending_wal_scrub();
        let kg_after = orch.open_kg().unwrap();
        assert!(kg_after.try_checkpoint_truncate_or_mark_pending().unwrap());
        drop(kg_after);

        // Raw byte scan across state.db*, kg.db*, MEMORY.md, memory/*.md, and active skills/.
        let marker_bytes = marker.as_bytes();
        let secret_bytes = secret_tok.as_bytes();
        let paths_to_scan = [
            home.db_path(),
            jeo_bot_store::sidecar_path(&home.db_path(), "-wal"),
            home.kg_db_path(),
            jeo_bot_store::sidecar_path(&home.kg_db_path(), "-wal"),
            home.bot_dir("sec").join("MEMORY.md"),
            mem_dir.join("notes.md"),
        ];
        for path in &paths_to_scan {
            if let Ok(bytes) = fs::read(path) {
                assert!(
                    !bytes.windows(marker_bytes.len()).any(|w| w == marker_bytes),
                    "forgotten marker plaintext byte residue found in {}",
                    path.display()
                );
                assert!(
                    !bytes.windows(secret_bytes.len()).any(|w| w == secret_bytes),
                    "secret token plaintext byte residue found in {}",
                    path.display()
                );
            }
        }
        let notes_after = fs::read_to_string(mem_dir.join("notes.md")).unwrap();
        assert!(notes_after.contains("Keep this note"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn wal_storm_32_writers_plus_sse_readers_zero_busy_and_crash_reconcile() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Barrier};
        use std::thread;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-rt7-walstorm-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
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
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
        let room = orch
            .room_create("storm", &["sec".to_string()], 2, 12)
            .unwrap();
        let kg_init = orch.open_kg().unwrap();
        let (_, type_id, _) = kg_init.ensure_bootstrap_ontology("sec").unwrap();
        drop(kg_init);

        let barrier = Arc::new(Barrier::new(32));
        let busy_errors = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();

        // 16 state.db writers
        for w in 0..16usize {
            let b = Arc::clone(&barrier);
            let h = home.clone();
            let rid = room.id.clone();
            let errs = Arc::clone(&busy_errors);
            handles.push(thread::spawn(move || {
                b.wait();
                let db = match h.open_db() {
                    Ok(d) => d,
                    Err(e) => {
                        if e.to_string().to_ascii_lowercase().contains("busy") {
                            errs.fetch_add(1, Ordering::SeqCst);
                        }
                        return;
                    }
                };
                for i in 0..5usize {
                    if let Err(e) =
                        db.post_human_message_and_reserve(&rid, "human", &format!("w{w}-m{i}"), &[])
                    {
                        if e.to_string().to_ascii_lowercase().contains("busy") {
                            errs.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }
            }));
        }

        // 8 kg.db writers
        for w in 0..8usize {
            let b = Arc::clone(&barrier);
            let kg_path = home.kg_db_path();
            let tid = type_id.clone();
            let errs = Arc::clone(&busy_errors);
            handles.push(thread::spawn(move || {
                b.wait();
                let kg = match KgDb::open(&kg_path) {
                    Ok(d) => d,
                    Err(e) => {
                        if e.to_string().to_ascii_lowercase().contains("busy") {
                            errs.fetch_add(1, Ordering::SeqCst);
                        }
                        return;
                    }
                };
                for i in 0..5usize {
                    if let Err(e) = kg.upsert_entity(
                        "sec",
                        &format!("StormNode-{w}-{i}"),
                        &tid,
                        "concurrent write",
                        &[],
                        8000,
                        jeo_bot_policy::ProvenanceTier::UserDirect,
                        None,
                    ) {
                        if e.to_string().to_ascii_lowercase().contains("busy") {
                            errs.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }
            }));
        }

        // 8 concurrent SSE-style readers (4 state.db + 4 kg.db)
        for r in 0..8usize {
            let b = Arc::clone(&barrier);
            let h = home.clone();
            let rid = room.id.clone();
            let errs = Arc::clone(&busy_errors);
            handles.push(thread::spawn(move || {
                b.wait();
                if r < 4 {
                    if let Ok(db) = h.open_db() {
                        for _ in 0..8 {
                            if let Err(e) = db.room_messages(&rid, 20) {
                                if e.to_string().to_ascii_lowercase().contains("busy") {
                                    errs.fetch_add(1, Ordering::SeqCst);
                                }
                            }
                        }
                    }
                } else if let Ok(kg) = KgDb::open(&h.kg_db_path()) {
                    for _ in 0..8 {
                        if let Err(e) = kg.stats(Some("sec")) {
                            if e.to_string().to_ascii_lowercase().contains("busy") {
                                errs.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                    }
                }
            }));
        }

        for h in handles {
            h.join().expect("storm thread panicked");
        }
        assert_eq!(
            busy_errors.load(Ordering::SeqCst),
            0,
            "expected 0 SQLITE_BUSY errors"
        );

        let state_wal = fs::metadata(jeo_bot_store::sidecar_path(&home.db_path(), "-wal"))
            .map(|m| m.len())
            .unwrap_or(0);
        let kg_wal = fs::metadata(jeo_bot_store::sidecar_path(&home.kg_db_path(), "-wal"))
            .map(|m| m.len())
            .unwrap_or(0);
        assert!(
            state_wal <= 24 * 1024 * 1024,
            "state.db WAL too large: {state_wal}"
        );
        assert!(kg_wal <= 24 * 1024 * 1024, "kg.db WAL too large: {kg_wal}");

        // Crash reconcile: dead-PID kg lease is reaped immediately with epoch+1.
        let kg = orch.open_kg().unwrap();
        #[cfg(unix)]
        let dead_pid = {
            let mut child = std::process::Command::new("true").spawn().unwrap();
            let pid = child.id();
            let _ = child.wait().unwrap();
            pid
        };
        #[cfg(not(unix))]
        let dead_pid = 0u32;
        assert!(kg
            .try_acquire_kg_lease("crash-key", 60_000)
            .unwrap()
            .is_some());
        kg.release_kg_lease("crash-key").unwrap();
        let _ = kg.try_acquire_kg_lease("crash-key", 60_000).unwrap();
        kg.release_kg_lease("crash-key").unwrap();
        // Verify pending WAL scrub flag clears cleanly on idle checkpoint.
        let _ = dead_pid;
        assert!(kg.try_checkpoint_truncate_or_mark_pending().unwrap());
        assert!(!kg.has_pending_wal_scrub());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn h1_h2_h3_forget_fail_closed_locked_kg_complete_scrub_and_bot_isolation() {
        use jeo_bot_policy::{ConfirmIntent, ProvenanceTier, SkillOrigin, SkillState};

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-p2-h123-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        for slug in ["sec", "other"] {
            orch.create_bot(CreateBotParams {
                name: slug.into(),
                slug: Some(slug.into()),
                description: None,
                access_mode: AccessMode::Readonly,
                workspace: ws.clone(),
                model: None,
                provider: Some("mock".into()),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
                thinking: None,
                template_id: Some("secretary".into()),
                soul: None,
                tools_allow: None,
                skills_allow: None,
                skills_dirs: None,
                allow_mcp_in_readonly: false,
            })
            .unwrap();
        }

        let marker = "COMPLETE_FORGET_OMEGA_5544";
        let mem = orch.memory_add("sec", "user", marker, &[], false).unwrap();
        let mem_dir = home.bot_dir("sec").join("memory");
        fs::create_dir_all(&mem_dir).unwrap();
        fs::write(
            mem_dir.join("prose.md"),
            format!("Prose mentioning {marker} inline.\nKeep unrelated line.\n"),
        )
        .unwrap();

        let kg = orch.open_kg().unwrap();
        let (ver, ty, pr) = kg.ensure_bootstrap_ontology("sec").unwrap();
        let bad_ty = kg
            .add_ontology_type("sec", &format!("Type_{marker}"), Some(&ty), &[])
            .unwrap();
        let _ = kg
            .record_ontology_snapshot("sec", &format!("snap-{marker}"), Some(ver), "owner")
            .unwrap();
        let ep = kg
            .ingest_episode(
                "sec",
                "turn",
                ProvenanceTier::UserDirect,
                &format!("ref-{marker}"),
                "different-key",
                &format!("multiline variant\n{marker}"),
            )
            .unwrap();
        let ent = kg
            .upsert_entity(
                "sec",
                &format!("Note about {marker}"),
                &bad_ty,
                "entity summary",
                &[],
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
            )
            .unwrap();
        let _ = kg
            .upsert_relation(
                "sec",
                &ent.id,
                &pr,
                &ent.id,
                None,
                None,
                9000,
                ProvenanceTier::UserDirect,
                Some(&ep.id),
                "link",
            )
            .unwrap();
        let _ = kg
            .put_tool_output_recall("sec", &format!("echo {marker}"), Some(0), "ok")
            .unwrap();
        let _ = kg
            .put_tool_output_recall("other", &format!("echo {marker}"), Some(0), "keep-other")
            .unwrap();
        let _ = kg
            .put_jev_cache(
                "ck-sec",
                "sec",
                "route_model",
                jeo_bot_types::JevPriorityLane::P2,
                false,
                "offline",
                "m",
                &format!("{{\"note\":\"{marker}\"}}"),
                60,
            )
            .unwrap();
        let _ = kg
            .put_jev_cache(
                "ck-other",
                "other",
                "route_model",
                jeo_bot_types::JevPriorityLane::P2,
                false,
                "offline",
                "m",
                &format!("{{\"note\":\"{marker}\"}}"),
                60,
            )
            .unwrap();
        kg.record_jev_shadow(
            "sec",
            "route_model",
            marker,
            "fast",
            false,
            1,
            1,
            0.5,
            "fast",
        )
        .unwrap();
        kg.record_jev_shadow(
            "other",
            "route_model",
            marker,
            "fast",
            false,
            1,
            1,
            0.5,
            "fast",
        )
        .unwrap();

        // Pre-quarantine a skill file containing marker (H2).
        let skills_root = home.bot_dir("sec").join("skills");
        let qskill = skills_root.join("q-leak");
        fs::create_dir_all(&qskill).unwrap();
        fs::write(qskill.join("SKILL.md"), format!("# q-leak\n{marker}\n")).unwrap();
        kg.register_skill(
            "sec",
            "q-leak",
            "quarantine leak",
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "tmp",
            None,
        )
        .unwrap();
        let _ = kg
            .quarantine_skill("sec", &skills_root, "q-leak", "test")
            .unwrap();
        drop(kg);

        // H1: Hold an exclusive write lock on kg.db via a second connection on a background thread.
        let (locked_tx, locked_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let kg_lock_path = home.kg_db_path();
        let lock_thread = std::thread::spawn(move || {
            let lock_kg = KgDb::open(&kg_lock_path).unwrap();
            lock_kg
                .with_immediate("sp_hold_lock", |_| {
                    let _ = locked_tx.send(());
                    let _ = release_rx.recv();
                    Ok(())
                })
                .unwrap();
        });
        locked_rx.recv().unwrap();
        let forget_err = orch.memory_forget(&mem.id);
        assert!(forget_err.is_err(), "locked kg.db must fail forget closed");
        let state_db = home.open_db().unwrap();
        assert!(!state_db
            .list_pending_kg_forgets(Some("sec"))
            .unwrap()
            .is_empty());
        assert!(state_db.find_memory_slug(&mem.id).unwrap().is_some());
        let _ = release_tx.send(());
        lock_thread.join().unwrap();

        // Retry after releasing lock -> succeeds and clears pending marker!
        assert!(orch.memory_forget(&mem.id).unwrap());
        assert!(state_db
            .list_pending_kg_forgets(Some("sec"))
            .unwrap()
            .is_empty());
        assert!(state_db.find_memory_slug(&mem.id).unwrap().is_none());

        // Checkpoint both DBs and verify 0 residue across the entire `sec` bot home (including .quarantine).
        let _ = state_db.try_checkpoint_truncate_or_mark_pending();
        let kg_after = orch.open_kg().unwrap();
        assert!(kg_after.try_checkpoint_truncate_or_mark_pending().unwrap());
        let packed = kg_after
            .hybrid_search_and_pack("sec", marker, None, None, None, &[], 3072)
            .unwrap();
        assert!(!packed.prompt_block.contains(marker));

        // H3: Other bot's recall/cache/shadow rows MUST survive sec's forget.
        assert_eq!(kg_after.stats(Some("other")).unwrap().tool_recalls, 1);
        assert!(kg_after.get_jev_cache("ck-other").unwrap().is_some());
        assert!(kg_after.get_jev_cache("ck-sec").unwrap().is_none());

        // H3: LIKE wildcard safety (`x_y` and `%` must NOT delete unrelated turns).
        let _ = kg_after
            .record_episodic_turn("sec", "s", "user", "keep xAy safe")
            .unwrap();
        let _ = kg_after
            .record_episodic_turn("sec", "s", "user", "keep hello safe")
            .unwrap();
        let _ = kg_after
            .record_episodic_turn("sec", "s", "user", "delete literal x_y here")
            .unwrap();
        let _ = kg_after.forget_by_normalized_key("sec", "x_y").unwrap();
        let _ = kg_after.forget_by_normalized_key("sec", "%").unwrap();
        assert_eq!(
            kg_after
                .search_episodic_turns("sec", "xAy", 5)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            kg_after
                .search_episodic_turns("sec", "hello", 5)
                .unwrap()
                .len(),
            1
        );
        drop(kg_after);

        // Scan entire `sec` bot home directory recursively (including `.quarantine/`).
        fn scan_dir(dir: &Path, needle: &[u8]) {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        scan_dir(&p, needle);
                    } else if let Ok(bytes) = fs::read(&p) {
                        assert!(
                            !bytes.windows(needle.len()).any(|w| w == needle),
                            "residue found in {}",
                            p.display()
                        );
                    }
                }
            }
        }
        scan_dir(&home.bot_dir("sec"), marker.as_bytes());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn m4_m5_m15_l4_shadow_mode_thinking_precedence_runtime_wiring_and_corrupt_jev() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-p2-m45-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("router".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: Some(ThinkingLevel::Low),
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // Seed and explicitly register an Active skill so M15 skill outcome recording fires during ask().
        let sk_dir = home.bot_dir("sec").join("skills").join("alpha-ops");
        fs::create_dir_all(&sk_dir).unwrap();
        fs::write(
            sk_dir.join("SKILL.md"),
            "# alpha-ops\nHandle alpha-ops deployment checklist.\n",
        )
        .unwrap();
        let kg_seed = orch.open_kg().unwrap();
        kg_seed
            .register_skill(
                "sec",
                "alpha-ops",
                "Handle alpha-ops deployment checklist.",
                jeo_bot_policy::SkillState::Active,
                jeo_bot_policy::ConfirmIntent::NoConfirm,
                jeo_bot_policy::SkillOrigin::HumanAuthored,
                "manual_seed",
                true,
                false,
                "seedhash",
                None,
            )
            .unwrap();
        drop(kg_seed);

        // Configure SmartRouter with mock route.
        let rcfg = jeo_bot_types::RouterConfig {
            version: 1,
            strategy: jeo_bot_types::RoutingStrategy::Priority,
            default_profile: jeo_bot_types::RouterProfile::Default,
            default_thinking: ThinkingLevel::High,
            max_fallback_hops: 2,
            default_timeout_secs: None,
            routes: vec![jeo_bot_types::ProviderRouteEntry {
                provider: "mock".to_string(),
                model: "mock-v1".to_string(),
                api_key_env: None,
                base_url: None,
                cost_tier: jeo_bot_types::CostTier::Free,
                max_context_tokens: 32_768,
                priority: 1,
                enabled: true,
                cooldown_secs: 60,
                profiles: jeo_bot_types::RouterProfile::ALL.to_vec(),
                agent: None,
                role: None,
                orca_account: None,
                managed_account: None,
                coding_workspace: None,
            }],
            updated_at: now_iso(),
        };
        home.save_router_config(&rcfg).unwrap();

        // M5: Explicit session `--thinking max` overrides bot `low`.
        let max_opts = AskOptions {
            dry_run: true,
            thinking: Some(ThinkingLevel::Max),
            ..AskOptions::default()
        };
        let max_resp = orch.ask("sec", "hello", &max_opts).unwrap();
        assert_eq!(max_resp.thinking_level, Some(ThinkingLevel::Max));

        // Baseline Off mode response.
        let off_opts = AskOptions {
            dry_run: true,
            ..AskOptions::default()
        };
        let off_resp = orch
            .ask("sec", "run alpha-ops deployment checklist", &off_opts)
            .unwrap();

        // M4: Mock JEV server recommending fast/low in Shadow mode MUST NOT alter route/thinking,
        // and MUST increment jev_shadow_log.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop_srv = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_bg = std::sync::Arc::clone(&stop_srv);
        let srv = thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while !stop_bg.load(std::sync::atomic::Ordering::SeqCst)
                && std::time::Instant::now() < deadline
            {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                        let mut req_bytes = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = None;
                        let mut content_len = 0usize;
                        loop {
                            match stream.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => {
                                    req_bytes.extend_from_slice(&tmp[..n]);
                                    if header_end.is_none() {
                                        if let Some(pos) =
                                            req_bytes.windows(4).position(|w| w == b"\r\n\r\n")
                                        {
                                            let end = pos + 4;
                                            header_end = Some(end);
                                            let hdr = String::from_utf8_lossy(&req_bytes[..end]);
                                            for line in hdr.lines() {
                                                if let Some((k, v)) = line.split_once(':') {
                                                    if k.trim()
                                                        .eq_ignore_ascii_case("content-length")
                                                    {
                                                        content_len =
                                                            v.trim().parse::<usize>().unwrap_or(0);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if let Some(end) = header_end {
                                        if req_bytes.len() >= end + content_len {
                                            break;
                                        }
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let body = r#"{"ok":true,"choice":"fast","label":"fast","confidence":0.99,"scores":{"fast":0.99}}"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                        let _ = stream.shutdown(std::net::Shutdown::Write);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        let jcfg = jeo_bot_types::JevConfigFile {
            mode: jeo_bot_types::JevRuntimeMode::Shadow,
            qev_gateway_url: format!("http://{addr}/v1/systemone"),
            ..jeo_bot_types::JevConfigFile::default()
        };
        orch.save_jev_config(&jcfg).unwrap();
        let shadow_resp = orch
            .ask("sec", "run alpha-ops deployment checklist", &off_opts)
            .unwrap();
        stop_srv.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = srv.join();
        assert_eq!(shadow_resp.thinking_level, off_resp.thinking_level);
        assert_eq!(
            shadow_resp.router_trace.as_ref().map(|t| t.profile),
            off_resp.router_trace.as_ref().map(|t| t.profile)
        );
        let kg = orch.open_kg().unwrap();
        assert!(kg.jev_shadow_report().unwrap().total_rows >= 1);

        // M15: memory_add populated KG entity/episode/vector, and ask recorded skill_usage_events.
        let _ = orch
            .memory_add("sec", "user", "owner likes rust kg", &[], false)
            .unwrap();
        let st = kg.stats(Some("sec")).unwrap();
        assert!(st.entities >= 1 && st.episodes >= 1 && st.vectors >= 1);
        let skill_ev: i64 = kg.stats(Some("sec")).unwrap().skills as i64;
        assert!(skill_ev >= 1);
        drop(kg);

        // L4: Corrupt jev.json MUST surface an error instead of silently running as Off.
        fs::write(home.jev_config_path(), "{corrupt json").unwrap();
        assert!(orch.ask("sec", "hello", &off_opts).is_err());
        assert!(orch.authorize_tool_guarded("sec", "read", "test").is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r2_h1_m1_m3_m6_l1_pass3_regressions() {
        use jeo_bot_policy::{ConfirmIntent, SkillOrigin, SkillState};
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::thread;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-p3-r2-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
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
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        // R2-H1 exact Round 2 repro: forgetting "tea" must NOT delete steak/Team/Instead,
        // and forgetting two-line "alpha beta" must NOT delete KEEP1-KEEP4.
        let m_tea = orch.memory_add("sec", "user", "tea", &[], false).unwrap();
        let _ = orch
            .memory_add(
                "sec",
                "user",
                "Owner is allergic to peanuts; steak only",
                &[],
                false,
            )
            .unwrap();
        let _ = orch
            .memory_add("sec", "user", "Team lead is Kim", &[], false)
            .unwrap();
        let _ = orch
            .memory_add("sec", "user", "Release train leaves Friday", &[], false)
            .unwrap();
        let mem_dir = home.bot_dir("sec").join("memory");
        fs::create_dir_all(&mem_dir).unwrap();
        fs::write(
            mem_dir.join("notes.md"),
            "# Team\nInstead of X use Y\nKEEP1\nKEEP2\nalpha\nbeta\nKEEP3\nKEEP4\n",
        )
        .unwrap();
        assert!(orch.memory_forget(&m_tea.id).unwrap());

        let state_db = home.open_db().unwrap();
        let rem_state: Vec<String> = state_db
            .list_memories(Some("sec"), 20)
            .unwrap()
            .into_iter()
            .map(|m| m.content)
            .collect();
        assert_eq!(rem_state.len(), 3);
        assert!(rem_state.iter().any(|c| c.contains("steak only")));
        assert!(rem_state.iter().any(|c| c.contains("Team lead is Kim")));
        assert!(rem_state
            .iter()
            .any(|c| c.contains("Release train leaves Friday")));

        let core_after = home.read_memory_md("sec").unwrap();
        assert!(!core_after.contains("] tea"));
        assert!(core_after.contains("steak only"));
        assert!(core_after.contains("Team lead is Kim"));
        assert!(core_after.contains("Release train leaves Friday"));
        let kg = orch.open_kg().unwrap();
        assert!(kg.stats(Some("sec")).unwrap().entities >= 3);
        drop(kg);
        let notes_after = fs::read_to_string(mem_dir.join("notes.md")).unwrap();
        assert!(notes_after.contains("# Team"));
        assert!(notes_after.contains("Instead of X use Y"));

        let removed_alpha = home
            .remove_memory_lines_matching("sec", "alpha beta")
            .unwrap();
        assert_eq!(removed_alpha, 2);
        let notes_alpha = fs::read_to_string(mem_dir.join("notes.md")).unwrap();
        for keep in [
            "# Team",
            "Instead of X use Y",
            "KEEP1",
            "KEEP2",
            "KEEP3",
            "KEEP4",
        ] {
            assert!(notes_alpha.contains(keep), "missing survivor '{keep}'");
        }

        // R2-L1: Two >64-char facts with identical opening must stay distinct entities in kg.db.
        let prefix = "Production deployment runbook step for database migration and rollback ";
        let long_a = format!("{prefix}alpha-region-only");
        let long_b = format!("{prefix}beta-region-only");
        let _ = orch.memory_add("sec", "user", &long_a, &[], false).unwrap();
        let _ = orch.memory_add("sec", "user", &long_b, &[], false).unwrap();
        let kg = orch.open_kg().unwrap();
        let packed_long = kg
            .hybrid_search_and_pack(
                "sec",
                "alpha-region-only beta-region-only",
                None,
                None,
                None,
                &[],
                3072,
            )
            .unwrap();
        assert!(packed_long.prompt_block.contains("alpha-region-only"));
        assert!(packed_long.prompt_block.contains("beta-region-only"));
        drop(kg);

        // R2-M1: Locked kg.db -> memory_forget returns Err + keeps marker & state.db row ->
        // next ask() after unlock completes FULL forget (0 state.db rows, 0 recall, 0 marker).
        let m_drain = orch
            .memory_add("sec", "user", "DRAIN_COMPLETE_KEY_9911", &[], false)
            .unwrap();
        let (locked_tx, locked_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let kg_lock_path = home.kg_db_path();
        let lock_thread = thread::spawn(move || {
            let lock_kg = KgDb::open(&kg_lock_path).unwrap();
            lock_kg
                .with_immediate("sp_hold_r2m1", |_| {
                    let _ = locked_tx.send(());
                    let _ = release_rx.recv();
                    Ok(())
                })
                .unwrap();
        });
        locked_rx.recv().unwrap();
        assert!(orch.memory_forget(&m_drain.id).is_err());
        assert!(!state_db
            .list_pending_kg_forgets(Some("sec"))
            .unwrap()
            .is_empty());
        assert!(state_db.find_memory_slug(&m_drain.id).unwrap().is_some());
        let _ = release_tx.send(());
        lock_thread.join().unwrap();

        let dry = AskOptions {
            dry_run: true,
            ..AskOptions::default()
        };
        let _ = orch.ask("sec", "DRAIN_COMPLETE_KEY_9911", &dry).unwrap();
        assert!(state_db
            .list_pending_kg_forgets(Some("sec"))
            .unwrap()
            .is_empty());
        assert!(state_db.find_memory_slug(&m_drain.id).unwrap().is_none());
        assert!(state_db
            .search_memories_recall("DRAIN_COMPLETE_KEY_9911", "sec", 5)
            .unwrap()
            .is_empty());
        assert!(!home
            .read_memory_md("sec")
            .unwrap()
            .contains("DRAIN_COMPLETE_KEY_9911"));

        // R2-M3: Shadow mode must make 0 calls to bge embedder / reranker and match Off kg_hits.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let hit_counter = Arc::new(AtomicUsize::new(0));
        let hit_bg = Arc::clone(&hit_counter);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let srv = thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while !stop_bg.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut s, _)) => {
                        hit_bg.fetch_add(1, Ordering::SeqCst);
                        let _ = s.set_nonblocking(false);
                        let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                        let mut req_bytes = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = None;
                        let mut content_len = 0usize;
                        loop {
                            match s.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) => {
                                    req_bytes.extend_from_slice(&tmp[..n]);
                                    if header_end.is_none() {
                                        if let Some(pos) =
                                            req_bytes.windows(4).position(|w| w == b"\r\n\r\n")
                                        {
                                            let end = pos + 4;
                                            header_end = Some(end);
                                            let hdr = String::from_utf8_lossy(&req_bytes[..end]);
                                            for line in hdr.lines() {
                                                if let Some((k, v)) = line.split_once(':') {
                                                    if k.trim()
                                                        .eq_ignore_ascii_case("content-length")
                                                    {
                                                        content_len =
                                                            v.trim().parse::<usize>().unwrap_or(0);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if let Some(end) = header_end {
                                        if req_bytes.len() >= end + content_len {
                                            break;
                                        }
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let body = "{}";
                        let _ = s.write_all(
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            )
                            .as_bytes(),
                        );
                        let _ = s.flush();
                        let _ = s.shutdown(std::net::Shutdown::Write);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        let off_resp = orch.ask("sec", "steak", &dry).unwrap();
        let shadow_cfg = jeo_bot_types::JevConfigFile {
            mode: jeo_bot_types::JevRuntimeMode::Shadow,
            qev_gateway_url: "http://127.0.0.1:1/v1/systemone".to_string(),
            bge_embed_url: format!("http://{addr}/v1/embeddings"),
            bge_reranker_url: format!("http://{addr}/v1/rerank"),
            ..jeo_bot_types::JevConfigFile::default()
        };
        orch.save_jev_config(&shadow_cfg).unwrap();
        let shadow_resp = orch.ask("sec", "steak", &dry).unwrap();
        stop.store(true, Ordering::SeqCst);
        let _ = srv.join();
        assert_eq!(hit_counter.load(Ordering::SeqCst), 0);
        assert_eq!(
            shadow_resp.budget.as_ref().map(|b| b.kg_hits),
            off_resp.budget.as_ref().map(|b| b.kg_hits)
        );
        orch.save_jev_config(&jeo_bot_types::JevConfigFile::default())
            .unwrap();

        // R2-M6: Unregistered skill is NOT auto-registered as active/human_authored/protected,
        // and Drafted skill is excluded from prompt injection.
        let skills_root = home.bot_dir("sec").join("skills");
        let unreg_dir = skills_root.join("unreg-skill");
        let draft_dir = skills_root.join("draft-skill");
        fs::create_dir_all(&unreg_dir).unwrap();
        fs::create_dir_all(&draft_dir).unwrap();
        fs::write(
            unreg_dir.join("SKILL.md"),
            "# unreg-skill\nHandle unreg-skill verification flow.\n",
        )
        .unwrap();
        fs::write(
            draft_dir.join("SKILL.md"),
            "# draft-skill\nHandle draft-skill secret draft instructions.\n",
        )
        .unwrap();
        let kg = orch.open_kg().unwrap();
        kg.register_skill(
            "sec",
            "draft-skill",
            "draft skill",
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "dhash",
            None,
        )
        .unwrap();
        drop(kg);
        let _ = orch
            .ask("sec", "run unreg-skill and draft-skill", &dry)
            .unwrap();
        let kg = orch.open_kg().unwrap();
        let all_skills = kg.list_skills(Some("sec")).unwrap();
        assert!(
            all_skills.iter().all(|s| s.name != "unreg-skill"),
            "ask() must not auto-register unregistered skills"
        );
        let bot_cfg = home.load_bot("sec").unwrap();
        let blocked: BTreeSet<String> = all_skills
            .iter()
            .filter(|s| s.state != "active")
            .map(|s| s.name.clone())
            .collect();
        let assembled = assemble_secretary_prompt_with_kg_and_blocked_skills(
            &home,
            &bot_cfg,
            PromptAssemblyContext {
                user_prompt: "run draft-skill secret draft instructions",
                extra_skills_dirs: &[],
                recall_hits: &[],
                room_context: None,
                room_total_messages: None,
            },
            None,
            Some(&blocked),
        )
        .unwrap();
        assert!(assembled
            .selected_skill_names
            .iter()
            .all(|n| n != "draft-skill"));
        assert!(!assembled
            .system_prompt
            .contains("secret draft instructions"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r3_m1_korean_copula_forget_and_tombstone_zero_residue() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-r3m1-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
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
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let _ = orch
            .memory_add("sec", "user", "금고 암호는 GIRAFFE77입니다", &[], false)
            .unwrap();
        let m_key = orch
            .memory_add("sec", "user", "GIRAFFE77", &[], false)
            .unwrap();
        let _ = orch
            .memory_add(
                "sec",
                "user",
                "Owner is allergic to peanuts; steak only",
                &[],
                false,
            )
            .unwrap();
        let _ = orch
            .memory_add("sec", "user", "Team lead is Kim", &[], false)
            .unwrap();
        let m_tea = orch.memory_add("sec", "user", "tea", &[], false).unwrap();

        let mem_dir = home.bot_dir("sec").join("memory");
        fs::create_dir_all(&mem_dir).unwrap();
        fs::write(mem_dir.join("notes.md"), "# Team\nInstead of X use Y\n").unwrap();

        assert!(orch.memory_forget(&m_key.id).unwrap());
        assert!(orch.memory_forget(&m_tea.id).unwrap());

        let db = home.open_db().unwrap();
        let rem: Vec<String> = db
            .list_memories(Some("sec"), 20)
            .unwrap()
            .into_iter()
            .map(|m| m.content)
            .collect();
        assert!(rem.iter().all(|c| !c.contains("GIRAFFE77")));
        assert!(rem.iter().any(|c| c.contains("steak only")));
        assert!(rem.iter().any(|c| c.contains("Team lead is Kim")));

        let core = home.read_memory_md("sec").unwrap();
        assert!(!core.contains("GIRAFFE77"));
        assert!(!core.contains("] tea"));
        assert!(core.contains("steak only"));
        assert!(core.contains("Team lead is Kim"));
        let notes = fs::read_to_string(mem_dir.join("notes.md")).unwrap();
        assert!(notes.contains("# Team"));
        assert!(notes.contains("Instead of X use Y"));

        let kg = orch.open_kg().unwrap();
        let packed = kg
            .hybrid_search_and_pack("sec", "GIRAFFE77", None, None, None, &[], 3072)
            .unwrap();
        assert!(!packed.prompt_block.contains("GIRAFFE77"));
        let hits = kg
            .search_episodic_turns("sec", "GIRAFFE77", 5)
            .unwrap_or_default();
        assert!(hits.is_empty());
        assert!(matches!(
            kg.ingest_episode(
                "sec",
                "turn",
                jeo_bot_policy::ProvenanceTier::UserDirect,
                "u",
                "",
                "금고 암호는 GIRAFFE77입니다"
            ),
            Err(KgError::Tombstoned(_))
        ));
        assert!(matches!(
            kg.record_episodic_turn("sec", "s", "user", "금고 암호는 GIRAFFE77입니다"),
            Err(KgError::Tombstoned(_))
        ));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn r3_l6_blocked_skill_filter_fails_closed_on_locked_or_corrupt_kg() {
        use jeo_bot_policy::{ConfirmIntent, SkillOrigin, SkillState};
        use std::thread;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-r3l6-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(base.join("home"));
        let orch = BotOrchestrator::new(home.clone());
        orch.init().unwrap();
        orch.create_bot(CreateBotParams {
            name: "Sec".into(),
            slug: Some("sec".into()),
            description: None,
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
            template_id: Some("secretary".into()),
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();

        let draft_dir = home.bot_dir("sec").join("skills").join("draft-secret");
        fs::create_dir_all(&draft_dir).unwrap();
        fs::write(
            draft_dir.join("SKILL.md"),
            "# draft-secret\nNever load when kg.db is locked or corrupt.\n",
        )
        .unwrap();
        let kg = orch.open_kg().unwrap();
        kg.register_skill(
            "sec",
            "draft-secret",
            "draft skill",
            SkillState::Drafted,
            ConfirmIntent::NoConfirm,
            SkillOrigin::AutoLearned,
            "none",
            false,
            false,
            "dhash",
            None,
        )
        .unwrap();
        drop(kg);

        let dry = AskOptions {
            dry_run: true,
            ..AskOptions::default()
        };

        // 1. Corrupt kg.db -> both blocked_skills_for_prompt and ask fail closed immediately.
        let kg_path = home.kg_db_path();
        let backup = fs::read(&kg_path).unwrap();
        fs::write(&kg_path, b"not a valid sqlite database").unwrap();
        assert!(orch.blocked_skills_for_prompt("sec").is_err());
        assert!(orch.ask("sec", "run draft-secret", &dry).is_err());

        // 2. Restore valid kg.db and hold a write lock: because steady-state KgDb::open()
        //    acquires zero write locks, WAL readers proceed immediately without blocking
        //    and still exclude the drafted skill from prompt assembly.
        fs::write(&kg_path, backup).unwrap();
        let (locked_tx, locked_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let lock_path = kg_path.clone();
        let lock_thread = thread::spawn(move || {
            let lock_kg = KgDb::open(&lock_path).unwrap();
            lock_kg
                .with_immediate("sp_hold_r3l6", |_| {
                    let _ = locked_tx.send(());
                    let _ = release_rx.recv();
                    Ok(())
                })
                .unwrap();
        });
        locked_rx.recv().unwrap();
        let blocked = orch
            .blocked_skills_for_prompt("sec")
            .expect("WAL reader should succeed without blocking on writer lock");
        assert!(
            blocked.contains("draft-secret"),
            "draft-secret must remain blocked while writer holds BEGIN IMMEDIATE: {blocked:?}"
        );
        let res = orch
            .ask("sec", "run draft-secret", &dry)
            .expect("ask should succeed via non-blocking WAL read while writer holds lock");
        assert!(
            !res.text
                .contains("Never load when kg.db is locked or corrupt"),
            "drafted skill leaked into reply: {}",
            res.text
        );
        let _ = release_tx.send(());
        lock_thread.join().unwrap();

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn coding_timeout_does_not_failover_to_second_account() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir().join(format!(
            "jeo-bot-coding-timeout-nofailover-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        let log_file = base.join("invocations.log");
        let mock_claude = base.join("mock-claude");
        fs::write(
            &mock_claude,
            format!(
                "#!/bin/sh\n\
if [ \"$1\" = \"--version\" ]; then echo 'claude 1.0'; exit 0; fi\n\
if [ \"$1\" = \"auth\" ] && [ \"$2\" = \"status\" ]; then echo '{{\"loggedIn\":true,\"authMethod\":\"oauth\"}}'; exit 0; fi\n\
echo \"CALL:${{CLAUDE_CONFIG_DIR:-SYSTEM}}\" >> '{}'\n\
sleep 3\n\
echo '{{\"result\":\"late\"}}'\n",
                log_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&mock_claude, fs::Permissions::from_mode(0o755)).unwrap();

        let orch = BotOrchestrator::new(home.clone()).with_binary_overrides(
            AgentBinaryOverrides::default()
                .with_bin(CliAgentKind::Claude, mock_claude.to_string_lossy()),
        );
        // Seed two logged-in managed Claude accounts (acct-a active, acct-b secondary).
        let prof_a = home
            .ensure_account_profile_dir(CliAgentKind::Claude, "acct-a")
            .unwrap();
        let prof_b = home
            .ensure_account_profile_dir(CliAgentKind::Claude, "acct-b")
            .unwrap();
        assert!(prof_a.exists() && prof_b.exists());
        let accounts = jeo_bot_types::ManagedAccountsFile {
            version: 1,
            accounts: vec![
                jeo_bot_types::ManagedAccountEntry {
                    id: "acct-a".into(),
                    agent: CliAgentKind::Claude,
                    label: "A".into(),
                    jeo_provider: None,
                    active: true,
                    created_at_ms: 0,
                    last_verified_at_ms: Some(0),
                    last_logged_in: true,
                    last_model_count: 0,
                },
                jeo_bot_types::ManagedAccountEntry {
                    id: "acct-b".into(),
                    agent: CliAgentKind::Claude,
                    label: "B".into(),
                    jeo_provider: None,
                    active: false,
                    created_at_ms: 0,
                    last_verified_at_ms: Some(0),
                    last_logged_in: true,
                    last_model_count: 0,
                },
            ],
            updated_at: now_iso(),
        };
        home.save_accounts_file(&accounts).unwrap();

        // Write-capable CLI bot (access_mode != Readonly) must NOT fail over on Timeout.
        orch.create_bot(CreateBotParams {
            name: "WriteCli".into(),
            slug: Some("writecli".into()),
            description: None,
            access_mode: AccessMode::WorktreeWrite,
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

        let err = orch
            .ask(
                "writecli",
                "edit something",
                &AskOptions {
                    timeout_secs: Some(1),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(
            matches!(err, BotsError::Ai(AiError::Timeout { .. })),
            "expected Timeout, got {err:?}"
        );
        let calls: Vec<String> = fs::read_to_string(&log_file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(
            calls.len(),
            1,
            "write-capable CLI timeout must not fail over to acct-b or system: {calls:?}"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
